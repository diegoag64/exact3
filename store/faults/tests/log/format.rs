use exact_store_faults::{Edit, UNIT};
use exact_store_files::Refusal;

pub(super) fn num<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

const CRC32C: [u32; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < table.len() {
        let mut crc = byte as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ (0x82f63b78 & 0u32.wrapping_sub(crc & 1));
            bit += 1;
        }
        table[byte] = crc;
        byte += 1;
    }
    table
};

pub(crate) fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &byte| {
        (crc >> 8) ^ CRC32C[usize::from(crc as u8 ^ byte)]
    })
}

pub(super) fn encode(edits: &[Edit]) -> Result<Vec<u8>, Refusal> {
    let mut payload = Vec::new();
    for edit in edits {
        let (key, value) = match edit {
            Edit::Put(key, value) => (key, Some(value)),
            Edit::Delete(key) => (key, None),
        };
        let key_len = u16::try_from(key.len()).map_err(|_| Refusal::NoSpace)?;
        let value_len = match value {
            Some(value) => u32::try_from(value.len())
                .ok()
                .filter(|&len| len != u32::MAX)
                .ok_or(Refusal::NoSpace)?,
            None => u32::MAX,
        };
        payload.extend(key_len.to_le_bytes());
        payload.extend(value_len.to_le_bytes());
        payload.extend(key);
        if let Some(value) = value {
            payload.extend(value);
        }
    }
    Ok(payload)
}

pub(super) struct Record {
    pub(super) len: usize,
    pub(super) number: u64,
    pub(super) through: u64,
    pub(super) previous: u32,
    pub(super) checksum: u32,
    pub(super) edits: Vec<Edit>,
}

pub(super) fn decode(data: &[u8], at: usize, ignore_crc: bool, framed: bool) -> Option<Record> {
    let (prefix, _) = logical(data, at, 8, framed)?;
    let len = u32::from_le_bytes(num(&prefix, 0)?);
    if u32::from_le_bytes(num(&prefix, 4)?) != !len {
        return None;
    }
    let end = 28usize.checked_add(usize::try_from(len).ok()?)?;
    let (bytes, physical_len) = logical(data, at, end.checked_add(4)?, framed)?;
    let checksum = u32::from_le_bytes(num(&bytes, end)?);
    if !ignore_crc && checksum != crc(bytes.get(..end)?) {
        return None;
    }
    let mut payload = bytes.get(28..end)?;
    let mut edits = Vec::new();
    while !payload.is_empty() {
        let key_len = usize::from(u16::from_le_bytes(num(payload, 0)?));
        let value_len = u32::from_le_bytes(num(payload, 2)?);
        let (key, rest) = payload.get(6..)?.split_at_checked(key_len)?;
        payload = rest;
        if value_len == u32::MAX {
            edits.push(Edit::Delete(key.to_vec()));
        } else {
            let (value, rest) = payload.split_at_checked(usize::try_from(value_len).ok()?)?;
            payload = rest;
            edits.push(Edit::Put(key.to_vec(), value.to_vec()));
        }
    }
    Some(Record {
        len: physical_len,
        number: u64::from_le_bytes(num(&bytes, 8)?),
        through: u64::from_le_bytes(num(&bytes, 16)?),
        previous: u32::from_le_bytes(num(&bytes, 24)?),
        checksum,
        edits,
    })
}

const CONTINUATION: [u8; 8] = [0; 8];

pub(super) fn pack(bytes: Vec<u8>, at: usize, framed: bool) -> Vec<u8> {
    let limit = UNIT - at % UNIT;
    if !framed || bytes.len() <= limit {
        return bytes;
    }
    let mut data = bytes[..limit].to_vec();
    for chunk in bytes[limit..].chunks(UNIT - CONTINUATION.len()) {
        data.extend(CONTINUATION);
        data.extend(chunk);
    }
    data
}

fn logical(data: &[u8], at: usize, len: usize, framed: bool) -> Option<(Vec<u8>, usize)> {
    let raw = data.get(at..)?.get(..len)?;
    if !framed || len <= UNIT - at % UNIT {
        return Some((raw.to_vec(), len));
    }
    let mut bytes = Vec::with_capacity(len);
    let mut position = at;
    while bytes.len() < len {
        if position != at && position.is_multiple_of(UNIT) {
            let end = position.checked_add(CONTINUATION.len())?;
            if data.get(position..end)? != CONTINUATION {
                return None;
            }
            position = end;
        }
        let span = (len - bytes.len()).min(UNIT - position % UNIT);
        let end = position.checked_add(span)?;
        bytes.extend_from_slice(data.get(position..end)?);
        position = end;
    }
    Some((bytes, position - at))
}

pub fn boundary_lookalike() -> Vec<u8> {
    let mut payload = vec![0; UNIT - 35];
    let mut record = Vec::new();
    record.extend(0u32.to_le_bytes());
    record.extend(u32::MAX.to_le_bytes());
    record.extend(2u64.to_le_bytes());
    record.extend(1u64.to_le_bytes());
    record.extend(0u32.to_le_bytes());
    record.extend(crc(&record).to_le_bytes());
    payload.extend(record);
    payload
}
