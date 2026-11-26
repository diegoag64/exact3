// Read a settled index b-tree using SQLite's file format, then replay the
// midpoint comparisons of sqlite3BtreeIndexMoveto for a fresh cursor.
use std::cmp::Ordering;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

use super::{Key, PAGE_SIZE};

const PAGE: usize = PAGE_SIZE as usize;
pub(super) const INDEX_MAX_LOCAL: usize = ((PAGE - 12) * 64 / 255) - 23;
const INDEX_MIN_LOCAL: usize = ((PAGE - 12) * 32 / 255) - 23;

#[derive(Default)]
pub struct Search {
    pub compared: usize,
    pub spilled: usize,
    pub found: bool,
    tree: Vec<u32>,
    compared_overflow: Vec<u32>,
    found_overflow: Vec<u32>,
}

#[derive(Default)]
pub struct Attribution {
    pub tree: usize,
    pub other_cell_pages: usize,
    pub found_cell_pages: usize,
    pub other: usize,
}

impl Search {
    pub fn other_chain_pages(&self) -> usize {
        self.compared_overflow.len()
    }

    pub fn attribute(&self, reads: &[u32]) -> Attribution {
        let mut result = Attribution::default();
        for page in reads {
            if self.tree.contains(page) {
                result.tree += 1;
            } else if self.compared_overflow.contains(page) {
                result.other_cell_pages += 1;
            } else if self.found_overflow.contains(page) {
                result.found_cell_pages += 1;
            } else {
                result.other += 1;
            }
        }
        result
    }
}

pub fn read_search(path: &Path, root: u32, target: &Key) -> Search {
    let file = File::open(path).unwrap();
    let mut header = [0; 100];
    file.read_exact_at(&mut header, 0).unwrap();
    assert_eq!(&header[..16], b"SQLite format 3\0");
    assert_eq!(usize::from(be16(&header[16..])), PAGE);
    assert_eq!(header[20], 0, "fixture uses no reserved bytes");

    let mut search = Search::default();
    let mut number = root;
    loop {
        assert!(number > 1);
        search.tree.push(number);
        let mut data = [0; PAGE];
        file.read_exact_at(&mut data, page_offset(number)).unwrap();
        let pointers = match data[0] {
            0x02 => 12,
            0x0a => 8,
            tag => panic!("expected index b-tree page, found {tag:#x}"),
        };
        let interior = pointers == 12;
        let cells = usize::from(be16(&data[3..]));
        let offset = |cell: usize| usize::from(be16(&data[pointers + cell * 2..]));
        let mut low = 0_i32;
        let mut high = cells as i32 - 1;
        while low <= high {
            let mid = (low + high) / 2;
            let payload = &data[(offset(mid as usize) + if interior { 4 } else { 0 })..];
            let (length, payload_prefix) = varint(payload);
            let local = local_payload(length);
            let record = &payload[payload_prefix..payload_prefix + local];
            let (header, prefix) = varint(record);
            let (serial, _) = varint(&record[prefix..]);
            assert!(serial >= 12 && serial % 2 == 0, "index key is a BLOB");
            let key = &record[header..header + (serial - 12) / 2];
            search.compared += 1;

            let ordering = key.cmp(target);
            if local < length {
                search.spilled += 1;
                let overflow = be32(&payload[payload_prefix + local..]);
                let pages = chain(&file, overflow, (length - local).div_ceil(PAGE - 4));
                if ordering == Ordering::Equal {
                    search.found_overflow.extend(pages);
                } else {
                    search.compared_overflow.extend(pages);
                }
            }
            match ordering {
                Ordering::Less => low = mid + 1,
                Ordering::Greater => high = mid - 1,
                Ordering::Equal => {
                    // OP_SeekGE records equality, then compares it as greater
                    // to seek the lower boundary of the matching prefix.
                    search.found = true;
                    high = mid - 1;
                }
            }
        }
        if !interior {
            return search;
        }
        number = if low as usize == cells {
            be32(&data[8..])
        } else {
            be32(&data[offset(low as usize)..])
        };
    }
}

fn local_payload(length: usize) -> usize {
    if length <= INDEX_MAX_LOCAL {
        return length;
    }
    let candidate = INDEX_MIN_LOCAL + (length - INDEX_MIN_LOCAL) % (PAGE - 4);
    if candidate <= INDEX_MAX_LOCAL {
        candidate
    } else {
        INDEX_MIN_LOCAL
    }
}

fn chain(file: &File, mut page: u32, count: usize) -> Vec<u32> {
    let mut pages = Vec::with_capacity(count);
    for _ in 0..count {
        assert!(page > 1);
        pages.push(page);
        let mut next = [0; 4];
        file.read_exact_at(&mut next, page_offset(page)).unwrap();
        page = be32(&next);
    }
    assert_eq!(page, 0, "bad overflow chain length");
    pages
}

fn page_offset(page: u32) -> u64 {
    u64::from(page - 1) * PAGE_SIZE
}

fn be16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes(bytes[..2].try_into().unwrap())
}

fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().unwrap())
}

fn varint(bytes: &[u8]) -> (usize, usize) {
    let mut value = 0;
    // These fixtures have no payload lengths or field serial types > 2^56.
    for (i, &byte) in bytes.iter().take(8).enumerate() {
        value = (value << 7) | usize::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return (value, i + 1);
        }
    }
    panic!("unexpected 9-byte varint in fixture");
}
