mod format;

pub use format::boundary_lookalike;
pub(crate) use format::crc;

use exact_store_faults::{Durability, Edit, Files, OpenError, Rows, Subject, UNIT};
use exact_store_files::{FileInventory, FileLayer, Refusal};
use format::{decode, encode, num, pack};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub enum Defect {
    EarlyAck,
    SharedUnit,
    Checksum,
    StopAtBad,
    SkipHole,
    StaleWriter,
    DropLastEdit,
    RefuseAfterEdit,
    UnframedContinuation,
    RetryInPlace,
    DestroyOnOpen,
    EmptyOnDamage,
    RefuseAnyDamage,
    ForgetOnTakeover,
    AppendAfterTornRepair,
    SplitHeader,
    ShortFirstUnit,
    AppendAfterRefusal,
    UnderstatedFlush,
    ShortWriteReportedAsSuccess,
    None,
}

const LOG: u32 = 2;
const FENCE: u32 = 0;
const HEADER: [u8; 12] = *b"ExBS\r\n\x1a\0\x01\x00\x02\x0c";

pub struct Log<const DEFECT: u8> {
    files: Files,
    epoch: u64,
    end: usize,
    number: u64,
    through: u64,
    previous: u32,
    rows: BTreeMap<Vec<u8>, Vec<u8>>,
    stopped: bool,
    late_flush: bool,
}

impl From<Refusal> for FixtureError {
    fn from(error: Refusal) -> Self {
        Self(OpenError::File(error))
    }
}

struct FixtureError(OpenError);

impl<const DEFECT: u8> Subject for Log<DEFECT> {
    fn open(files: Files, epoch: u64) -> Result<Self, OpenError> {
        Self::recover(files, epoch).map_err(|error| error.0)
    }

    fn commit(&mut self, durability: Durability, edits: &[Edit]) -> Result<(), Refusal> {
        if self.stopped {
            return Err(Refusal::Host(
                "open the log again after the refused write or flush".into(),
            ));
        }
        let mut owner = [0; 8];
        self.files.read(FENCE, 0, &mut owner)?;
        if DEFECT != Defect::StaleWriter as u8 && u64::from_le_bytes(owner) != self.epoch {
            return Err(Refusal::Host("open at the current epoch".into()));
        }
        if self.late_flush {
            self.files.flush(LOG)?;
            self.late_flush = false;
        }
        let number = self.number.checked_add(1).ok_or(Refusal::NoSpace)?;
        let payload = encode(edits)?;
        let len = u32::try_from(payload.len()).map_err(|_| Refusal::NoSpace)?;
        let mut bytes = Vec::new();
        bytes.extend(len.to_le_bytes());
        bytes.extend((!len).to_le_bytes());
        bytes.extend(number.to_le_bytes());
        bytes.extend(self.through.to_le_bytes());
        bytes.extend(self.previous.to_le_bytes());
        bytes.extend(payload);
        let checksum = crc(&bytes);
        bytes.extend(checksum.to_le_bytes());
        let bytes = pack(
            bytes,
            self.end,
            DEFECT != Defect::UnframedContinuation as u8,
        );

        let strict = matches!(durability, Durability::Strict);
        let flush_now = strict && DEFECT != Defect::EarlyAck as u8;
        let offered = if DEFECT == Defect::ShortWriteReportedAsSuccess as u8 {
            &bytes[..bytes.len() - 1]
        } else {
            &bytes
        };
        let written = self.files.write(LOG, self.end as u64, offered);
        let stored = written.and_then(|()| {
            if flush_now {
                self.files.flush(LOG)
            } else {
                Ok(())
            }
        });
        if stored.is_err() && DEFECT != Defect::RetryInPlace as u8 {
            self.stopped = true;
        }
        stored?;
        if strict {
            self.through = number;
            self.late_flush = !flush_now;
        }
        self.end += bytes.len();
        if strict && DEFECT != Defect::SharedUnit as u8 {
            self.end = boundary(self.end);
        }
        self.number = number;
        self.previous = checksum;
        apply(&mut self.rows, edits);
        Ok(())
    }

    fn entries(&self) -> Rows {
        self.rows.clone().into_iter().collect()
    }
}

