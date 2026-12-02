//! The store's cache of part blocks (LLP 1172.026.004.002.004 §6): the row blocks and index
//! pages a get, a gather or a range reads through an open part's window, by run file and
//! offset, within a bound in bytes, the least recently used leaving first. The part's reader
//! validates a block before using its rows. A checked copy of fixed-width pointer rows
//! serves point lookups and range cursors by position. The cache holds no value kept apart (LLP 1172.026.004.002.002
//! §2.5) and nothing a job reads. The publication that retires a file drops its blocks, and
//! nothing is allocated until a read fills an entry.
use exact_store_files::Refusal;
use std::collections::BTreeMap;

/// The most bytes the cache holds, each entry charged its bytes and `ENTRY`.
pub(crate) const BLOCK_CACHE: usize = 4 << 20;
/// The longest read the cache holds: format 1's block, and an index page.
const LONGEST: usize = crate::run::BLOCK_BYTES;
type Place = (u32, u64);
struct Held {
    tick: u64,
    data: Data,
}

enum Data {
    Raw(Box<[u8]>),
    Pointers(Box<Checked>),
}

struct Checked {
    bytes: Box<[u8]>,
    rows: crate::run::PointerRows,
}

impl Data {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Raw(bytes) => bytes,
            Self::Pointers(checked) => &checked.bytes,
        }
    }

    fn charge(&self) -> usize {
        allocated(self.bytes().len())
            + ENTRY
            + usize::from(matches!(self, Self::Pointers(_))) * CHECKED
    }
}

// The checked layout is charged only to blocks that use it.
const CHECKED: usize = allocated(size_of::<Checked>());

/// A B-tree node has eleven slots, twelve links and a header. Outside the root
/// at least five slots are occupied. Charge the two roots separately.
const ROOTS: usize = node_bytes::<(Place, Held)>() + node_bytes::<(u64, Place)>();
const ENTRY: usize = ROOTS.div_ceil(5);

const fn node_bytes<Entry>() -> usize {
    allocated(11 * size_of::<Entry>() + 14 * size_of::<usize>())
}

/// Round past the allocator header and minimum chunk. Larger Apple allocations
/// use the small allocator's 512-byte quantum.
const fn allocated(bytes: usize) -> usize {
    let unit = if cfg!(target_vendor = "apple") && bytes > 1_008 {
        512
    } else {
        16
    };
    let rounded = (bytes + 16).next_multiple_of(unit);
    if rounded < 32 {
        32
    } else {
        rounded
    }
}

#[derive(Default)]
pub(crate) struct Blocks {
    /// Each block by its file and offset, with the tick of its last use.
    held: BTreeMap<Place, Held>,
    /// The blocks by last use, least recent first.
    used: BTreeMap<u64, Place>,
    tick: u64,
    charged: usize,
    layouts: usize,
    /// A check's bound in place of `BLOCK_CACHE`, where it is not zero.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) limit: usize,
    #[cfg(any(test, feature = "observe"))]
    pub(crate) peak: usize,
    #[cfg(any(test, feature = "observe"))]
    pub(crate) changes: [u64; 2],
    /// Seeded: a retired file's blocks stay.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) keep_retired: bool,
}

impl Blocks {
    fn limit(&self) -> usize {
        #[cfg(any(test, feature = "observe"))]
        if self.limit != 0 {
            return self.limit;
        }
        BLOCK_CACHE
    }

    /// Copies the block read at `place` into `out`, where one of that length is held.
    pub(crate) fn get(
        &mut self,
        place: Place,
        out: &mut [u8],
        check: impl FnOnce() -> Result<(), Refusal>,
    ) -> Result<bool, Refusal> {
        let Some(held) = self.hit(place, out.len(), check)? else {
            return Ok(false);
        };
        out.copy_from_slice(held.data.bytes());
        Ok(true)
    }

    fn hit(
        &mut self,
        place: Place,
        length: usize,
        check: impl FnOnce() -> Result<(), Refusal>,
    ) -> Result<Option<&Held>, Refusal> {
        let Some(held) = self.held.get_mut(&place) else {
            return Ok(None);
        };
        if held.data.bytes().len() != length {
            return Ok(None);
        }
        check()?;
        self.used.remove(&held.tick);
        self.tick += 1;
        held.tick = self.tick;
        self.used.insert(self.tick, place);
        Ok(Some(held))
    }

