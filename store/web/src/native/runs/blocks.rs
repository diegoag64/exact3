//! The store's cache of part blocks (LLP 1172.026.004.002.004 §6): the row blocks and index
//! pages a get, a gather or a range reads through an open part's window, by run file and
//! offset, within a bound in bytes, the least recently used leaving first. The part's reader
//! checks a block each time it is used, as it checks one read from the file, so the cache
//! saves positioned reads and nothing else. It holds no value (LLP 1172.026.004.002.002
//! §2.5) and nothing a job reads. The publication that retires a file drops its blocks, and
//! nothing is allocated until a read fills an entry.
use exact_store_files::Refusal;
use std::collections::BTreeMap;

/// The most bytes the cache holds, each entry charged its bytes and `ENTRY`.
pub(crate) const BLOCK_CACHE: usize = 4 << 20;
/// The longest read the cache holds: format 1's block, and an index page.
const LONGEST: usize = crate::run::BLOCK_BYTES;
type Place = (u32, u64);
type Held = (u64, Box<[u8]>);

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
        let Some((tick, bytes)) = self.held.get_mut(&place) else {
            return Ok(false);
        };
        if bytes.len() != out.len() {
            return Ok(false);
        }
        check()?;
        out.copy_from_slice(bytes);
        self.used.remove(tick);
        self.tick += 1;
        *tick = self.tick;
        self.used.insert(self.tick, place);
        Ok(true)
    }

    /// Holds `bytes`, read at `place`, leaving the least recently used blocks for room.
    pub(crate) fn insert(&mut self, place: Place, bytes: &[u8]) {
        let charge = allocated(bytes.len()) + ENTRY;
        if bytes.len() > LONGEST || charge + ROOTS > self.limit() {
            return;
        }
        self.remove(place);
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
        self.held.insert(place, (self.tick, bytes.into()));
        self.used.insert(self.tick, place);
        self.charged += charge;
        #[cfg(any(test, feature = "observe"))]
        {
            self.peak = self.peak.max(self.charged + ROOTS);
            self.changes[0] += 1;
        }
    }

    fn remove(&mut self, place: Place) {
        if let Some((tick, bytes)) = self.held.remove(&place) {
            self.used.remove(&tick);
            self.charged -= allocated(bytes.len()) + ENTRY;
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
