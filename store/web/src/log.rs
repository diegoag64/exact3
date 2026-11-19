use super::format::{
    boundary, checksum, damage, decode_entry, entry_header, file_error, header, kind, u32_at,
    u64_at, Checksum, ENTRY_HEADER, UNIT,
};
use super::{OpenFailure, Rows};
use exact_store_api::{Batch, Epoch, Refusal, MAX_BATCH_BYTES};
use exact_store_files::{FileLayer, FileNumber, Refusal as FileRefusal};

const PAGE: usize = UNIT as usize;
const PREFIX: usize = 28;
const CONTINUATION: usize = 8;
pub(crate) const RECORD_OVERHEAD: usize = PREFIX + 4;

#[derive(Clone, Copy)]
pub(crate) struct Log {
    pub(crate) end: u64,
    pub(crate) record_bytes: u64,
    pub(crate) number: u64,
    pub(crate) through: u64,
    pub(crate) previous: u32,
}

pub(crate) struct Head {
    pub(crate) epoch: Epoch,
    pub(crate) first: u64,
    previous: u32,
    pub(crate) extent: u64,
}

pub(crate) fn head(
    files: &mut impl FileLayer,
    file: FileNumber,
    reserved: bool,
) -> Result<Option<Head>, Refusal> {
    let extent = match files.len(file) {
        Err(FileRefusal::NotFound) if reserved => return Err(Refusal::Busy),
        result => result.map_err(file_error)?,
    };
    let mut bytes = [0; PAGE];
    let length = extent.min(UNIT) as usize;
    if length > 0 {
        files
            .read(file, 0, &mut bytes[..length])
            .map_err(file_error)?;
    }
    if reserved && extent <= UNIT && bytes.iter().all(|&byte| byte == 0) {
        return Ok(None);
    }
    if kind(&bytes[..length])? != 2
        || (!reserved && extent < UNIT)
        || u32_at(&bytes[..length], 32) != Some(checksum(&[&bytes[16..32]]))
        || bytes[36..].iter().any(|&byte| byte != 0)
        || u64_at(&bytes, 24) == Some(0)
    {
        return Err(damage("invalid first log unit"));
    }
    Ok(Some(Head {
        epoch: u64_at(&bytes, 16).ok_or_else(|| damage("log epoch is missing"))?,
        first: u64_at(&bytes, 24).ok_or_else(|| damage("log first commit is missing"))?,
        previous: checksum(&[&bytes]),
        extent,
    }))
}

pub(crate) fn initialize(
    files: &mut impl FileLayer,
    file: FileNumber,
    epoch: Epoch,
    number: u64,
) -> Result<Log, Refusal> {
    let mut first = header(2);
    first.extend(epoch.to_le_bytes());
    first.extend(number.checked_add(1).ok_or(Refusal::Full)?.to_le_bytes());
    first.extend(checksum(&[&first[16..]]).to_le_bytes());
    first.resize(PAGE, 0);
    files.write(file, 0, &first).map_err(file_error)?;
    files.flush(file).map_err(file_error)?;
    Ok(Log {
        end: UNIT,
        record_bytes: 0,
        number,
        through: number,
        previous: checksum(&[&first]),
    })
}

pub(crate) fn framed_length(start: u64, bytes: usize) -> usize {
    let first = (UNIT - start % UNIT) as usize;
    bytes + CONTINUATION * bytes.saturating_sub(first).div_ceil(PAGE - CONTINUATION)
}

pub(crate) fn encode(batch: &Batch, log: &Log, number: u64) -> (Vec<u8>, u32, u64) {
    let length = batch
        .entries()
        .map(|(key, value)| ENTRY_HEADER + key.len() + value.map_or(0, <[u8]>::len))
        .sum::<usize>();
    let record_bytes = length + RECORD_OVERHEAD;
    let mut record = Frame {
        bytes: Vec::with_capacity(framed_length(log.end, record_bytes)),
        left: (UNIT - log.end % UNIT) as usize,
        checksum: Checksum::default(),
    };
    let length = length as u32;
    for field in [
        &length.to_le_bytes()[..],
        &(!length).to_le_bytes(),
        &number.to_le_bytes(),
        &log.through.to_le_bytes(),
        &log.previous.to_le_bytes(),
    ] {
        record.write(field, true);
    }
    for (key, value) in batch.entries() {
        record.write(&entry_header(key, value), true);
        record.write(key, true);
        if let Some(value) = value {
            record.write(value, true);
        }
    }
    let crc = record.checksum.finish();
    record.write(&crc.to_le_bytes(), false);
    (record.bytes, crc, record_bytes as u64)
}

