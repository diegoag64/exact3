//! The memtable of LLP 1172.026.004 §5: key and value bytes in a few large buffers,
//! and fixed-size handles to them in key order.

use crate::format::ENTRY_HEADER;
use std::collections::BTreeMap;
use std::ops::Bound;

/// A full buffer. An entry of an eighth of the next buffer or more has its own.
pub(crate) const BUFFER: usize = 256 * 1024;
const LEAF: usize = 256;
const DELETE: u32 = u32::MAX;

/// A key and the value after it in one buffer.
#[derive(Clone, Copy, Default)]
struct Handle {
    buffer: u32,
    at: u32,
    key: u16,
    value: u32,
}

#[derive(Default)]
pub(crate) struct Rows {
    pub(crate) buffers: Vec<Vec<u8>>,
    capacity: usize,
    open: usize,
    /// Leaves of `LEAF` handles, each in key order.
    handles: Vec<Handle>,
    /// Each leaf's place in `handles` and its count, in key order. No leaf is empty.
    leaves: Vec<(u32, u32)>,
    pub(crate) put_bytes: u64,
    /// The edits applied, superseded ones included, and the longest key among them.
    pub(crate) entries: u64,
    pub(crate) longest: usize,
    key_lengths: BTreeMap<u32, u64>,
    /// A seeded split that loses the last handle it moves.
    #[cfg(test)]
    pub(crate) seeded: bool,
}

pub(crate) type Edit<'a> = (&'a [u8], Option<&'a [u8]>);

/// A leaf and a place in it, or the leaf after the last and zero.
type Place = (usize, usize);

impl Rows {
    pub(crate) fn max_key(&self) -> usize {
        self.key_lengths
            .last_key_value()
            .map_or(0, |(&length, _)| length as usize)
    }

    fn key(&self, handle: Handle) -> &[u8] {
        &self.buffers[handle.buffer as usize][handle.at as usize..][..handle.key as usize]
    }

