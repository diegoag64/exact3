//! Builds a byte store's files byte by byte from the text of LLP 1172.026.004.000
//! §4 to §7. It shares no code with the reader: its checksum is computed bit by bit.

use core::ops::Range;
use std::{collections::BTreeMap, vec, vec::Vec};

use exact_store_files::FileNumber;

pub(crate) type Files = BTreeMap<FileNumber, Vec<u8>>;
/// A key and its value, or `None` for a delete.
pub(crate) type Entry = (Vec<u8>, Option<Vec<u8>>);

pub(crate) const MAGIC: [u8; 8] = [0x45, 0x78, 0x42, 0x53, 0x0D, 0x0A, 0x1A, 0x00];
pub(crate) const SLOT: usize = 132;

/// CRC-32C (RFC 3720 appendix B.4), reflected, one bit at a time.
pub(crate) fn crc(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for byte in bytes {
        c ^= u32::from(*byte);
        for _ in 0..8 {
            c = (c >> 1) ^ (0x82F6_3B78 & (c & 1).wrapping_neg());
        }
    }
    !c
}

/// §4: the 16 bytes every file begins with.
pub(crate) fn header(kind: u8, unit: u8) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend(1u16.to_le_bytes());
    bytes.extend([kind, unit]);
    let sum = crc(&bytes);
    bytes.extend(sum.to_le_bytes());
    bytes
}

/// Rewrites the four bytes at `at` with the checksum of `covered`.
pub(crate) fn reseal(bytes: &mut [u8], covered: Range<usize>, at: usize) {
    let sum = crc(&bytes[covered]);
    bytes[at..at + 4].copy_from_slice(&sum.to_le_bytes());
}

/// §6: one manifest.
#[derive(Clone, Debug)]
pub(crate) struct Manifest {
    pub generation: u64,
    pub epoch: u64,
    pub next: u32,
    pub run: u32,
    pub run_len: u64,
    pub run_footer: u32,
    pub logs: Vec<u32>,
    pub first: u64,
}

impl Manifest {
    /// The manifest alone, shorter than the slot a publish writes.
    pub fn unpadded(&self) -> Vec<u8> {
        let mut bytes = header(1, 0);
        bytes.extend(self.generation.to_le_bytes());
        bytes.extend(self.epoch.to_le_bytes());
        bytes.extend(self.next.to_le_bytes());
        bytes.extend(self.run.to_le_bytes());
        bytes.extend(self.run_len.to_le_bytes());
        bytes.extend(self.run_footer.to_le_bytes());
        bytes.extend((self.logs.len() as u32).to_le_bytes());
        for log in &self.logs {
            bytes.extend(log.to_le_bytes());
        }
        bytes.extend(self.first.to_le_bytes());
        let sum = crc(&bytes);
        bytes.extend(sum.to_le_bytes());
        bytes
    }

    /// The manifest followed by zeros to the slot's 132 bytes.
    pub fn slot(&self) -> Vec<u8> {
        let mut bytes = self.unpadded();
        bytes.resize(SLOT.max(bytes.len()), 0);
        bytes
    }
}

pub(crate) fn entries(entries: &[Entry]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (key, value) in entries {
        bytes.extend((key.len() as u16).to_le_bytes());
        bytes.extend(
            value
                .as_ref()
                .map_or(u32::MAX, |v| v.len() as u32)
                .to_le_bytes(),
        );
        bytes.extend(key);
        bytes.extend(value.iter().flatten());
    }
    bytes
}

/// §5: writes one record at `at`, starting each continuation in a later unit with
/// eight zero bytes. Returns the offset after the record and the record's checksum.
pub(crate) fn put_record(
    file: &mut Vec<u8>,
    at: usize,
    unit: usize,
    (number, flushed, before): (u64, u64, u32),
    body: &[u8],
) -> (usize, u32) {
    let mut record = Vec::new();
    record.extend((body.len() as u32).to_le_bytes());
    record.extend((!(body.len() as u32)).to_le_bytes());
    record.extend(number.to_le_bytes());
    record.extend(flushed.to_le_bytes());
    record.extend(before.to_le_bytes());
    record.extend(body);
    let sum = crc(&record);
    record.extend(sum.to_le_bytes());
    let mut written = Vec::new();
    for (i, byte) in record.iter().enumerate() {
        if i > 0 && (at + written.len()).is_multiple_of(unit) {
            written.extend([0; 8]);
        }
        written.push(*byte);
    }
    let end = at + written.len();
    if file.len() < end {
        file.resize(end, 0);
    }
    file[at..end].copy_from_slice(&written);
    (end, sum)
}

