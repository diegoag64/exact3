use super::format::{
    boundary, checksum, damage, file_error, header, kind, u32_at, u64_at, word, UNIT,
};
use super::{OpenFailure, Rows};
use exact_store_api::{validate_key, Batch, Epoch, Refusal, MAX_BATCH_BYTES};
use exact_store_files::{FileLayer, FileNumber, Refusal as FileRefusal};

const PAGE: usize = UNIT as usize;
const PREFIX: usize = 28;
const MAX_ENTRIES: usize = MAX_BATCH_BYTES * 7;

pub(crate) struct Log {
    pub(crate) end: u64,
    pub(crate) number: u64,
    pub(crate) through: u64,
    pub(crate) previous: u32,
}

pub(crate) struct Head {
    pub(crate) epoch: Epoch,
    previous: u32,
    extent: u64,
}

pub(crate) fn head(
    files: &mut impl FileLayer,
    file: FileNumber,
    reserved: bool,
) -> Result<Option<Head>, Refusal> {
    let extent = match files.len(file) {
        Err(FileRefusal::NotFound) if reserved => return Ok(None),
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
        || u32_at(&bytes, 32) != Some(checksum(&[&bytes[16..32]]))
        || bytes[36..].iter().any(|&byte| byte != 0)
        || u64_at(&bytes, 24) != Some(1)
    {
        return Err(damage("invalid first log unit"));
    }
    Ok(Some(Head {
        epoch: u64_at(&bytes, 16).ok_or_else(|| damage("log epoch is missing"))?,
        previous: checksum(&[&bytes]),
        extent,
    }))
}

pub(crate) fn initialize(
    files: &mut impl FileLayer,
    file: FileNumber,
    epoch: Epoch,
) -> Result<Log, Refusal> {
    let mut first = header(2);
    first.extend(epoch.to_le_bytes());
    first.extend(1u64.to_le_bytes());
    first.extend(checksum(&[&first[16..]]).to_le_bytes());
    first.resize(PAGE, 0);
    files.write(file, 0, &first).map_err(file_error)?;
    files.flush(file).map_err(file_error)?;
    Ok(Log {
        end: UNIT,
        number: 0,
        through: 0,
        previous: checksum(&[&first]),
    })
}

pub(crate) fn encode(batch: &Batch, log: &Log, number: u64) -> (Vec<u8>, u32) {
    let length: usize = batch
        .entries()
        .map(|(key, value)| 6 + key.len() + value.map_or(0, <[u8]>::len))
        .sum();
    let mut bytes = Vec::with_capacity(length + PREFIX + 4);
    let length = length as u32;
    bytes.extend(length.to_le_bytes());
    bytes.extend((!length).to_le_bytes());
    bytes.extend(number.to_le_bytes());
    bytes.extend(log.through.to_le_bytes());
    bytes.extend(log.previous.to_le_bytes());
    for (key, value) in batch.entries() {
        bytes.extend((key.len() as u16).to_le_bytes());
        bytes.extend(
            value
                .map_or(u32::MAX, |value| value.len() as u32)
                .to_le_bytes(),
        );
        bytes.extend(key);
        if let Some(value) = value {
            bytes.extend(value);
        }
    }
    let crc = checksum(&[&bytes]);
    bytes.extend(crc.to_le_bytes());
    let first = (UNIT - log.end % UNIT) as usize;
    if bytes.len() <= first {
        return (bytes, crc);
    }
    let extra = (bytes.len() - first).div_ceil(PAGE - 8) * 8;
    let mut framed = Vec::with_capacity(bytes.len() + extra);
    framed.extend(&bytes[..first]);
    for part in bytes[first..].chunks(PAGE - 8) {
        framed.extend([0; 8]);
        framed.extend(part);
    }
    (framed, crc)
}

struct Reader<'a, F> {
    files: &'a mut F,
    file: FileNumber,
    extent: u64,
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
                if available < 8 || contents[..8] != [0; 8] {
                    return Ok(false);
                }
                local = 8;
                *pos += 8;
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
        wanted: impl FnOnce(u64, u64, u32) -> bool,
    ) -> Result<Option<Record>, Refusal> {
        let mut end = start;
        let mut prefix = [0; PREFIX];
        if !self.packet(start, &mut end, &mut prefix)? {
            return Ok(None);
        }
        let Some(record) = parse_prefix(&prefix, wanted) else {
            return Ok(None);
        };
        if (record.length as u64 + 4) > self.extent - end {
            return Ok(None);
        }
        let mut body = vec![0; record.length + 4];
        if !self.packet(start, &mut end, &mut body)? {
            return Ok(None);
        }
        let crc = checksum(&[&prefix, &body[..record.length]]);
        let valid = u32_at(&body, record.length) == Some(crc);
        #[cfg(test)]
        let valid = valid || self.ignore_checksum;
        if !valid {
            return Ok(None);
        }
        body.truncate(record.length);
        Ok(Some(Record {
            end,
            body,
            crc,
            prefix: record,
        }))
    }
}

