//! What a pass has bound at each slot. Frames use the first few slots, which are an array; a
//! device's limit may admit any slot, so the others are in a map.
use std::collections::BTreeMap;

const FIXED: usize = 8;

pub(super) struct Slots<T> {
    fixed: [Option<T>; FIXED],
    rest: BTreeMap<u32, T>,
}

impl<T: Copy> Default for Slots<T> {
    fn default() -> Self {
        Self {
            fixed: [None; FIXED],
            rest: BTreeMap::new(),
        }
    }
}

impl<T: Copy + PartialEq> Slots<T> {
    pub fn get(&self, slot: u32) -> Option<T> {
        match self.fixed.get(slot as usize) {
            Some(value) => *value,
            None => self.rest.get(&slot).copied(),
        }
    }

    /// Binds the value, and says whether the slot held another or none.
    pub fn set(&mut self, slot: u32, value: T) -> bool {
        let old = match self.fixed.get_mut(slot as usize) {
            Some(held) => held.replace(value),
            None => self.rest.insert(slot, value),
        };
        old != Some(value)
    }
}