/// §5: a log as one writer leaves it.
#[derive(Clone, Debug)]
pub(crate) struct Log {
    pub bytes: Vec<u8>,
    /// Where each record was written.
    pub records: Vec<Range<usize>>,
    pub unit: usize,
    /// The checksum the next record names as its predecessor's.
    pub before: u32,
    pub next: u64,
    pub flushed: u64,
    /// A flush has completed since the last record, so the next begins on a boundary.
    align: bool,
}

impl Log {
    pub fn new(epoch: u64, first: u64) -> Self {
        Self::with_unit(epoch, first, 12)
    }

    pub fn with_unit(epoch: u64, first: u64, power: u8) -> Self {
        let unit = 1usize << power;
        let mut bytes = header(2, power);
        bytes.extend(epoch.to_le_bytes());
        bytes.extend(first.to_le_bytes());
        let sum = crc(&bytes[16..32]);
        bytes.extend(sum.to_le_bytes());
        bytes.resize(unit, 0);
        let before = crc(&bytes);
        Self {
            bytes,
            records: vec![],
            unit,
            before,
            next: first,
            flushed: 0,
            align: false,
        }
    }

    /// Zeros through the next unit boundary.
    pub fn pad(&mut self) -> &mut Self {
        let end = self.bytes.len().next_multiple_of(self.unit);
        self.bytes.resize(end, 0);
        self
    }

    /// A relaxed commit: one record, no flush.
    pub fn relaxed(&mut self, batch: &[Entry]) -> &mut Self {
        if self.align {
            self.pad();
            self.align = false;
        }
        let at = self.bytes.len();
        let fields = (self.next, self.flushed, self.before);
        let (end, sum) = put_record(&mut self.bytes, at, self.unit, fields, &entries(batch));
        self.records.push(at..end);
        self.before = sum;
        self.next += 1;
        self
    }

    /// A strict commit: one record and one flush.
    pub fn strict(&mut self, batch: &[Entry]) -> &mut Self {
        self.relaxed(batch);
        self.flushed = self.next - 1;
        self.align = true;
        self
    }
}

/// §7: a run and where its regions lie.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub bytes: Vec<u8>,
    pub blocks: Vec<Range<usize>>,
    pub index: Range<usize>,
}

impl Run {
    pub fn footer_sum(&self) -> u32 {
        let at = self.bytes.len() - 4;
        u32::from_le_bytes(self.bytes[at..].try_into().unwrap())
    }
}

/// §7: the footer's row count in its low 48 bits and maximum key length above them.
pub(crate) fn shape(count: u64, max_key: u64) -> u64 {
    count | (max_key << 48)
}

/// A run of the given blocks, with the footer's shape and last commit as stated.
pub(crate) fn run_of(blocks: &[Vec<Entry>], shape: u64, last: u64) -> Run {
    let mut bytes = header(3, 0);
    let (mut index, mut spans) = (Vec::new(), Vec::new());
    for block in blocks {
        let at = bytes.len();
        let body = entries(block);
        bytes.extend(&body);
        bytes.extend(crc(&body).to_le_bytes());
        spans.push(at..bytes.len());
        let first = &block[0].0;
        index.extend((first.len() as u16).to_le_bytes());
        index.extend((at as u64).to_le_bytes());
        index.extend(((bytes.len() - at) as u32).to_le_bytes());
        index.extend(first);
    }
    let index_at = bytes.len();
    bytes.extend(&index);
    bytes.extend(crc(&index).to_le_bytes());
    let index_span = index_at..bytes.len();
    let footer_at = bytes.len();
    bytes.extend((index_at as u64).to_le_bytes());
    bytes.extend((index_span.len() as u32).to_le_bytes());
    bytes.extend(shape.to_le_bytes());
    bytes.extend(last.to_le_bytes());
    let sum = crc(&bytes[footer_at..]);
    bytes.extend(sum.to_le_bytes());
    Run {
        bytes,
        blocks: spans,
        index: index_span,
    }
}

/// A run of rows in key order: a block ends before the next entry would take it
/// above 4,096 bytes with its checksum, and a larger entry has its own block. The
/// footer counts the rows and records the length of their longest key.
pub(crate) fn run(rows: &[(Vec<u8>, Vec<u8>)], last: u64) -> Run {
    let mut blocks: Vec<Vec<Entry>> = Vec::new();
    let mut size = 0;
    for (key, value) in rows {
        let entry = 6 + key.len() + value.len();
        if blocks.is_empty() || size + entry + 4 > 4096 {
            blocks.push(Vec::new());
            size = 0;
        }
        size += entry;
        blocks
            .last_mut()
            .unwrap()
            .push((key.clone(), Some(value.clone())));
    }
    let longest = rows.iter().map(|(key, _)| key.len()).max().unwrap_or(0);
    run_of(&blocks, shape(rows.len() as u64, longest as u64), last)
}
