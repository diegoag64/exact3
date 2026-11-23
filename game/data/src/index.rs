//! Small ordered collections with one non-generic index driver.

#[cfg(debug_assertions)]
use core::cell::Cell;
use core::cmp::Ordering;
const NONE: u32 = u32::MAX;

/// Reusable storage for the engine's one concrete slice-sort driver.
#[rustfmt::skip] #[derive(Clone, Default)]
pub struct SortScratch { order: Vec<u32>, destination: Vec<u32>, #[cfg(debug_assertions)] fault: SortFault }
#[rustfmt::skip] impl SortScratch {
    pub fn new() -> Self { Self::default() }
    #[doc(hidden)]
    pub fn set_fault(&mut self, fault: SortFault) {
        #[cfg(debug_assertions)] { self.fault = fault; }
        #[cfg(not(debug_assertions))] { let _ = fault; }
    }
    fn fault(&self) -> SortFault {
        #[cfg(debug_assertions)] { self.fault }
        #[cfg(not(debug_assertions))] { SortFault::None }
    }
}

/// A broken sort kept for the acceptance check to refuse.
#[doc(hidden)] #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] #[rustfmt::skip]
pub enum SortFault { #[default] None, ReverseEqual, Allocate }

/// Stably orders a slice and reuses caller-owned storage after its largest call.
#[rustfmt::skip]
pub fn shared_sort_by_with<T>(values: &mut [T], scratch: &mut SortScratch, mut compare: impl FnMut(&T, &T) -> Ordering) {
    if values.len() < 2 { return; }
    #[cfg(debug_assertions)]
    if scratch.fault() == SortFault::Allocate { let mut fresh = SortScratch::new(); return shared_sort_by_with(values, &mut fresh, compare); }
    assert!(values.len() <= u32::MAX as usize, "a shared sort holds at most u32::MAX values");
    scratch.order.clear(); scratch.order.extend(0..values.len() as u32);
    let reverse_equal = cfg!(debug_assertions) && scratch.fault() == SortFault::ReverseEqual;
    sort_indices(&mut scratch.order, &mut |a, b| compare(&values[a as usize], &values[b as usize]), reverse_equal);
    scratch.destination.clear(); scratch.destination.resize(values.len(), 0);
    for (new, old) in scratch.order.iter().copied().enumerate() { scratch.destination[old as usize] = new as u32; }
    for at in 0..values.len() { while scratch.destination[at] as usize != at { let to = scratch.destination[at] as usize; values.swap(at, to); scratch.destination.swap(at, to); } }
}

/// Stably orders a one-off slice. Repeated callers use [`shared_sort_by_with`].
#[rustfmt::skip] pub fn shared_sort_by<T>(values: &mut [T], compare: impl FnMut(&T, &T) -> Ordering) { shared_sort_by_with(values, &mut SortScratch::new(), compare); }

#[rustfmt::skip] fn sort_indices(order: &mut [u32], compare: &mut dyn FnMut(u32, u32) -> Ordering, reverse_equal: bool) { order.sort_unstable_by(|a, b| compare(*a, *b).then_with(|| if reverse_equal { b.cmp(a) } else { a.cmp(b) })); }

/// A broken index kept for the acceptance check to refuse.
#[doc(hidden)] #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] #[rustfmt::skip]
pub enum IndexFault { #[default] None, Linear, AllocatingWalk }

/// An AVL tree with at most `u32::MAX` nodes has height at most 45 (F_48 - 1 > u32::MAX).
const MAX_HEIGHT: usize = 48;

#[rustfmt::skip] #[derive(Clone, Copy)] struct Node { slot: u32, left: u32, right: u32, height: u8 }
#[rustfmt::skip] struct Index { root: u32, nodes: Vec<Node>, free: Vec<u32>, #[cfg(debug_assertions)] comparisons: Cell<u64>, #[cfg(debug_assertions)] fault: IndexFault }
#[rustfmt::skip]
impl Default for Index {
    fn default() -> Self { Self { root: NONE, nodes: Vec::new(), free: Vec::new(), #[cfg(debug_assertions)] comparisons: Cell::new(0), #[cfg(debug_assertions)] fault: IndexFault::None } }
}

#[rustfmt::skip]
impl Index {
    fn height(&self, at: u32) -> u8 { if at != NONE { self.nodes[at as usize].height } else { 0 } }
    fn fix(&mut self, at: u32) { let n = self.nodes[at as usize]; self.nodes[at as usize].height = 1 + self.height(n.left).max(self.height(n.right)); }
    fn rotate_left(&mut self, at: u32) -> u32 { let n = self.nodes[at as usize].right; self.nodes[at as usize].right = self.nodes[n as usize].left; self.nodes[n as usize].left = at; self.fix(at); self.fix(n); n }
    fn rotate_right(&mut self, at: u32) -> u32 { let n = self.nodes[at as usize].left; self.nodes[at as usize].left = self.nodes[n as usize].right; self.nodes[n as usize].right = at; self.fix(at); self.fix(n); n }
    fn balance(&mut self, at: u32) -> u32 { self.fix(at); let n = self.nodes[at as usize]; let skew = self.height(n.left) as i16 - self.height(n.right) as i16; if skew > 1 { let left = self.nodes[n.left as usize]; if self.height(left.right) > self.height(left.left) { self.nodes[at as usize].left = self.rotate_left(n.left); } self.rotate_right(at) } else if skew < -1 { let right = self.nodes[n.right as usize]; if self.height(right.left) > self.height(right.right) { self.nodes[at as usize].right = self.rotate_right(n.right); } self.rotate_left(at) } else { at } }
    fn compared(&self) { #[cfg(debug_assertions)] { self.comparisons.set(self.comparisons.get() + 1); } }
    fn compare(&self, slot: u32, cmp: &mut dyn FnMut(u32) -> Ordering) -> Ordering { self.compared(); cmp(slot) }
    fn find(&mut self, mut at: u32, cmp: &mut dyn FnMut(u32) -> Ordering) -> Option<u32> {
        while at != NONE { let n = self.nodes[at as usize]; match self.compare(n.slot, cmp) { Ordering::Less => at = n.left, Ordering::Greater => at = n.right, Ordering::Equal => return Some(n.slot) } } None
    }
    fn make(&mut self, slot: u32) -> u32 { let n = Node { slot, left: NONE, right: NONE, height: 1 }; match self.free.pop() { Some(at) => { self.nodes[at as usize] = n; at } None => { self.nodes.push(n); self.nodes.len() as u32 - 1 } } }
    fn put(&mut self, at: u32, slot: u32, cmp: &mut dyn FnMut(u32) -> Ordering) -> u32 {
        if at == NONE { return self.make(slot); } let side = self.compare(self.nodes[at as usize].slot, cmp);
        match side { Ordering::Less => self.nodes[at as usize].left = self.put(self.nodes[at as usize].left, slot, cmp), Ordering::Greater => self.nodes[at as usize].right = self.put(self.nodes[at as usize].right, slot, cmp), Ordering::Equal => unreachable!("an index inserts a missing key") } self.balance(at)
    }
    fn insert(&mut self, slot: u32, cmp: &mut dyn FnMut(u32) -> Ordering) { self.root = self.put(self.root, slot, cmp); }
    fn min(&mut self, at: u32) -> (u32, u32) {
        let left = self.nodes[at as usize].left; if left == NONE { let n = self.nodes[at as usize]; self.free.push(at); return (n.right, n.slot); }
        let (left, slot) = self.min(left); self.nodes[at as usize].left = left; (self.balance(at), slot)
    }
    fn take(&mut self, at: u32, cmp: &mut dyn FnMut(u32) -> Ordering) -> (u32, Option<u32>) {
        if at == NONE { return (NONE, None); } let side = self.compare(self.nodes[at as usize].slot, cmp);
        let (next, found) = match side { Ordering::Less => self.take(self.nodes[at as usize].left, cmp), Ordering::Greater => self.take(self.nodes[at as usize].right, cmp), Ordering::Equal => { let n = self.nodes[at as usize]; if n.left == NONE || n.right == NONE { self.free.push(at); return (if n.left == NONE { n.right } else { n.left }, Some(n.slot)); } let (right, slot) = self.min(n.right); self.nodes[at as usize].slot = slot; self.nodes[at as usize].right = right; return (self.balance(at), Some(n.slot)); } };
        match side { Ordering::Less => self.nodes[at as usize].left = next, _ => self.nodes[at as usize].right = next } (self.balance(at), found)
    }
    fn remove(&mut self, cmp: &mut dyn FnMut(u32) -> Ordering) -> Option<u32> { let (root, found) = self.take(self.root, cmp); self.root = root; found }
    fn slots(&self) -> Slots<'_> { Slots::new(self) }
    fn lower_slots(&self, mut cmp: impl FnMut(u32) -> Ordering) -> Slots<'_> { let mut out = Slots::empty(self); let mut at = self.root; while at != NONE { let n = self.nodes[at as usize]; match self.compare(n.slot, &mut cmp) { Ordering::Less | Ordering::Equal => { out.push(at); at = n.left; } Ordering::Greater => at = n.right } } out }
}

#[rustfmt::skip]
struct Slots<'a> { index: &'a Index, stack: [u32; MAX_HEIGHT], len: usize, #[cfg(debug_assertions)] heap: Option<Vec<u32>> }
#[rustfmt::skip]
impl<'a> Slots<'a> {
    fn empty(index: &'a Index) -> Self { #[cfg(debug_assertions)] let heap = (index.fault == IndexFault::AllocatingWalk).then(Vec::new); Self { index, stack: [0; MAX_HEIGHT], len: 0, #[cfg(debug_assertions)] heap } }
    fn new(index: &'a Index) -> Self { let mut out = Self::empty(index); out.left(index.root); out }
    fn push(&mut self, at: u32) { #[cfg(debug_assertions)] if let Some(heap) = &mut self.heap { heap.push(at); return; } assert!(self.len < MAX_HEIGHT, "balanced index height exceeded stack bound"); self.stack[self.len] = at; self.len += 1; }
    fn pop(&mut self) -> Option<u32> {
        #[cfg(debug_assertions)]
        if let Some(heap) = &mut self.heap { return heap.pop(); }
        if self.len == 0 { return None; }
        self.len -= 1; Some(self.stack[self.len])
    }
    fn left(&mut self, mut at: u32) { while at != NONE { self.push(at); at = self.index.nodes[at as usize].left; } }
}
#[rustfmt::skip]
impl Iterator for Slots<'_> { type Item = u32; fn next(&mut self) -> Option<u32> { let at = self.pop()?; let n = self.index.nodes[at as usize]; self.left(n.right); Some(n.slot) } }

/// An ordered map whose typed shell shares one balanced index implementation.
#[rustfmt::skip]
pub struct OrderedMap<K, V> { index: Index, values: Vec<Option<(K, V)>>, free: Vec<u32>, len: usize }
#[rustfmt::skip]
impl<K: Ord, V> Default for OrderedMap<K, V> { fn default() -> Self { Self::new() } }
#[rustfmt::skip]
impl<K: Ord, V> OrderedMap<K, V> {
    pub fn new() -> Self { Self { index: Index::default(), values: Vec::new(), free: Vec::new(), len: 0 } }
    fn slot(&mut self, key: &K) -> Option<u32> { let values = &self.values; self.index.find(self.index.root, &mut |slot| key.cmp(&values[slot as usize].as_ref().unwrap().0)) }
    pub fn get(&self, key: &K) -> Option<&V> { #[cfg(debug_assertions)] if self.index.fault == IndexFault::Linear { for (found, value) in self.values.iter().flatten() { self.index.compared(); if found == key { return Some(value); } } return None; } let mut at = self.index.root; while at != NONE { let n = self.index.nodes[at as usize]; self.index.compared(); match key.cmp(&self.values[n.slot as usize].as_ref()?.0) { Ordering::Less => at = n.left, Ordering::Greater => at = n.right, Ordering::Equal => return Some(&self.values[n.slot as usize].as_ref()?.1) } } None }
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> { let slot = self.slot(key)?; Some(&mut self.values[slot as usize].as_mut()?.1) }
    pub fn contains_key(&self, key: &K) -> bool { self.get(key).is_some() }
    pub fn insert(&mut self, key: K, value: V) -> Option<V> { if let Some(slot) = self.slot(&key) { return Some(core::mem::replace(&mut self.values[slot as usize].as_mut().unwrap().1, value)); } let slot = self.free.pop().unwrap_or(self.values.len() as u32); if slot as usize == self.values.len() { self.values.push(None); } let values = &self.values; self.index.insert(slot, &mut |other| key.cmp(&values[other as usize].as_ref().unwrap().0)); self.values[slot as usize] = Some((key, value)); self.len += 1; None }
    pub fn remove(&mut self, key: &K) -> Option<V> { let values = &self.values; let slot = self.index.remove(&mut |other| key.cmp(&values[other as usize].as_ref().unwrap().0))?; self.free.push(slot); self.len -= 1; self.values[slot as usize].take().map(|(_, value)| value) }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> { self.index.slots().map(|slot| { let (key, value) = self.values[slot as usize].as_ref().unwrap(); (key, value) }) }
    pub fn lower_bound(&self, key: &K) -> Option<(&K, &V)> { let mut at = self.index.root; let mut found = NONE; while at != NONE { let n = self.index.nodes[at as usize]; self.index.compared(); match key.cmp(&self.values[n.slot as usize].as_ref()?.0) { Ordering::Less | Ordering::Equal => { found = n.slot; at = n.left; } Ordering::Greater => at = n.right } } let (key, value) = self.values.get(found as usize)?.as_ref()?; Some((key, value)) }
    pub fn predecessor(&self, key: &K) -> Option<(&K, &V)> { let mut at = self.index.root; let mut found = NONE; while at != NONE { let n = self.index.nodes[at as usize]; self.index.compared(); match key.cmp(&self.values[n.slot as usize].as_ref()?.0) { Ordering::Less | Ordering::Equal => at = n.left, Ordering::Greater => { found = n.slot; at = n.right; } } } let (key, value) = self.values.get(found as usize)?.as_ref()?; Some((key, value)) }
    pub fn range<'a>(&'a self, range: std::ops::Range<&'a K>) -> impl Iterator<Item = (&'a K, &'a V)> + 'a { let end = range.end; self.index.lower_slots(|slot| range.start.cmp(&self.values[slot as usize].as_ref().unwrap().0)).map(|slot| { let (key, value) = self.values[slot as usize].as_ref().unwrap(); (key, value) }).take_while(move |(key, _)| *key < end) }
    pub fn range_from<'a>(&'a self, start: &K) -> impl Iterator<Item = (&'a K, &'a V)> + 'a { self.index.lower_slots(|slot| start.cmp(&self.values[slot as usize].as_ref().unwrap().0)).map(|slot| { let (key, value) = self.values[slot as usize].as_ref().unwrap(); (key, value) }) }
    pub fn keys(&self) -> impl Iterator<Item = &K> { self.iter().map(|(key, _)| key) }
    pub fn first_key_value(&self) -> Option<(&K, &V)> { let mut at = self.index.root; if at == NONE { return None; } while self.index.nodes[at as usize].left != NONE { at = self.index.nodes[at as usize].left; } let slot = self.index.nodes[at as usize].slot; let (key, value) = self.values[slot as usize].as_ref()?; Some((key, value)) }
    pub fn clear(&mut self) { *self = Self::new(); }
    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }
    pub fn comparisons(&self) -> u64 { #[cfg(debug_assertions)] { self.index.comparisons.get() } #[cfg(not(debug_assertions))] { 0 } }
    #[doc(hidden)] pub fn reset_comparisons(&self) { #[cfg(debug_assertions)] { self.index.comparisons.set(0); } }
    #[doc(hidden)] pub fn set_fault(&mut self, fault: IndexFault) { #[cfg(debug_assertions)] { self.index.fault = fault; } #[cfg(not(debug_assertions))] { let _ = fault; } }
    pub fn drain(&mut self) -> std::vec::IntoIter<(K, V)> where K: Clone { let mut out = Vec::with_capacity(self.len); loop { let key = { self.keys().next().cloned() }; let Some(key) = key else { break }; let value = self.remove(&key).expect("a key from the map is present"); out.push((key, value)); } out.into_iter() }
}

/// A vector map for a bounded handful of entries, kept in ascending key order.
pub struct SortedMap<K, V>(Vec<(K, V)>);
#[rustfmt::skip]
impl<K: Ord, V> Default for SortedMap<K, V> { fn default() -> Self { Self::new() } }
#[rustfmt::skip]
impl<K: Ord, V> SortedMap<K, V> {
    pub fn new() -> Self { Self(Vec::new()) }
    fn at(&self, key: &K) -> Result<usize, usize> { self.0.binary_search_by(|(found, _)| found.cmp(key)) }
    pub fn get(&self, key: &K) -> Option<&V> { self.at(key).ok().map(|at| &self.0[at].1) }
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> { self.at(key).ok().map(|at| &mut self.0[at].1) }
    pub fn contains_key(&self, key: &K) -> bool { self.get(key).is_some() }
    pub fn insert(&mut self, key: K, value: V) -> Option<V> { match self.at(&key) { Ok(at) => Some(core::mem::replace(&mut self.0[at].1, value)), Err(at) => { self.0.insert(at, (key, value)); None } } }
    pub fn remove(&mut self, key: &K) -> Option<V> { self.at(key).ok().map(|at| self.0.remove(at).1) }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> { self.0.iter().map(|(key, value)| (key, value)) }
    pub fn keys(&self) -> impl Iterator<Item = &K> { self.0.iter().map(|(key, _)| key) }
    pub fn values(&self) -> impl Iterator<Item = &V> { self.0.iter().map(|(_, value)| value) }
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> { self.0.iter_mut().map(|(_, value)| value) }
    pub fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) { self.0.retain_mut(|(key, value)| keep(key, value)); }
    pub fn len(&self) -> usize { self.0.len() }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
}

/// An ordered set over the shared balanced index.
pub struct OrderedSet<K>(OrderedMap<K, ()>);
#[rustfmt::skip]
impl<K: Ord> Default for OrderedSet<K> { fn default() -> Self { Self::new() } }
#[rustfmt::skip]
impl<K: Ord> OrderedSet<K> {
    pub fn new() -> Self { Self(OrderedMap::new()) }
    pub fn insert(&mut self, key: K) -> bool { self.0.insert(key, ()).is_none() }
    pub fn remove(&mut self, key: &K) -> bool { self.0.remove(key).is_some() }
    pub fn contains(&self, key: &K) -> bool { self.0.contains_key(key) }
    pub fn iter(&self) -> impl Iterator<Item = &K> { self.0.keys() }
    pub fn range<'a>(&'a self, range: std::ops::Range<&'a K>) -> impl Iterator<Item = &'a K> + 'a { self.0.range(range).map(|(key, _)| key) }
    pub fn range_from<'a>(&'a self, start: &K) -> impl Iterator<Item = &'a K> + 'a { self.0.range_from(start).map(|(key, _)| key) }
    pub fn predecessor(&self, key: &K) -> Option<&K> { self.0.predecessor(key).map(|(key, _)| key) }
    pub fn pop_first(&mut self) -> Option<K> where K: Clone { let key = self.0.first_key_value()?.0.clone(); self.remove(&key); Some(key) }
    pub fn drain(&mut self) -> impl Iterator<Item = K> where K: Clone { self.0.drain().map(|(key, ())| key) }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
    pub fn comparisons(&self) -> u64 { self.0.comparisons() }
    #[doc(hidden)] pub fn reset_comparisons(&self) { self.0.reset_comparisons(); }
    #[doc(hidden)] pub fn set_fault(&mut self, fault: IndexFault) { self.0.set_fault(fault); }
    pub fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) where K: Clone { let remove = self.iter().filter(|key| !keep(key)).cloned().collect::<Vec<_>>(); for key in remove { self.remove(&key); } }
}

/// A sorted vector set for a bounded handful of entries.
pub struct SortedSet<K>(SortedMap<K, ()>);
#[rustfmt::skip]
impl<K: Ord> Default for SortedSet<K> { fn default() -> Self { Self::new() } }
#[rustfmt::skip]
impl<K: Ord> SortedSet<K> {
    pub fn new() -> Self { Self(SortedMap::new()) }
    pub fn insert(&mut self, key: K) -> bool { self.0.insert(key, ()).is_none() }
    pub fn remove(&mut self, key: &K) -> bool { self.0.remove(key).is_some() }
    pub fn contains(&self, key: &K) -> bool { self.0.get(key).is_some() }
    pub fn iter(&self) -> impl Iterator<Item = &K> { self.0.iter().map(|(key, _)| key) }
    pub fn extend(&mut self, keys: impl IntoIterator<Item = K>) { for key in keys { self.insert(key); } }
    pub fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) { self.0.retain(|key, _| keep(key)); }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
}
