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
    pub(crate) blocks: Vec<Block>,
    pub(crate) max_key: usize,
}

pub(crate) struct Block {
    pub(crate) first: Vec<u8>,
    offset: u64,
    length: u32,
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
        let mut index = Vec::new();
        index
            .try_reserve_exact(index_length as usize)
            .map_err(|_| Refusal::Full)?;
        index.resize(index_length as usize, 0);
        files
            .read(file.number, index_at, &mut index)
            .map_err(file_error)?;
        let index = payload(&index, true).ok_or_else(|| damage("run index checksum failed"))?;
        let rows = shape & ((1 << ROW_BITS) - 1);
        let max_key = (shape >> ROW_BITS) as usize;
        let blocks = decode_index(index, index_at, rows)
            .ok_or_else(|| damage("run index failed validation"))?;
        let max_key = if rows != 0 && max_key == 0 {
            MAX_KEY_BYTES
        } else {
            max_key
        };
        if max_key > MAX_KEY_BYTES || blocks.iter().any(|block| block.first.len() > max_key) {
            return Err(damage("run maximum key length is invalid"));
        }
        Ok(Self {
            file,
            blocks,
            max_key,
        })
    }

    pub(crate) fn data_bytes(&self) -> u64 {
        self.blocks
            .last()
            .map_or(0, |block| block.offset + u64::from(block.length) - HEADER)
    }

    pub(crate) fn block_for(&self, key: &[u8]) -> Option<usize> {
        self.blocks
            .partition_point(|block| block.first.as_slice() <= key)
            .checked_sub(1)
    }

    pub(crate) fn cursor(&self, range: Range<'_>) -> Cursor {
        let low = match range.lo {
            Bound::Included(key) | Bound::Excluded(key) => self.block_for(key).unwrap_or(0),
            Bound::Unbounded => 0,
        };
        let high = match range.hi {
            Bound::Included(key) => self
                .blocks
                .partition_point(|block| block.first.as_slice() <= key),
            Bound::Excluded(key) => self
                .blocks
                .partition_point(|block| block.first.as_slice() < key),
            Bound::Unbounded => self.blocks.len(),
        };
        Cursor::new(low..high, range.reverse)
    }

    pub(crate) fn read_block(
        &self,
        files: &mut impl FileLayer,
        index: usize,
        #[cfg(test)] defect: crate::checks::Defect,
    ) -> Result<DataBlock, Refusal> {
        let block = &self.blocks[index];
        let mut bytes = vec![0; block.length as usize];
        files
            .read(self.file.number, block.offset, &mut bytes)
            .map_err(file_error)?;
        let verify = true;
        #[cfg(test)]
        let verify = verify && defect != crate::checks::Defect::UncheckedRunBlock;
        let mut left =
            payload(&bytes, verify).ok_or_else(|| damage("run block checksum failed"))?;
        let mut entries = Vec::new();
        let mut previous = None;
        while !left.is_empty() {
            let at = bytes.len() - CHECKSUM - left.len();
            let (key, value) = decode_entry(&mut left)
                .and_then(|(key, value)| Some((key, value?)))
                .ok_or_else(|| damage("run block has an invalid entry"))?;
            if previous.is_none() && key != block.first
                || previous.is_some_and(|prev| prev >= key)
                || self
                    .blocks
                    .get(index + 1)
                    .is_some_and(|next| key >= next.first.as_slice())
                || key.len() + value.len() > MAX_BATCH_BYTES
            {
                return Err(damage("run block entries are out of bounds"));
            }
            entries.push((at + ENTRY_HEADER, key.len(), value.len()));
            previous = Some(key);
        }
        if entries.is_empty() {
            return Err(damage("run block is empty"));
        }
        Ok(DataBlock { bytes, entries })
    }
}

fn payload(bytes: &[u8], verify: bool) -> Option<&[u8]> {
    let end = bytes.len().checked_sub(CHECKSUM)?;
    let (data, _) = bytes.split_at(end);
    (!verify || checksum(&[data]) == u32_at(bytes, end)?).then_some(data)
}

fn decode_index(mut bytes: &[u8], index_at: u64, rows: u64) -> Option<Vec<Block>> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut end = HEADER;
    while !bytes.is_empty() {
        let key_length = u16::from_le_bytes(word(bytes, 0)?) as usize;
        let offset = u64_at(bytes, 2)?;
        let length = u32_at(bytes, 10)?;
        let (first, rest) = bytes.get(INDEX_HEADER..)?.split_at_checked(key_length)?;
        validate_key(first).ok()?;
        if offset != end
            || !(11..=(ENTRY_HEADER + MAX_BATCH_BYTES + CHECKSUM) as u32).contains(&length)
            || blocks
                .last()
                .is_some_and(|block| block.first.as_slice() >= first)
        {
            return None;
        }
        end = offset.checked_add(length.into())?;
        blocks.push(Block {
            first: first.to_vec(),
            offset,
            length,
        });
        bytes = rest;
    }
    (end == index_at && (rows == 0) == blocks.is_empty() && rows >= blocks.len() as u64)
        .then_some(blocks)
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

    pub(crate) fn get(&self, key: &[u8]) -> Option<&[u8]> {
        self.entries
            .binary_search_by(|&(at, size, _)| self.bytes[at..at + size].cmp(key))
            .ok()
            .map(|index| self.entry(index).1)
    }
}

// Used by the bounded writer to enqueue one complete block at a time.
#[derive(Default)]
pub(crate) struct BlockBuilder {
    pub(crate) first: Vec<u8>,
    pub(crate) bytes: Vec<u8>,
}

impl BlockBuilder {
    pub(crate) fn fits(&self, key: &[u8], value: &[u8]) -> bool {
        self.bytes.is_empty()
            || self.bytes.len() + ENTRY_HEADER + key.len() + value.len() + CHECKSUM <= BLOCK_BYTES
    }

    pub(crate) fn push(&mut self, key: &[u8], value: &[u8]) {
        if self.bytes.is_empty() {
            self.first.extend(key);
        }
        encode_entry(&mut self.bytes, key, Some(value));
    }

    pub(crate) fn finish(mut self, offset: u64) -> (Vec<u8>, Block) {
        append_checksum(&mut self.bytes);
        let block = Block {
            first: self.first,
            offset,
            length: self.bytes.len() as u32,
        };
        (self.bytes, block)
    }
}

impl Block {
    pub(crate) fn encode(&self, index: &mut Vec<u8>) {
        index.extend((self.first.len() as u16).to_le_bytes());
        index.extend(self.offset.to_le_bytes());
        index.extend(self.length.to_le_bytes());
        index.extend(&self.first);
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
                .filter(|&index| index < run.blocks.len() && self.bounds.contains(&index))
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