impl<const DEFECT: u8> Log<DEFECT> {
    fn recover(mut files: Files, epoch: u64) -> Result<Self, FixtureError> {
        let damaged = || FixtureError(OpenError::CannotRecover);
        let mut data = match files.len(LOG) {
            Err(Refusal::NotFound) if files.present().is_empty() => {
                files.create(LOG)?;
                Vec::new()
            }
            Err(Refusal::NotFound) => return Err(damaged()),
            other => {
                let mut data = vec![0; usize::try_from(other?).map_err(|_| damaged())?];
                files.read(LOG, 0, &mut data)?;
                data
            }
        };
        let blank = data.len() <= UNIT && data.iter().all(|&byte| byte == 0);
        let cut = data.len() < UNIT && data.len() >= 512 && data.len().is_multiple_of(512);
        if (blank || cut) && files.present().contains(&FENCE) {
            return Err(damaged());
        }
        if blank {
            data = first_unit(epoch);
            files.write(LOG, 0, &data)?;
            files.flush(LOG)?;
        } else if cut && DEFECT != Defect::ShortFirstUnit as u8 {
            data.resize(UNIT, 0);
        }
        let unit = data.get(..UNIT).ok_or_else(damaged)?;
        if unit[..8] == HEADER[..8]
            && u16::from_le_bytes([unit[8], unit[9]]) > 1
            && num::<4>(unit, 12).map(u32::from_le_bytes) == Some(crc(&unit[..12]))
        {
            return Err(Refusal::Host(
                "open with a build that reads this byte store format".into(),
            )
            .into());
        }
        if unit[..12] != HEADER
            || num::<4>(unit, 12).map(u32::from_le_bytes) != Some(crc(&HEADER))
            || num::<4>(unit, 32).map(u32::from_le_bytes) != Some(crc(&unit[16..32]))
            || unit[36..].iter().any(|&byte| byte != 0)
        {
            return Err(damaged());
        }

        let first_epoch = num::<8>(unit, 16)
            .map(u64::from_le_bytes)
            .ok_or_else(damaged)?;
        let mut owner = [0; 8];
        let owner = match files.read(FENCE, 0, &mut owner) {
            Ok(()) => u64::from_le_bytes(owner),
            Err(Refusal::NotFound | Refusal::ShortRead) => first_epoch,
            Err(error) => return Err(error.into()),
        };
        if epoch < first_epoch.max(owner) {
            return Err(Refusal::Host("open at the current epoch".into()).into());
        }
        let mut position = UNIT;
        let mut number = num::<8>(unit, 24)
            .map(u64::from_le_bytes)
            .and_then(|first| first.checked_sub(1))
            .ok_or_else(damaged)?;
        let mut previous = crc(unit);
        let mut read_through = 0;
        let framed = DEFECT != Defect::UnframedContinuation as u8;
        let read = |at| decode(&data, at, false, framed);
        let mut rows = BTreeMap::new();
        loop {
            let next = |at| {
                if DEFECT == Defect::SplitHeader as u8 && at % UNIT + 28 > UNIT {
                    return None;
                }
                let record = decode(&data, at, DEFECT == Defect::Checksum as u8, framed)?;
                (record.number == number.checked_add(1)? && record.previous == previous)
                    .then_some((at, record))
            };
            let aligned = boundary(position);
            let found = next(aligned)
                .filter(|(_, record)| aligned == position || record.through == number)
                .or_else(|| next(position));
            let found = found.or_else(|| {
                if DEFECT != Defect::SkipHole as u8 {
                    return None;
                }
                (boundary(position)..data.len())
                    .step_by(UNIT)
                    .find_map(next)
            });
            let Some((at, mut record)) = found else { break };
            if DEFECT == Defect::DropLastEdit as u8 && record.edits.len() > 1 {
                record.edits.pop();
            }
            apply(&mut rows, &record.edits);
            number = record.number;
            read_through = record.through;
            previous = record.checksum;
            position = at + record.len;
        }
        if DEFECT != Defect::StopAtBad as u8
            && (boundary(position)..data.len())
                .step_by(UNIT)
                .any(|at| read(at).is_some_and(|record| record.through > number))
        {
            if DEFECT == Defect::RefuseAfterEdit as u8 {
                files.truncate(LOG, position as u64)?;
            }
            return Err(damaged());
        }

        let has_tail = data[position..].iter().any(|&byte| byte != 0);
        if has_tail {
            if DEFECT == Defect::RefuseAnyDamage as u8 {
                return Err(damaged());
            }
            if DEFECT == Defect::EmptyOnDamage as u8 {
                rows.clear();
            }
        }

        let forgotten = if DEFECT == Defect::ForgetOnTakeover as u8 && owner != 0 && epoch > owner {
            let durable = Files::from_image(files.crash().resolve("-").unwrap());
            Some(Log::<{ Defect::None as u8 }>::recover(durable, owner)?.rows)
        } else {
            None
        };
        let understate = DEFECT == Defect::UnderstatedFlush as u8 && !cut && !has_tail;
        let repair = |error| FixtureError(OpenError::Repair(error));
        if DEFECT == Defect::DestroyOnOpen as u8 && number > 0 {
            files.truncate(LOG, UNIT as u64)?;
            files.flush(LOG)?;
        } else {
            if has_tail {
                let result = files.truncate(LOG, position as u64);
                if result.is_err() && DEFECT == Defect::AppendAfterRefusal as u8 {
                    files.write(LOG, position as u64, &[0x9a])?;
                }
                result.map_err(repair)?;
            }
            if cut && !blank || data.len() != position || boundary(position) != position {
                files
                    .truncate(LOG, boundary(position) as u64)
                    .map_err(repair)?;
            }
            if !understate {
                files.flush(LOG).map_err(repair)?;
            }
        }

        // The test uses a separate epoch cell, leaving manifest publication to LLP 1172.026.004.000 §6.
        if files.len(FENCE) == Err(Refusal::NotFound) {
            files.create(FENCE)?;
        }
        files.write(FENCE, 0, &epoch.to_le_bytes())?;
        files.flush(FENCE)?;
        Ok(Self {
            files,
            epoch,
            end: if DEFECT == Defect::AppendAfterTornRepair as u8
                && !data.len().is_multiple_of(UNIT)
            {
                position
            } else {
                boundary(position)
            },
            number,
            through: if understate { read_through } else { number },
            previous,
            rows: forgotten.unwrap_or(rows),
            stopped: false,
            late_flush: false,
        })
    }
}

