//! Builds a byte store's files byte by byte from the text of LLP 1172.026.004.000
//! §4 to §7. It shares no code with the reader: its checksum is computed bit by bit, and
//! its filter is built as one number of 128 bits.

use core::ops::Range;
use std::{collections::BTreeMap, vec, vec::Vec};

use exact_store_files::FileNumber;

pub(crate) type Files = BTreeMap<FileNumber, Vec<u8>>;
/// A key and its value, or `None` for a delete.
pub(crate) type Entry = (Vec<u8>, Option<Vec<u8>>);

pub(crate) const MAGIC: [u8; 8] = [0x45, 0x78, 0x42, 0x53, 0x0D, 0x0A, 0x1A, 0x00];
pub(crate) const SLOT: usize = 184;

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
    /// Each run's file number, length and footer checksum, newest first.
    pub runs: Vec<(u32, u64, u32)>,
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
        bytes.extend((self.runs.len() as u32).to_le_bytes());
        for (number, length, footer) in &self.runs {
            bytes.extend(number.to_le_bytes());
            bytes.extend(length.to_le_bytes());
            bytes.extend(footer.to_le_bytes());
        }
        bytes.extend((self.logs.len() as u32).to_le_bytes());
        for log in &self.logs {
            bytes.extend(log.to_le_bytes());
        }
        bytes.extend(self.first.to_le_bytes());
        let sum = crc(&bytes);
        bytes.extend(sum.to_le_bytes());
        bytes
    }

    /// The manifest followed by zeros to the slot's 184 bytes.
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
    /// Where the leaf entry of each block holds the block's filter, in block order.
    pub filters: Vec<usize>,
    /// Every page of the index, from the first leaf page to the footer.
    pub index: Range<usize>,
    /// Each page in the order written, the root last, with where the entry that names it
    /// states its checksum: an entry of the page above, or the footer for the root.
    pub pages: Vec<(Range<usize>, usize)>,
    pub depth: usize,
}

impl Run {
    pub fn footer_sum(&self) -> u32 {
        let at = self.bytes.len() - 4;
        u32::from_le_bytes(self.bytes[at..].try_into().unwrap())
    }

    /// What a manifest records of this run under the file number `number`.
    pub fn named(&self, number: u32) -> (u32, u64, u32) {
        (number, self.bytes.len() as u64, self.footer_sum())
    }

    /// Makes every checksum of the index and the footer right again after an edit of a
    /// page's entries, so only the rules of the text can refuse what the edit left.
    pub fn resealed(mut self) -> Self {
        for (page, stated) in &self.pages {
            let sum = crc(&self.bytes[page.start..page.end - 4]).to_le_bytes();
            self.bytes[page.end - 4..page.end].copy_from_slice(&sum);
            self.bytes[*stated..stated + 4].copy_from_slice(&sum);
        }
        let footer = self.bytes.len() - 40;
        reseal(&mut self.bytes, footer..footer + 36, footer + 36);
        self
    }

    /// The run with the filter of block `block` replaced, under checksums that hold from
    /// its leaf page up to the footer.
    pub fn filtered(mut self, block: usize, filter: [u8; 16]) -> Self {
        let at = self.filters[block];
        self.bytes[at..at + 16].copy_from_slice(&filter);
        self.resealed()
    }
}

/// §7: the 128 bits the keys set, six each, as the 16 bytes of one little-endian number:
/// bit `b` is then the bit of value 2 to the `b mod 8` in byte `b / 8`.
pub(crate) fn filter<'a>(keys: impl IntoIterator<Item = &'a Vec<u8>>) -> [u8; 16] {
    let mut bits = 0u128;
    for key in keys {
        let sum = crc(key);
        let (low, high) = (u128::from(sum % 65_536), u128::from(sum / 65_536));
        let step = if high % 2 == 0 { high + 1 } else { high };
        for i in 0..6 {
            bits |= 1 << ((low + i * step) % 128);
        }
    }
    bits.to_le_bytes()
}

/// §7: the footer's row count in its low 48 bits and maximum key length above them.
pub(crate) fn shape(count: u64, max_key: u64) -> u64 {
    count | (max_key << 48)
}

/// A run of the given blocks, with the footer's shape and last commit as stated, and a
/// footer that counts no delete.
pub(crate) fn run_of(blocks: &[Vec<Entry>], shape: u64, last: u64) -> Run {
    run_with(blocks, (shape, 0, last), 0)
}

/// A run of the given blocks under a footer that states this shape, this count of
/// deletes and this last commit.
pub(crate) fn run_stating(blocks: &[Vec<Entry>], shape: u64, deletes: u64, last: u64) -> Run {
    run_with(blocks, (shape, deletes, last), 0)
}

