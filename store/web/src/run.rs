use crate::format::{
    checksum, damage, decode_entry, encode_entry, file_error, kind, u32_at, u64_at, word,
};
use exact_store_api::{validate_key, Bound, Range, Refusal, MAX_BATCH_BYTES, MAX_KEY_BYTES};
use exact_store_files::{FileLayer, FileNumber};

pub(crate) const BLOCK_BYTES: usize = 4096;
const HEADER: u64 = 16;
const FOOTER: usize = 32;
const CHECKSUM: usize = 4;
use crate::format::ENTRY_HEADER;
const INDEX_HEADER: usize = 14;
const ROW_BITS: u32 = 48;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct File {
    pub(crate) number: FileNumber,
    pub(crate) length: u64,
    pub(crate) checksum: u32,
}

pub(crate) struct Run {
    pub(crate) file: File,
    pub(crate) index: Index,
    pub(crate) max_key: usize,
}

pub(crate) struct Block<'a> {
    pub(crate) first: &'a [u8],
    offset: u64,
    pub(crate) length: u32,
}

impl Run {
    pub(crate) fn open(files: &mut impl FileLayer, file: File, last: u64) -> Result<Self, Refusal> {
        if files.len(file.number).map_err(file_error)? != file.length {
            return Err(damage("run length differs from its manifest"));
        }
        let footer_at = file
            .length
            .checked_sub(FOOTER as u64)
            .filter(|&offset| offset >= HEADER + CHECKSUM as u64)
            .ok_or_else(|| damage("run footer is missing"))?;
        let mut header = [0; HEADER as usize];
        files
            .read(file.number, 0, &mut header)
            .map_err(file_error)?;
        let kind = kind(&header).map_err(|error| match error {
            Refusal::NotAByteStore => damage("manifest names a file with a damaged run header"),
            other => other,
        })?;
        if kind != 3 {
            return Err(damage("manifest names a file that is not a run"));
        }
        let mut footer = [0; FOOTER];
        files
            .read(file.number, footer_at, &mut footer)
            .map_err(file_error)?;
        let (index_at, index_length, shape) = (|| {
            let index_at = u64_at(&footer, 0)?;
            let index_length = u32_at(&footer, 8)?;
            if u32_at(&footer, 28)? != file.checksum
                || checksum(&[&footer[..28]]) != file.checksum
                || u64_at(&footer, 20)? != last
                || index_at < HEADER
                || index_at.checked_add(index_length.into())? != footer_at
                || index_length < CHECKSUM as u32
            {
                return None;
            }
            Some((index_at, index_length, u64_at(&footer, 12)?))
        })()
        .ok_or_else(|| damage("run footer failed validation"))?;
        let rows = shape & ((1 << ROW_BITS) - 1);
        let max_key = (shape >> ROW_BITS) as usize;
        let mut index = Index::default();
        index.grow(index_length as usize)?;
        index.end = index_length as usize;
        files
            .read(file.number, index_at, &mut index.bytes[..index.end])
            .map_err(file_error)?;
        index.validate(index_at, rows, max_key)?;
        Ok(Self {
            file,
            index,
            max_key,
        })
    }

    pub(crate) fn data_bytes(&self) -> u64 {
        self.index.len().checked_sub(1).map_or(0, |last| {
            let block = self.index.block(last);
            block.offset + u64::from(block.length) - HEADER
        })
    }