struct Frame {
    bytes: Vec<u8>,
    left: usize,
    checksum: Checksum,
}

impl Frame {
    fn write(&mut self, mut bytes: &[u8], checksummed: bool) {
        while !bytes.is_empty() {
            if self.left == 0 {
                self.bytes.extend([0; CONTINUATION]);
                self.left = PAGE - CONTINUATION;
            }
            let (part, rest) = bytes.split_at(bytes.len().min(self.left));
            if checksummed {
                self.checksum.extend(&mut self.bytes, part);
            } else {
                self.bytes.extend(part);
            }
            self.left -= part.len();
            bytes = rest;
        }
    }
}

struct Reader<'a, F> {
    files: &'a mut F,
    file: FileNumber,
    extent: u64,
    padding_valid: bool,
    #[cfg(test)]
    ignore_checksum: bool,
    // The aligned candidate and its packed predecessor can straddle different units.
    cache: [(u64, [u8; PAGE]); 2],
}

impl<F: FileLayer> Reader<'_, F> {
    fn packet(&mut self, start: u64, pos: &mut u64, mut out: &mut [u8]) -> Result<bool, Refusal> {
        while !out.is_empty() && *pos < self.extent {
            let unit = *pos / UNIT;
            let index = (unit % 2) as usize;
            let (loaded, contents) = &mut self.cache[index];
            let base = unit * UNIT;
            let available = (self.extent - base).min(UNIT) as usize;
            if *loaded != unit {
                self.files
                    .read(self.file, base, &mut contents[..available])
                    .map_err(file_error)?;
                *loaded = unit;
            }
            let mut local = (*pos - base) as usize;
            if local == 0 && *pos != start {
                if available < CONTINUATION {
                    return Ok(false);
                }
                self.padding_valid &= contents[..CONTINUATION] == [0; CONTINUATION];
                local = CONTINUATION;
                *pos += CONTINUATION as u64;
            }
            let count = out.len().min(available - local);
            out[..count].copy_from_slice(&contents[local..local + count]);
            out = &mut out[count..];
            *pos += count as u64;
        }
        Ok(out.is_empty())
    }

    fn record(
        &mut self,
        start: u64,
        wanted: &dyn Fn(&Prefix) -> bool,
        scratch: &mut Vec<u8>,
    ) -> Result<Option<Record>, Refusal> {
        self.padding_valid = true;
        let mut end = start;
        let mut prefix = [0; PREFIX];
        if !self.packet(start, &mut end, &mut prefix)? {
            return Ok(None);
        }
        let Some(record) = Prefix::read(&prefix).filter(wanted) else {
            return Ok(None);
        };
        if record.length as u64 + 4 > self.extent - end {
            return Ok(None);
        }
        // The stated length is untrusted: bytes above the batch bound are verified
        // through the same buffer and not kept.
        let keep = record.length.min(MAX_BATCH_BYTES);
        if scratch.len() < keep {
            scratch
                .try_reserve(keep - scratch.len())
                .map_err(|_| Refusal::Full)?;
            scratch.resize(keep, 0);
        }
        let mut sum = Checksum::default();
        sum.update(&prefix);
        let mut left = record.length;
        while left != 0 {
            let part = &mut scratch[..left.min(keep)];
            if !self.packet(start, &mut end, part)? {
                return Ok(None);
            }
            sum.update(part);
            left -= part.len();
        }
        let mut trailer = [0; 4];
        if !self.packet(start, &mut end, &mut trailer)? {
            return Ok(None);
        }
        let crc = sum.finish();
        let valid = trailer == crc.to_le_bytes();
        #[cfg(test)]
        let valid = valid || self.ignore_checksum;
        Ok(valid.then_some(Record {
            end,
            crc,
            prefix: record,
        }))
    }
}

struct Prefix {
    length: usize,
    number: u64,
    through: u64,
    previous: u32,
}

impl Prefix {
    fn read(bytes: &[u8]) -> Option<Self> {
        let length = u32_at(bytes, 0)?;
        (!length == u32_at(bytes, 4)?).then_some(Self {
            length: length as usize,
            number: u64_at(bytes, 8)?,
            through: u64_at(bytes, 16)?,
            previous: u32_at(bytes, 24)?,
        })
    }

    fn chains(&self, next: Option<u64>, previous: u32) -> bool {
        Some(self.number) == next && self.previous == previous
    }
}

struct Record {
    end: u64,
    crc: u32,
    prefix: Prefix,
}

