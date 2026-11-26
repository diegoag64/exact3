//! The memtable of LLP 1172.026.004 §5: key and value bytes in a few large buffers,
//! and fixed-size handles to them in key order.

use crate::format::ENTRY_HEADER;
use std::cmp::Ordering;
use std::ops::Bound;

/// A full buffer. An entry of an eighth of the next buffer or more has its own.
pub(crate) const BUFFER: usize = 256 * 1024;
const LEAF: usize = 256;
const DELETE: u32 = u32::MAX;

/// A key and the value after it in one buffer.
#[derive(Clone, Copy, Default)]
pub(crate) struct Handle {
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
    /// A replay's edits in the log's order, each beside the first eight bytes of its key,
    /// until `order` places them.
    gathered: Vec<(u64, Handle)>,
    pub(crate) put_bytes: u64,
    /// The edits applied, superseded ones included, and the longest key among them.
    pub(crate) entries: u64,
    pub(crate) longest: usize,
    /// The puts held at each key length. The last count is not zero.
    key_lengths: Vec<u32>,
    /// What a development build counts of its work: bytes a replay checksummed and
    /// copied, key compares, handle moves, and bytes a replay carried in its window.
    #[cfg(test)]
    pub(crate) work: [std::cell::Cell<u64>; 5],
    /// A seed: 1, a split that loses the last handle it moves; 2, a merge that keeps the
    /// older handle of a key beside the later; 3, a replay that orders each as it comes;
    /// 4, one that copies its handles before it merges; 5, one that allocates for each
    /// length a key may have up to its longest.
    #[cfg(test)]
    pub(crate) seeded: u8,
}

pub(crate) type Edit<'a> = (&'a [u8], Option<&'a [u8]>);

/// A leaf and a place in it, or the leaf after the last and zero.
type Place = (usize, usize);

pub(crate) const CHECKSUMMED: usize = 0;
pub(crate) const COPIED: usize = 1;
const COMPARES: usize = 2;
const MOVES: usize = 3;
pub(crate) const CARRIED: usize = 4;

impl Rows {
    #[inline(always)]
    pub(crate) fn count(&self, _kind: usize, _amount: usize) {
        #[cfg(test)]
        self.work[_kind].set(self.work[_kind].get() + _amount as u64);
    }

    pub(crate) fn max_key(&self) -> usize {
        self.key_lengths.len().saturating_sub(1)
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
            self.count(COMPARES, 1);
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
        let handle = self.handle(buffer, key.len(), value.map(<[u8]>::len));
        self.link(handle);
    }

    /// The handle of the edit whose key and value are the last bytes of `buffer`.
    fn handle(&mut self, buffer: usize, key: usize, value: Option<usize>) -> Handle {
        self.entries += 1;
        self.longest = self.longest.max(key);
        Handle {
            buffer: buffer as u32,
            at: (self.buffers[buffer].len() - key - value.unwrap_or(0)) as u32,
            key: key as u16,
            value: value.map_or(DELETE, |value| value as u32),
        }
    }

    /// Notes an edit of a replay, in the log's order. `order` places them all at once.
    pub(crate) fn gather(&mut self, buffer: usize, key: usize, value: Option<usize>) {
        let handle = self.handle(buffer, key, value);
        #[cfg(test)]
        if self.seeded == 3 {
            return self.link(handle);
        }
        let mut first = [0; 8];
        let count = key.min(8);
        first[..count].copy_from_slice(&self.key(handle)[..count]);
        self.count(MOVES, 1);
        self.gathered.push((u64::from_be_bytes(first), handle));
    }