    fn partition(&self, key: &[u8], inclusive: bool) -> usize {
        let mut lo = 0;
        let mut hi = self.index.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let first = self.index.block(mid).first;
            if first < key || (inclusive && first == key) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    pub(crate) fn point_block(&self, key: &[u8]) -> Option<usize> {
        let index = self.partition(key, true).checked_sub(1)?;
        let block = self.index.block(index);
        (block.length as usize <= BLOCK_BYTES || block.first == key).then_some(index)
    }

    pub(crate) fn cursor(&self, range: Range<'_>) -> Cursor {
        let low = match range.lo {
            Bound::Included(key) | Bound::Excluded(key) => {
                self.partition(key, true).saturating_sub(1)
            }
            Bound::Unbounded => 0,
        };
        let high = match range.hi {
            Bound::Included(key) => self.partition(key, true),
            Bound::Excluded(key) => self.partition(key, false),
            Bound::Unbounded => self.index.len(),
        };
        Cursor::new(low..high, range.reverse)
    }

    pub(crate) fn read_block(
        &self,
        files: &mut impl FileLayer,
        index: usize,
        #[cfg(test)] defect: crate::checks::Defect,
    ) -> Result<DataBlock, Refusal> {
        let mut bytes = vec![0; self.index.block(index).length as usize];
        let mut entries = Vec::new();
        self.read_entries(
            files,
            index,
            &mut bytes,
            &mut |at, key, value| {
                entries.push((at, key.len(), value.len()));
            },
            #[cfg(test)]
            defect,
        )?;
        Ok(DataBlock { bytes, entries })
    }

    /// Answers the queries of one block, sorted by key, each as (block, key, position).
    pub(crate) fn read_points(
        &self,
        files: &mut impl FileLayer,
        mut group: &[(usize, &[u8], usize)],
        answers: &mut [Option<Vec<u8>>],
        #[cfg(test)] defect: crate::checks::Defect,
    ) -> Result<(), Refusal> {
        let Some((&(index, _, last), others)) = group.split_last() else {
            return Ok(());
        };
        let length = self.index.block(index).length as usize;
        let mut small = [0; BLOCK_BYTES];
        let mut large = Vec::new();
        let bytes = if length <= BLOCK_BYTES {
            &mut small[..length]
        } else {
            large.resize(length, 0);
            &mut large[..]
        };
        let mut whole = None;
        self.read_entries(
            files,
            index,
            bytes,
            &mut |at, candidate, value| {
                while let Some((&(_, key, position), rest)) = group.split_first() {
                    if key > candidate {
                        break;
                    }
                    if key == candidate && length <= BLOCK_BYTES {
                        answers[position] = Some(value.to_vec());
                    } else if key == candidate {
                        let start = at + candidate.len();
                        whole = Some(start..start + value.len());
                    }
                    group = rest;
                }
            },
            #[cfg(test)]
            defect,
        )?;
        // A block above 4,096 bytes has one entry, so every query names it and the
        // block's buffer becomes one of the answers.
        if let Some(range) = whole {
            let size = range.len();
            large.copy_within(range, 0);
            large.truncate(size);
            for &(_, _, position) in others {
                answers[position] = Some(large.clone());
            }
            answers[last] = Some(large);
        }
        Ok(())
    }

    pub(crate) fn read_entries(
        &self,
        files: &mut impl FileLayer,
        index: usize,
        bytes: &mut [u8],
        visit: &mut dyn FnMut(usize, &[u8], &[u8]),
        #[cfg(test)] defect: crate::checks::Defect,
    ) -> Result<(), Refusal> {
        let block = self.index.block(index);
        files
            .read(self.file.number, block.offset, bytes)
            .map_err(file_error)?;
        let verify = true;
        #[cfg(test)]
        let verify = verify && defect != crate::checks::Defect::UncheckedRunBlock;
        let mut left = payload(bytes, verify).ok_or_else(|| damage("run block checksum failed"))?;
        let next = (index + 1 < self.index.len()).then(|| self.index.block(index + 1).first);
        let mut previous = None;
        while !left.is_empty() {
            let at = bytes.len() - CHECKSUM - left.len() + ENTRY_HEADER;
            let (key, value) = decode_entry(&mut left)
                .and_then(|(key, value)| Some((key, value?)))
                .ok_or_else(|| damage("run block has an invalid entry"))?;
            if previous.is_none() && key != block.first
                || previous.is_some_and(|prev| prev >= key)
                || next.is_some_and(|next| key >= next)
                || key.len() > self.max_key
                || ENTRY_HEADER + key.len() + value.len() > MAX_BATCH_BYTES
                || (bytes.len() > BLOCK_BYTES && !left.is_empty())
            {
                return Err(damage("run block entries are out of bounds"));
            }
            visit(at, key, value);
            previous = Some(key);
        }
        if previous.is_none() {
            return Err(damage("run block is empty"));
        }
        Ok(())
    }
}

fn payload(bytes: &[u8], verify: bool) -> Option<&[u8]> {
    let end = bytes.len().checked_sub(CHECKSUM)?;
    let (data, _) = bytes.split_at(end);
    (!verify || checksum(&[data]) == u32_at(bytes, end)?).then_some(data)
}

// The file bytes grow from the front and their in-memory entry offsets grow from the back.
#[derive(Default)]
pub(crate) struct Index {
    bytes: Vec<u8>,
    end: usize,
    count: usize,
}

impl Index {
    fn grow(&mut self, extra: usize) -> Result<(), Refusal> {
        self.bytes.try_reserve_exact(extra).map_err(|_| {
            Refusal::HostFailure("no memory for the run index; free memory and retry".into())
        })?;
        self.bytes.resize(self.bytes.len() + extra, 0);
        Ok(())
    }