/// A run of the given blocks with `gap` bytes that no page holds between its first two
/// levels. The footer states `shape`, `deletes` and `last`.
fn run_with(blocks: &[Vec<Entry>], (shape, deletes, last): (u64, u64, u64), gap: usize) -> Run {
    let mut bytes = header(3, 0);
    let mut spans = Vec::new();
    // What the level being written names: a first key, an offset, a length and what its
    // entry holds before the key, which is a block's filter or the checksum that ends a
    // page.
    let mut named: Vec<(Vec<u8>, usize, usize, Vec<u8>)> = Vec::new();
    for block in blocks {
        let at = bytes.len();
        let body = entries(block);
        bytes.extend(&body);
        bytes.extend(crc(&body).to_le_bytes());
        spans.push(at..bytes.len());
        let bits = filter(block.iter().map(|(key, _)| key));
        named.push((block[0].0.clone(), at, bytes.len() - at, bits.to_vec()));
    }
    let index_at = bytes.len();
    let mut pages: Vec<(Range<usize>, usize)> = Vec::new();
    let mut filters = Vec::new();
    let mut depth = 0;
    loop {
        depth += 1;
        if depth == 2 {
            bytes.resize(bytes.len() + gap, 0xEE);
        }
        // Each page of this level: its entries, and for each entry the block or page it
        // names with where in this page its filter or checksum is stated.
        type Page = (Vec<u8>, Vec<(usize, usize)>);
        let mut level: Vec<Page> = vec![(Vec::new(), Vec::new())];
        for (key, at, length, held) in &named {
            let size = 14 + held.len() + key.len();
            if level.last().unwrap().0.len() + size + 4 > 4096 {
                level.push((Vec::new(), Vec::new()));
            }
            let (page, children) = level.last_mut().unwrap();
            page.extend((key.len() as u16).to_le_bytes());
            page.extend((*at as u64).to_le_bytes());
            page.extend((*length as u32).to_le_bytes());
            children.push((*at, page.len()));
            page.extend(held);
            page.extend(key);
        }
        let key_end = if depth > 1 { 18 } else { 30 };
        let mut above = Vec::new();
        for (page, children) in level {
            let at = bytes.len();
            for (child, stated) in children {
                if depth == 1 {
                    filters.push(at + stated);
                } else {
                    let child = pages.iter().position(|(span, _)| span.start == child);
                    pages[child.unwrap()].1 = at + stated;
                }
            }
            let key = page.get(..2).map(|n| {
                page[key_end..key_end + usize::from(u16::from_le_bytes([n[0], n[1]]))].to_vec()
            });
            let sum = crc(&page).to_le_bytes();
            bytes.extend(&page);
            bytes.extend(sum);
            pages.push((at..bytes.len(), 0));
            above.push((key.unwrap_or_default(), at, bytes.len() - at, sum.to_vec()));
        }
        named = above;
        if named.len() == 1 {
            break;
        }
    }
    let footer_at = bytes.len();
    let (_, _, root, sum) = named[0].clone();
    pages.last_mut().unwrap().1 = footer_at + 8;
    bytes.extend(((footer_at - index_at) as u32).to_le_bytes());
    bytes.extend((root as u16).to_le_bytes());
    bytes.extend((depth as u16).to_le_bytes());
    bytes.extend(sum);
    bytes.extend(shape.to_le_bytes());
    bytes.extend(deletes.to_le_bytes());
    bytes.extend(last.to_le_bytes());
    let sum = crc(&bytes[footer_at..]);
    bytes.extend(sum.to_le_bytes());
    Run {
        bytes,
        blocks: spans,
        filters,
        index: index_at..footer_at,
        pages,
        depth,
    }
}

/// A run of rows in key order: a block ends before the next entry would take it
/// above 4,096 bytes with its checksum, and a larger entry has its own block. The
/// footer counts the rows and records the length of their longest key.
pub(crate) fn run(rows: &[(Vec<u8>, Vec<u8>)], last: u64) -> Run {
    gapped(rows, last, 0)
}

/// The same run with `gap` bytes that no page holds between its first two levels.
pub(crate) fn gapped(rows: &[(Vec<u8>, Vec<u8>)], last: u64, gap: usize) -> Run {
    let puts: Vec<Entry> = rows.iter().cloned().map(|(k, v)| (k, Some(v))).collect();
    packed(&puts, last, gap)
}

/// A run of entries in key order, some of them deletes, packed into blocks as `run`
/// packs rows. The footer counts the entries and the deletes among them.
pub(crate) fn layer(entries: &[Entry], last: u64) -> Run {
    packed(entries, last, 0)
}

fn packed(entries: &[Entry], last: u64, gap: usize) -> Run {
    let mut blocks: Vec<Vec<Entry>> = Vec::new();
    let mut size = 0;
    for (key, value) in entries {
        let entry = 6 + key.len() + value.as_ref().map_or(0, Vec::len);
        if blocks.is_empty() || size + entry + 4 > 4096 {
            blocks.push(Vec::new());
            size = 0;
        }
        size += entry;
        blocks
            .last_mut()
            .unwrap()
            .push((key.clone(), value.clone()));
    }
    let longest = entries.iter().map(|(key, _)| key.len()).max().unwrap_or(0);
    let deletes = entries.iter().filter(|(_, value)| value.is_none()).count();
    let stated = (
        shape(entries.len() as u64, longest as u64),
        deletes as u64,
        last,
    );
    run_with(&blocks, stated, gap)
}