    /// The gathered handles in key order: their runs of rising keys are merged pairwise
    /// and the later handle of a key kept. For n handles in r runs, at most
    /// n (ceil(log2 r) + 1) key compares and n ceil(log2 r) handle moves. One run is
    /// returned as it was gathered, and nothing is allocated for it.
    pub(crate) fn merged(&mut self) -> Vec<(u64, Handle)> {
        let mut from = std::mem::take(&mut self.gathered);
        #[cfg(test)]
        let _copy = (self.seeded == 4).then(|| (self.count(MOVES, from.len()), from.clone()));
        let compare = |older: &(u64, Handle), newer: &(u64, Handle)| {
            self.count(COMPARES, 1);
            if older.0 != newer.0 {
                return older.0.cmp(&newer.0);
            }
            self.key(older.1).cmp(self.key(newer.1))
        };
        // Where each run after the first begins, then the first's start and the last's end.
        let mut runs: Vec<u32> = Vec::new();
        for at in 1..from.len() {
            if compare(&from[at - 1], &from[at]) != Ordering::Less {
                runs.push(at as u32);
            }
        }
        if runs.is_empty() {
            return from;
        }
        runs.insert(0, 0);
        runs.push(from.len() as u32);
        let mut to = Vec::with_capacity(from.len());
        while runs.len() > 2 {
            let mut pair = 0;
            while pair + 1 < runs.len() {
                let (mut older, middle) = (runs[pair] as usize, runs[pair + 1] as usize);
                let (mut newer, end) = (middle, runs[(pair + 2).min(runs.len() - 1)] as usize);
                while older < middle && newer < end {
                    let order = compare(&from[older], &from[newer]);
                    #[cfg(test)]
                    let order = order.then([order, Ordering::Less][usize::from(self.seeded == 2)]);
                    if order == Ordering::Greater {
                        to.push(from[newer]);
                        newer += 1;
                    } else {
                        to.push(from[older]);
                        to.truncate(to.len() - usize::from(order == Ordering::Equal));
                        older += 1;
                    }
                }
                to.extend_from_slice(&from[older..middle]);
                to.extend_from_slice(&from[newer..end]);
                pair += 2;
                runs[pair / 2] = to.len() as u32;
            }
            runs.truncate(runs.len() / 2 + 1);
            self.count(MOVES, from.len());
            std::mem::swap(&mut from, &mut to);
            to.clear();
        }
        from
    }

    /// Orders the gathered handles and cuts them into full leaves, n more handle moves.
    pub(crate) fn order(&mut self) {
        #[cfg(test)]
        if self.seeded == 3 {
            return;
        }
        let from = self.merged();
        self.count(MOVES, from.len());
        let leaves = from.len().div_ceil(LEAF);
        self.handles.reserve_exact(leaves * LEAF);
        self.leaves.reserve_exact(leaves);
        for &(_, handle) in &from {
            if self.handles.len().is_multiple_of(LEAF) {
                self.leaves.push(((self.handles.len() / LEAF) as u32, 0));
            }
            self.handles.push(handle);
            self.leaves.last_mut().unwrap().1 += 1;
            if handle.value != DELETE {
                self.put_bytes +=
                    (ENTRY_HEADER + handle.key as usize + handle.value as usize) as u64;
                self.puts(handle.key as usize, true);
            }
        }
        self.handles
            .resize(self.leaves.len() * LEAF, Handle::default());
        #[cfg(test)]
        if self.seeded == 5 {
            (0..self.longest).for_each(|_| drop(std::hint::black_box(vec![0u8; 8])));
        }
    }

    /// Counts one put more or one fewer under a key of `key` bytes, which a put may
    /// have, and keeps no count above the longest put held: at most `key` steps.
    fn puts(&mut self, key: usize, more: bool) {
        let lengths = self.key_lengths.len().max(key + 1);
        self.key_lengths.resize(lengths, 0);
        self.key_lengths[key] =
            self.key_lengths[key].wrapping_add_signed(if more { 1 } else { -1 });
        while self.key_lengths.last() == Some(&0) {
            self.key_lengths.pop();
        }
    }

    /// Orders one handle among those in place.
    fn link(&mut self, handle: Handle) {
        let key = handle.key as usize;
        let place = self.seek(self.key(handle), false);
        let prior = self
            .at(place)
            .filter(|&found| self.key(found) == self.key(handle));
        self.count(COMPARES, usize::from(self.at(place).is_some()));
        match prior {
            Some(_) => {
                self.count(MOVES, 1);
                let (at, _) = self.leaves[place.0];
                self.handles[at as usize * LEAF + place.1] = handle;
            }
            None => self.insert(place, handle),
        }
        let prior = prior.map_or(DELETE, |prior| prior.value);
        let charge = |value: u32| match value {
            DELETE => 0,
            value => (ENTRY_HEADER + key + value as usize) as u64,
        };
        self.put_bytes = self.put_bytes - charge(prior) + charge(handle.value);
        if (prior == DELETE) != (handle.value == DELETE) {
            self.puts(key, prior == DELETE);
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
            self.count(MOVES, moved);
            #[cfg(test)]
            let moved = moved - usize::from(self.seeded == 1 && moved != 0);
            let next = ((made / LEAF) as u32, moved as u32);
            self.leaves.insert(leaf + 1, next);
            if place > kept || kept == LEAF {
                (leaf, place) = (leaf + 1, place - kept);
            }
        }
        let (at, count) = self.leaves[leaf];
        let start = at as usize * LEAF;
        self.count(MOVES, count as usize - place + 1);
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