    fn edit(&self, handle: Handle) -> Edit<'_> {
        let rest = &self.buffers[handle.buffer as usize][handle.at as usize..];
        let (key, rest) = rest.split_at(handle.key as usize);
        let value = (handle.value != DELETE).then(|| &rest[..handle.value as usize]);
        (key, value)
    }

    fn leaf(&self, leaf: usize) -> &[Handle] {
        let (at, count) = self.leaves[leaf];
        &self.handles[at as usize * LEAF..][..count as usize]
    }

    /// The first place whose key is above `key`, or at it unless `after`.
    fn seek(&self, key: &[u8], after: bool) -> Place {
        let below = |handle: &Handle| {
            let found = self.key(*handle);
            found < key || (after && found == key)
        };
        let first = |&(at, _): &(u32, u32)| below(&self.handles[at as usize * LEAF]);
        let leaf = self.leaves.partition_point(first).saturating_sub(1);
        if leaf == self.leaves.len() {
            return (0, 0);
        }
        let handles = self.leaf(leaf);
        match handles.partition_point(below) {
            place if place == handles.len() => (leaf + 1, 0),
            place => (leaf, place),
        }
    }

    fn at(&self, (leaf, place): Place) -> Option<Handle> {
        (leaf < self.leaves.len()).then(|| self.leaf(leaf)[place])
    }

    /// The edit this memtable holds for `key`: a value, or `None` for a delete.
    pub(crate) fn get(&self, key: &[u8]) -> Option<Option<&[u8]>> {
        let (found, value) = self.edit(self.at(self.seek(key, false))?);
        (found == key).then_some(value)
    }

    /// The buffer whose end takes `size` more bytes without moving.
    pub(crate) fn room(&mut self, size: usize) -> usize {
        let fits = |buffer: &Vec<u8>| buffer.capacity() - buffer.len() >= size;
        if self.buffers.get(self.open).is_some_and(fits) {
            return self.open;
        }
        let full = self.capacity.clamp(4096, BUFFER);
        let own = size >= full / 8;
        let capacity = if own { size } else { full };
        self.capacity += capacity;
        self.buffers.push(Vec::with_capacity(capacity));
        let made = self.buffers.len() - 1;
        if !own {
            self.open = made;
        }
        made
    }

    /// Stores one edit. Bytes it supersedes stay until the memtable is dropped.
    pub(crate) fn apply(&mut self, key: &[u8], value: Option<&[u8]>) {
        let buffer = self.room(key.len() + value.map_or(0, <[u8]>::len));
        self.buffers[buffer].extend(key);
        self.buffers[buffer].extend(value.unwrap_or_default());
        self.link(buffer, key.len(), value.map(<[u8]>::len));
    }

    /// Orders the edit whose key and value are the last bytes of `buffer`.
    pub(crate) fn link(&mut self, buffer: usize, key: usize, value: Option<usize>) {
        let at = self.buffers[buffer].len() - key - value.unwrap_or(0);
        let handle = Handle {
            buffer: buffer as u32,
            at: at as u32,
            key: key as u16,
            value: value.map_or(DELETE, |value| value as u32),
        };
        let place = self.seek(self.key(handle), false);
        let prior = self
            .at(place)
            .filter(|&found| self.key(found) == self.key(handle));
        match prior {
            Some(_) => {
                let (at, _) = self.leaves[place.0];
                self.handles[at as usize * LEAF + place.1] = handle;
            }
            None => self.insert(place, handle),
        }
        let prior = prior.map_or(DELETE, |prior| prior.value);
        self.entries += 1;
        self.longest = self.longest.max(key);
        let charge = |value: u32| match value {
            DELETE => 0,
            value => (ENTRY_HEADER + key + value as usize) as u64,
        };
        self.put_bytes = self.put_bytes - charge(prior) + charge(handle.value);
        let length = key as u32;
        match (prior != DELETE, value.is_some()) {
            (false, true) => *self.key_lengths.entry(length).or_default() += 1,
            (true, false) => {
                let count = self.key_lengths.get_mut(&length).unwrap();
                *count -= 1;
                if *count == 0 {
                    self.key_lengths.remove(&length);
                }
            }
            _ => {}
        }
    }

    /// Puts `handle` before `place`, at the end of the leaf before where one ends there.
    fn insert(&mut self, (leaf, place): Place, handle: Handle) {
        let (mut leaf, mut place) = match leaf.checked_sub(1) {
            Some(before) if place == 0 => (before, self.leaves[before].1 as usize),
            _ => (leaf, place),
        };
        if self.leaves.is_empty() {
            self.handles.resize(LEAF, handle);
            self.leaves.push((0, 0));
        }
        let (at, count) = self.leaves[leaf];
        if count as usize == LEAF {
            // A full leaf gives its upper half to a new one, or nothing to a key after it.
            let (start, made) = (at as usize * LEAF, self.handles.len());
            let kept = if place == LEAF { LEAF } else { LEAF / 2 };
            self.handles.resize(made + LEAF, handle);
            self.handles.copy_within(start + kept..start + LEAF, made);
            self.leaves[leaf].1 = kept as u32;
            let moved = LEAF - kept;
            #[cfg(test)]
            let moved = moved - usize::from(self.seeded && moved != 0);
            let next = ((made / LEAF) as u32, moved as u32);
            self.leaves.insert(leaf + 1, next);
            if place > kept || kept == LEAF {
                (leaf, place) = (leaf + 1, place - kept);
            }
        }
        let (at, count) = self.leaves[leaf];
        let start = at as usize * LEAF;
        self.handles
            .copy_within(start + place..start + count as usize, start + place + 1);
        self.handles[start + place] = handle;
        self.leaves[leaf].1 += 1;
    }

    /// The edits between two bounds in key order, taken from either end.
    pub(crate) fn range(&self, lo: Bound<&[u8]>, hi: Bound<&[u8]>) -> Edits<'_> {
        let front = match lo {
            Bound::Included(key) => self.seek(key, false),
            Bound::Excluded(key) => self.seek(key, true),
            Bound::Unbounded => (0, 0),
        };
        let back = match hi {
            Bound::Included(key) => self.seek(key, true),
            Bound::Excluded(key) => self.seek(key, false),
            Bound::Unbounded => (self.leaves.len(), 0),
        };
        Edits {
            rows: self,
            front,
            back,
        }
    }
}

pub(crate) struct Edits<'a> {
    rows: &'a Rows,
    front: Place,
    back: Place,
}

impl<'a> Iterator for Edits<'a> {
    type Item = Edit<'a>;

    fn next(&mut self) -> Option<Edit<'a>> {
        if self.front >= self.back {
            return None;
        }
        let (leaf, place) = self.front;
        let handles = self.rows.leaf(leaf);
        self.front = match place + 1 {
            next if next == handles.len() => (leaf + 1, 0),
            next => (leaf, next),
        };
        Some(self.rows.edit(handles[place]))
    }
}

impl DoubleEndedIterator for Edits<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front >= self.back {
            return None;
        }
        self.back = match self.back {
            (leaf, 0) => (leaf - 1, self.rows.leaf(leaf - 1).len() - 1),
            (leaf, place) => (leaf, place - 1),
        };
        self.rows.at(self.back).map(|handle| self.rows.edit(handle))
    }
}