fn boundary(at: usize) -> usize {
    at.div_ceil(UNIT) * UNIT
}

fn apply(rows: &mut BTreeMap<Vec<u8>, Vec<u8>>, edits: &[Edit]) {
    for edit in edits {
        match edit {
            Edit::Put(key, value) => {
                rows.insert(key.clone(), value.clone());
            }
            Edit::Delete(key) => {
                rows.remove(key);
            }
        }
    }
}

fn first_unit(epoch: u64) -> Vec<u8> {
    let mut unit = HEADER.to_vec();
    unit.extend(crc(&HEADER).to_le_bytes());
    unit.extend(epoch.to_le_bytes());
    unit.extend(1u64.to_le_bytes());
    unit.extend(crc(&unit[16..]).to_le_bytes());
    unit.resize(UNIT, 0);
    unit
}

pub fn retry_lookalike() -> Vec<Edit> {
    let short = encode(&[Edit::Put(vec![1], vec![1])]).unwrap();
    let unit = first_unit(1);
    let mut record = Vec::new();
    record.extend((short.len() as u32).to_le_bytes());
    record.extend((!(short.len() as u32)).to_le_bytes());
    record.extend(1u64.to_le_bytes());
    record.extend(0u64.to_le_bytes());
    record.extend(crc(&unit).to_le_bytes());
    record.extend(short);
    let mut embedded = Vec::new();
    embedded.extend(0u32.to_le_bytes());
    embedded.extend(u32::MAX.to_le_bytes());
    embedded.extend(2u64.to_le_bytes());
    embedded.extend(0u64.to_le_bytes());
    embedded.extend(crc(&record).to_le_bytes());
    embedded.extend(crc(&embedded).to_le_bytes());
    vec![Edit::Put(vec![3; 6], embedded)]
}