    fn validate(&mut self, data_end: u64, rows: u64, max_key: usize) -> Result<(), Refusal> {
        let invalid = || damage("run index failed validation");
        payload(self.encoded(), true).ok_or_else(|| damage("run index checksum failed"))?;
        let (mut at, mut blocks) = (0, 0);
        while let Some(key) = word(&self.bytes[..self.end - CHECKSUM], at) {
            at += INDEX_HEADER + u16::from_le_bytes(key) as usize;
            blocks += 1;
        }
        self.grow(blocks * 4)?;
        let mut at = 0;
        let mut end = HEADER;
        let mut longest = 0;
        while at < self.end - CHECKSUM {
            let entries = &self.bytes[..self.end - CHECKSUM];
            let block = Self::decode(entries, at).ok_or_else(invalid)?;
            if block.offset != end
                || !(11..=(MAX_BATCH_BYTES + CHECKSUM) as u32).contains(&block.length)
                || validate_key(block.first).is_err()
                || self.count != 0 && self.block(self.count - 1).first >= block.first
            {
                return Err(invalid());
            }
            end = block
                .offset
                .checked_add(block.length.into())
                .ok_or_else(invalid)?;
            let next = at + INDEX_HEADER + block.first.len();
            longest = longest.max(block.first.len());
            self.record(at).ok_or_else(invalid)?;
            at = next;
        }
        if end != data_end || (rows == 0) != (self.count == 0) || rows < self.count as u64 {
            return Err(invalid());
        }
        if max_key > MAX_KEY_BYTES || max_key < longest {
            return Err(damage("run maximum key length is invalid"));
        }
        Ok(())
    }

    pub(crate) fn len(&self) -> usize {
        self.count
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.bytes.capacity()
    }

    #[cfg(test)]
    pub(crate) fn widen(&mut self) {
        self.bytes.reserve_exact(self.bytes.len());
    }

    pub(crate) fn encoded(&self) -> &[u8] {
        &self.bytes[..self.end]
    }

    pub(crate) fn block(&self, index: usize) -> Block<'_> {
        let slot = self.bytes.len() - (index + 1) * 4;
        (index < self.count)
            .then(|| Self::decode(self.encoded(), u32_at(&self.bytes, slot)? as usize))
            .flatten()
            .expect("record stores only the offsets of entries that decode")
    }

    fn decode(bytes: &[u8], at: usize) -> Option<Block<'_>> {
        let length = u16::from_le_bytes(word(bytes, at)?) as usize;
        Some(Block {
            offset: u64_at(bytes, at + 2)?,
            length: u32_at(bytes, at + 10)?,
            first: bytes.get(at + INDEX_HEADER..)?.get(..length)?,
        })
    }

    fn room(&mut self, extra: usize) -> Result<(), Refusal> {
        let offsets = self.count * 4;
        let old = self.bytes.len();
        let needed = self.end.checked_add(offsets + extra).ok_or(Refusal::Full)?;
        if needed > old {
            let new = needed.checked_next_power_of_two().ok_or(Refusal::Full)?;
            self.grow(new - old)?;
            self.bytes.copy_within(old - offsets..old, new - offsets);
        }
        Ok(())
    }

    // The only writer of the offset table. It stores an offset once the entry there
    // decodes, which is what `block` relies on.
    fn record(&mut self, offset: usize) -> Option<()> {
        Self::decode(self.encoded(), offset)?;
        let stored = u32::try_from(offset).ok()?.to_le_bytes();
        self.count += 1;
        let slot = self.bytes.len() - self.count * 4;
        self.bytes[slot..slot + 4].copy_from_slice(&stored);
        Some(())
    }

    fn extend(&mut self, field: &[u8]) {
        let end = self.end + field.len();
        self.bytes[self.end..end].copy_from_slice(field);
        self.end = end;
    }

    fn push(&mut self, part: Block<'_>) -> Result<(), Refusal> {
        let offset = self.end;
        self.room(INDEX_HEADER + part.first.len() + 4)?;
        self.extend(&(part.first.len() as u16).to_le_bytes());
        self.extend(&part.offset.to_le_bytes());
        self.extend(&part.length.to_le_bytes());
        self.extend(part.first);
        self.record(offset).ok_or(Refusal::Full)
    }

    pub(crate) fn seal(&mut self, crc: u32) -> Result<u32, Refusal> {
        let length = u32::try_from(self.end + CHECKSUM).map_err(|_| Refusal::Full)?;
        self.room(CHECKSUM)?;
        self.extend(&crc.to_le_bytes());
        Ok(length)
    }
}