struct Prefix {
    length: usize,
    number: u64,
    through: u64,
}

fn parse_prefix(bytes: &[u8], wanted: impl FnOnce(u64, u64, u32) -> bool) -> Option<Prefix> {
    let length = u32_at(bytes, 0)?;
    let number = u64_at(bytes, 8)?;
    let through = u64_at(bytes, 16)?;
    if !length != u32_at(bytes, 4)?
        || length as usize > MAX_ENTRIES
        || through >= number
        || !wanted(number, through, u32_at(bytes, 24)?)
    {
        return None;
    }
    Some(Prefix {
        length: length as usize,
        number,
        through,
    })
}

struct Record {
    end: u64,
    body: Vec<u8>,
    crc: u32,
    prefix: Prefix,
}

type Entry<'a> = (&'a [u8], Option<&'a [u8]>);

fn entries(mut bytes: &[u8]) -> Option<Vec<Entry<'_>>> {
    let mut logical = 0;
    let mut entries = Vec::new();
    while !bytes.is_empty() {
        let key_size = u16::from_le_bytes(word(bytes, 0)?) as usize;
        let value_size = u32_at(bytes, 2)?;
        let key = bytes.get(6..)?.get(..key_size)?;
        validate_key(key).ok()?;
        bytes = bytes.get(6 + key_size..)?;
        let value = if value_size == u32::MAX {
            None
        } else {
            let (value, remaining) = bytes.split_at_checked(value_size as usize)?;
            bytes = remaining;
            Some(value)
        };
        logical += key.len() + value.map_or(0, <[u8]>::len);
        if logical > MAX_BATCH_BYTES {
            return None;
        }
        entries.push((key, value));
    }
    Some(entries)
}

pub(crate) fn recover(
    files: &mut impl FileLayer,
    file: FileNumber,
    head: &Head,
    #[cfg(test)] defect: super::checks::Defect,
) -> Result<(Log, Rows), OpenFailure> {
    let mut reader = Reader {
        files,
        file,
        extent: head.extent,
        cache: [(0, [0; PAGE]); 2],
        #[cfg(test)]
        ignore_checksum: defect == super::checks::Defect::Checksum,
    };
    let mut log = Log {
        end: UNIT,
        number: 0,
        through: 0,
        previous: head.previous,
    };
    let mut rows = Rows::new();
    loop {
        let aligned = boundary(log.end)?;
        let mut next = |start| {
            reader.record(start, |number, through, previous| {
                Some(number) == log.number.checked_add(1)
                    && previous == log.previous
                    && (through == log.through || (start == aligned && through == log.number))
                    && (start == log.end || through == log.number)
            })
        };
        let mut found = next(aligned)?;
        if found.is_none() && aligned != log.end {
            found = next(log.end)?;
        }
        let Some(record) = found else { break };
        let Some(edits) = entries(&record.body) else {
            break;
        };
        #[cfg(test)]
        let edits = {
            let mut edits = edits;
            if defect == super::checks::Defect::DropLastEdit && edits.len() > 1 {
                edits.pop();
            }
            edits
        };
        super::apply(&mut rows, edits);
        log = Log {
            end: record.end,
            number: record.prefix.number,
            through: record.prefix.through,
            previous: record.crc,
        };
    }

    let aligned = boundary(log.end)?;
    #[cfg(test)]
    {
        reader.ignore_checksum = false;
    }
    let mut probe = aligned;
    while probe < head.extent {
        if reader
            .record(probe, |_, through, _| through > log.number)?
            .is_some()
        {
            return Err(
                damage("a surviving record proves that flushed log data is missing").into(),
            );
        }
        probe = boundary(probe.checked_add(1).ok_or(Refusal::Full)?)?;
    }
    let repair = |error| OpenFailure {
        refusal: file_error(error),
        during_repair: true,
    };
    if head.extent > log.end {
        files.truncate(file, log.end).map_err(repair)?;
    }
    if aligned != head.extent.min(log.end) {
        files.truncate(file, aligned).map_err(repair)?;
    }
    files.flush(file).map_err(repair)?;
    log.end = aligned;
    log.through = log.number;
    Ok((log, rows))
}
