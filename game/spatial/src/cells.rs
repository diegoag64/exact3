//! The cells that hold entries, by key: kept one after another, in the order
//! their edits leave them, and found by an open-addressed table of their keys.
//! A lookup reads one slot for each key the probe passes; nothing reads the
//! order they are kept in but a walk of every cell, whose every reader takes
//! the cells in any order.

use crate::index::Key;
use crate::members::Members;

/// The cells, and the table that finds them: each slot holds a key and its
/// cell's place, and the table is at most half full.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cells {
    slots: Vec<(Key, u32)>,
    held: Vec<(Key, Members)>,
}

/// A slot that holds no key.
const EMPTY: u32 = u32::MAX;

/// Where a key's probe starts in a table of `2^bits` slots.
fn home(key: &Key, mask: usize) -> usize {
    let [x, y, z] = key.map(|c| u64::from(c as u32));
    let h = x.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ y.wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ z.wrapping_mul(0x1656_67b1_9e37_79f9);
    (h ^ h >> 32) as usize & mask
}

impl Cells {
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// Every cell, in the order they are kept.
    pub fn iter(&self) -> std::slice::Iter<'_, (Key, Members)> {
        self.held.iter()
    }

    /// The slot that holds a key, or the empty one its probe ends at.
    fn probe(&self, key: &Key) -> (usize, bool) {
        let mask = self.slots.len() - 1;
        let mut at = home(key, mask);
        loop {
            match &self.slots[at] {
                (_, EMPTY) => return (at, false),
                (k, _) if k == key => return (at, true),
                _ => at = (at + 1) & mask,
            }
        }
    }

    /// Where a key's cell is kept.
    #[inline]
    fn place(&self, key: &Key) -> Option<usize> {
        let (at, found) = (!self.slots.is_empty()).then(|| self.probe(key))?;
        found.then(|| self.slots[at].1 as usize)
    }

    /// A key's cell.
    pub fn get(&self, key: &Key) -> Option<&Members> {
        self.place(key).map(|p| &self.held[p].1)
    }

    /// A key's cell, made empty when `make` and there is none; and whether it
    /// was made.
    pub fn get_mut(&mut self, key: Key, make: impl FnOnce() -> Members) -> (&mut Members, bool) {
        if self.slots.len() < 2 * (self.held.len() + 1) {
            self.grow();
        }
        let (at, found) = self.probe(&key);
        if !found {
            self.slots[at] = (key, self.held.len() as u32);
            self.held.push((key, make()));
        }
        (&mut self.held[self.slots[at].1 as usize].1, !found)
    }

    /// A key's cell, if there is one.
    pub fn find_mut(&mut self, key: &Key) -> Option<&mut Members> {
        self.place(key).map(|p| &mut self.held[p].1)
    }

    /// Takes a key's cell out: the last cell kept moves to its place, and each
    /// key its probe passed over moves back toward its own start.
    pub fn remove(&mut self, key: &Key) {
        let (mut gap, found) = self.probe(key);
        assert!(found, "a cell that is taken out is held");
        let place = self.slots[gap].1;
        self.held.swap_remove(place as usize);
        if let Some((moved, _)) = self.held.get(place as usize) {
            let (at, _) = self.probe(moved);
            self.slots[at].1 = place;
        }
        let mask = self.slots.len() - 1;
        let mut next = (gap + 1) & mask;
        while self.slots[next].1 != EMPTY {
            let start = home(&self.slots[next].0, mask);
            // The key at `next` may fill the gap when its start is not between
            // the gap and it, going round.
            if (next.wrapping_sub(start) & mask) >= (next.wrapping_sub(gap) & mask) {
                self.slots[gap] = self.slots[next];
                gap = next;
            }
            next = (next + 1) & mask;
        }
        self.slots[gap] = ([0; 3], EMPTY);
    }

    /// Whether the table finds each cell by its key, and holds no other key.
    pub fn found(&self) -> bool {
        let full = self.slots.iter().filter(|s| s.1 != EMPTY).count();
        let at = |(p, (k, _)): (usize, &(Key, Members))| self.place(k) == Some(p);
        full == self.held.len() && self.held.iter().enumerate().all(at)
    }

    /// Empties the slot of the first cell kept, which a seed alone does.
    pub fn forget(&mut self) {
        let (at, _) = self.probe(&self.held[0].0);
        self.slots[at].1 = EMPTY;
    }

    /// Doubles the table, and places every key again.
    fn grow(&mut self) {
        let size = (self.slots.len() * 2).max(16);
        self.slots = vec![([0; 3], EMPTY); size];
        for (place, (key, _)) in self.held.iter().enumerate() {
            let mut at = home(key, size - 1);
            while self.slots[at].1 != EMPTY {
                at = (at + 1) & (size - 1);
            }
            self.slots[at] = (*key, place as u32);
        }
    }

    /// The cells, by key, for a comparison of two indexes.
    pub fn sorted(&self) -> Vec<&(Key, Members)> {
        let mut all: Vec<_> = self.held.iter().collect();
        all.sort_unstable_by_key(|c| c.0);
        all
    }
}