pub(crate) struct DataBlock {
    bytes: Vec<u8>,
    entries: Vec<(usize, usize, usize)>,
}

impl DataBlock {
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn entry(&self, index: usize) -> (&[u8], &[u8]) {
        let (start, key, value) = self.entries[index];
        let end = start + key;
        (&self.bytes[start..end], &self.bytes[end..end + value])
    }
}

// Used by the bounded writer to enqueue one complete block at a time.
#[derive(Default)]
pub(crate) struct BlockBuilder {
    pub(crate) bytes: Vec<u8>,
}

impl BlockBuilder {
    pub(crate) fn fits(&self, key: &[u8], value: &[u8]) -> bool {
        self.bytes.is_empty()
            || self.bytes.len() + ENTRY_HEADER + key.len() + value.len() + CHECKSUM <= BLOCK_BYTES
    }

    pub(crate) fn push(&mut self, key: &[u8], value: &[u8]) {
        encode_entry(&mut self.bytes, key, value);
    }

    pub(crate) fn finish(mut self, offset: u64, index: &mut Index) -> Result<Vec<u8>, Refusal> {
        append_checksum(&mut self.bytes);
        let (first, _) = decode_entry(&mut self.bytes.as_slice())
            .ok_or_else(|| damage("missing first run block entry"))?;
        index.push(Block {
            first,
            offset,
            length: self.bytes.len() as u32,
        })?;
        Ok(self.bytes)
    }
}

pub(crate) fn append_checksum(bytes: &mut Vec<u8>) -> u32 {
    let crc = checksum(&[bytes]);
    bytes.extend(crc.to_le_bytes());
    crc
}

pub(crate) fn footer(
    index_at: u64,
    index_len: u32,
    rows: u64,
    max_key: usize,
    last: u64,
) -> (Vec<u8>, u32) {
    let mut bytes = Vec::with_capacity(FOOTER);
    bytes.extend(index_at.to_le_bytes());
    bytes.extend(index_len.to_le_bytes());
    // The index has a 32-bit byte length, so 48 bits suffice for the row count.
    let shape = rows | ((max_key as u64) << ROW_BITS);
    bytes.extend(shape.to_le_bytes());
    bytes.extend(last.to_le_bytes());
    let crc = append_checksum(&mut bytes);
    (bytes, crc)
}

pub(crate) struct Cursor {
    next: Option<usize>,
    bounds: std::ops::Range<usize>,
    reverse: bool,
    current: Option<(DataBlock, usize)>,
}

impl Cursor {
    pub(crate) fn new(bounds: std::ops::Range<usize>, reverse: bool) -> Self {
        let next = if reverse {
            bounds.end.checked_sub(1)
        } else {
            Some(bounds.start)
        };
        Self {
            next,
            bounds,
            reverse,
            current: None,
        }
    }

    pub(crate) fn load(
        &mut self,
        run: &Run,
        read: impl FnOnce(usize) -> Result<DataBlock, Refusal>,
    ) -> Result<(), Refusal> {
        if self.current.is_none() {
            if let Some(index) = self
                .next
                .filter(|&index| index < run.index.len() && self.bounds.contains(&index))
            {
                let block = read(index)?;
                self.next = if self.reverse {
                    index.checked_sub(1)
                } else {
                    Some(index + 1)
                };
                let entry = if self.reverse { block.len() - 1 } else { 0 };
                self.current = Some((block, entry));
            }
        }
        Ok(())
    }

    pub(crate) fn entry(&self) -> Option<(&[u8], &[u8])> {
        self.current
            .as_ref()
            .map(|(block, index)| block.entry(*index))
    }

    pub(crate) fn advance(&mut self) {
        if let Some((block, index)) = &mut self.current {
            let next = if self.reverse {
                index.checked_sub(1)
            } else {
                Some(*index + 1).filter(|&next| next < block.len())
            };
            if let Some(next) = next {
                *index = next;
            } else {
                self.current = None;
            }
        }
    }
}
