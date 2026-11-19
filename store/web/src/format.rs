use exact_store_api::Refusal;
use exact_store_files::Refusal as FileRefusal;

pub(crate) const UNIT: u64 = 4096;
const MAGIC: &[u8] = b"ExBS\r\n\x1a\0";

pub(crate) fn damage(reason: &str) -> Refusal {
    Refusal::CannotRecover(reason.into())
}

pub(crate) fn file_error(error: FileRefusal) -> Refusal {
    match error {
        FileRefusal::NotFound | FileRefusal::ShortRead => damage("required file bytes are missing"),
        FileRefusal::NoSpace => Refusal::Full,
        FileRefusal::Host(reason) => Refusal::HostFailure(reason),
    }
}

pub(crate) fn word<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.get(..N)?.try_into().ok()
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    word(bytes, at).map(u32::from_le_bytes)
}

pub(crate) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    word(bytes, at).map(u64::from_le_bytes)
}

const fn crc_table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut index = 0;
    while index < table.len() {
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ (0x82f63b78 & 0u32.wrapping_sub(crc & 1));
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
}

pub(crate) fn checksum(parts: &[&[u8]]) -> u32 {
    const TABLE: [u32; 256] = crc_table();
    let mut crc = u32::MAX;
    for part in parts {
        for &byte in *part {
            crc = (crc >> 8) ^ TABLE[(crc as u8 ^ byte) as usize];
        }
    }
    !crc
}

pub(crate) fn header(kind: u8) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend([1, 0, kind, if kind == 2 { 12 } else { 0 }]);
    bytes.extend(checksum(&[&bytes]).to_le_bytes());
    bytes
}

pub(crate) fn kind(bytes: &[u8]) -> Result<u8, Refusal> {
    if !MAGIC.starts_with(&bytes[..bytes.len().min(MAGIC.len())]) {
        return Err(Refusal::NotAByteStore);
    }
    let head = bytes
        .get(..12)
        .ok_or_else(|| damage("incomplete file header"))?;
    if u32_at(bytes, 12) != Some(checksum(&[head])) {
        return Err(damage("file header checksum failed"));
    }
    let version = u16::from_le_bytes([head[8], head[9]]) as u32;
    if version != 1 || (head[10] == 2 && head[11] != 12) {
        return Err(Refusal::UnsupportedFormat { version });
    }
    if !matches!(head[10], 1..=3) || (head[10] != 2 && head[11] != 0) {
        return Err(damage("invalid file kind or tear unit"));
    }
    Ok(head[10])
}

pub(crate) fn boundary(offset: u64) -> Result<u64, Refusal> {
    offset.checked_next_multiple_of(UNIT).ok_or(Refusal::Full)
}