pub(crate) fn validate(
    files: &mut impl FileLayer,
    file: FileNumber,
    head: &Head,
    #[cfg(test)] defect: super::checks::Defect,
) -> Result<(Log, Rows, u64), Refusal> {
    let mut reader = Reader {
        files,
        file,
        extent: head.extent,
        padding_valid: true,
        cache: [(0, [0; PAGE]); 2],
        #[cfg(test)]
        ignore_checksum: defect == super::checks::Defect::Checksum,
    };
    let mut log = Log {
        end: UNIT,
        record_bytes: 0,
        number: head.first - 1,
        through: head.first - 1,
        previous: head.previous,
    };
    let mut rows = Rows::default();
    let mut scratch = Vec::new();
    loop {
        let aligned = boundary(log.end)?;
        let next = log.number.checked_add(1);
        let previous = log.previous;
        let mut found = None;
        if aligned != log.end {
            let flushed = |p: &Prefix| p.chains(next, previous) && p.through >= log.number;
            found = reader.record(aligned, &flushed, &mut scratch)?;
        }
        if found.is_none() {
            found = reader.record(log.end, &|_| true, &mut scratch)?;
        }
        let sequence = || damage("complete log record does not follow its predecessor");
        let Some(record) = found else {
            let nearby = |p: &Prefix| Some(p.number) == next || p.previous == previous;
            if aligned != log.end && reader.record(aligned, &nearby, &mut scratch)?.is_some() {
                return Err(sequence());
            }
            break;
        };
        let prefix = record.prefix;
        if !prefix.chains(next, previous) || prefix.through >= prefix.number {
            return Err(sequence());
        }
        let entries = || damage("complete log record has invalid entries or continuation");
        if !reader.padding_valid || prefix.length > MAX_BATCH_BYTES {
            return Err(entries());
        }
        let mut edits = &scratch[..prefix.length];
        #[cfg(test)]
        let mut seen = false;
        while let Some((key, value)) = decode_entry(&mut edits) {
            #[cfg(test)]
            {
                if defect == super::checks::Defect::DropLastEdit && seen && edits.is_empty() {
                    break;
                }
                seen = true;
            }
            rows.apply(key, value);
        }
        // The rows are dropped with the refusal, so an entry is applied as it decodes.
        if !edits.is_empty() {
            return Err(entries());
        }
        log = Log {
            end: record.end,
            record_bytes: log.record_bytes + (RECORD_OVERHEAD + prefix.length) as u64,
            number: prefix.number,
            through: prefix.through,
            previous: record.crc,
        };
    }

    let aligned = boundary(log.end)?;
    let mut keep = head.extent.min(aligned);
    if keep > log.end {
        let mut tail = [0; PAGE];
        let tail = &mut tail[..(keep - log.end) as usize];
        let mut at = log.end;
        if !reader.packet(at, &mut at, tail)? || tail.iter().any(|&byte| byte != 0) {
            keep = log.end;
        }
    }
    #[cfg(test)]
    {
        reader.ignore_checksum = false;
    }
    let mut probe = aligned;
    while probe < head.extent {
        let later = |p: &Prefix| p.through > log.number && p.through < p.number;
        if reader.record(probe, &later, &mut scratch)?.is_some() && reader.padding_valid {
            return Err(damage(
                "a surviving record proves that flushed log data is missing",
            ));
        }
        probe = boundary(probe.checked_add(1).ok_or(Refusal::Full)?)?;
    }
    Ok((log, rows, keep))
}

pub(crate) fn repair(
    files: &mut impl FileLayer,
    file: FileNumber,
    extent: u64,
    keep: u64,
    mut log: Log,
    #[cfg(test)] defect: super::checks::Defect,
) -> Result<Option<Log>, OpenFailure> {
    let aligned = boundary(log.end)?;
    let repair = |error| OpenFailure {
        refusal: file_error(error),
        during_repair: true,
    };
    if extent > keep {
        files.truncate(file, keep).map_err(repair)?;
    }
    let certification = (|| {
        if aligned != keep {
            files.truncate(file, aligned)?;
        }
        files.flush(file)
    })();
    match certification {
        Ok(()) => {}
        #[cfg(test)]
        Err(FileRefusal::NoSpace) if defect == super::checks::Defect::HideFullRepair => {
            return Err(repair(FileRefusal::NoSpace));
        }
        Err(FileRefusal::NoSpace) => return Ok(None),
        Err(error) => return Err(repair(error)),
    }
    log.end = aligned;
    #[cfg(test)]
    if defect == super::checks::Defect::StaleOpenThrough {
        return Ok(Some(log));
    }
    log.through = log.number;
    Ok(Some(log))
}