    pub(super) fn with_pointers(
        &mut self,
        (file, offset, length): (u32, u64, u64),
        run: &crate::run::Run,
        block: &crate::run::Entry<'_>,
        next: Option<&[u8]>,
        check: impl FnOnce() -> Result<(), Refusal>,
        answer: impl FnOnce(&crate::run::PointerRows, &[u8]),
    ) -> Result<bool, Refusal> {
        if block.offset.saturating_add(u64::from(block.length)) > length {
            return Err(Refusal::ShortRead);
        }
        let place = (file, offset + block.offset);
        if !self
            .held
            .get(&place)
            .is_some_and(|entry| matches!(entry.data, Data::Pointers(_)))
        {
            return Ok(false);
        }
        let Some(held) = self.hit(place, block.length as usize, check)? else {
            return Ok(false);
        };
        match &held.data {
            Data::Pointers(checked) if checked.rows.matches(&checked.bytes, run, block, next) => {
                answer(&checked.rows, &checked.bytes);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub(super) fn checked(&mut self, place: Place, block: &crate::run::Entry<'_>) {
        // Leave room for one more full block so a full cache stays in raw form.
        if self.charged + ROOTS + CHECKED + allocated(LONGEST) + ENTRY > self.limit() {
            return;
        }
        let Some(Held { data, .. }) = self.held.get_mut(&place) else {
            return;
        };
        let Data::Raw(bytes) = data else { return };
        if bytes.len() == block.length as usize {
            if let Some(rows) = crate::run::PointerRows::checked(block, bytes) {
                *data = Data::Pointers(Box::new(Checked {
                    bytes: std::mem::take(bytes),
                    rows,
                }));
                self.charged += CHECKED;
                self.layouts += 1;
                #[cfg(any(test, feature = "observe"))]
                {
                    self.peak = self.peak.max(self.charged + ROOTS);
                }
            }
        }
    }

    /// Holds `bytes`, read at `place`, leaving the least recently used blocks for room.
    pub(crate) fn insert(&mut self, place: Place, bytes: &[u8]) {
        let charge = allocated(bytes.len()) + ENTRY;
        if bytes.len() > LONGEST || charge + ROOTS > self.limit() {
            return;
        }
        self.remove(place);
        if self.layouts > 0 && self.charged + charge + ROOTS > self.limit() {
            // The raw cache can retain every byte up to its bound. Give up optional
            // positions before deciding whether another block has to leave.
            for held in self.held.values_mut() {
                if let Data::Pointers(record) = &mut held.data {
                    held.data = Data::Raw(std::mem::take(&mut record.bytes));
                }
            }
            self.charged -= self.layouts * CHECKED;
            self.layouts = 0;
        }
        while self.charged + charge + ROOTS > self.limit() {
            let Some((_, oldest)) = self.used.first_key_value() else {
                break;
            };
            self.remove(*oldest);
            #[cfg(any(test, feature = "observe"))]
            {
                self.changes[1] += 1;
            }
        }
        self.tick += 1;
        self.held.insert(
            place,
            Held {
                tick: self.tick,
                data: Data::Raw(bytes.into()),
            },
        );
        self.used.insert(self.tick, place);
        self.charged += charge;
        #[cfg(any(test, feature = "observe"))]
        {
            self.peak = self.peak.max(self.charged + ROOTS);
            self.changes[0] += 1;
        }
    }

    fn remove(&mut self, place: Place) {
        if let Some(held) = self.held.remove(&place) {
            self.used.remove(&held.tick);
            self.charged -= held.data.charge();
            self.layouts -= usize::from(matches!(held.data, Data::Pointers(_)));
        }
    }

    /// Drops the blocks of a retired file.
    pub(crate) fn retire(&mut self, file: u32) {
        #[cfg(any(test, feature = "observe"))]
        if self.keep_retired {
            return;
        }
        self.forget(file, 0..u64::MAX);
    }

    /// Drops the blocks of `file` that begin within `within`: a part's, when a read of it
    /// is refused, so nothing a refused read put here outlives it.
    pub(crate) fn forget(&mut self, file: u32, within: std::ops::Range<u64>) {
        let places = self.held.range((file, within.start)..(file, within.end));
        let places: Vec<Place> = places.map(|(place, _)| *place).collect();
        for place in places {
            self.remove(place);
        }
    }

    /// The blocks held of files `listed` does not name.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn retired(&self, listed: impl Fn(u32) -> bool) -> usize {
        self.held.keys().filter(|(file, _)| !listed(*file)).count()
    }
}

#[cfg(test)]
#[path = "../../../tests/native_parts/blocks.rs"]
mod allocation_tests;
