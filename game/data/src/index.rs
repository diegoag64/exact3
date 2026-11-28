//! Small ordered collections over one safe integer-keyed index and one `(u64, u32)` sort driver.

#[cfg(debug_assertions)]
use core::cell::Cell;
use core::cmp::Ordering;
use core::marker::PhantomData;
const NONE: u32 = u32::MAX;
/// The most nodes, and so slots, an index holds: every index is below it, so `NONE` is never one.
const LIMIT: u32 = NONE;
const MAX_HEIGHT: usize = 48; // An AVL tree with <= u32::MAX nodes has height <= 45 (F_48 - 1 > u32::MAX).

/// A key whose ascending order is preserved by an unsigned 64-bit integer.
pub trait PackKey: Copy + Ord {
    fn pack(self) -> u64;
    fn unpack(raw: u64) -> Self;
}
#[rustfmt::skip] macro_rules! pack_key {
    ($($t:ty => |$s:ident| $p:expr, |$r:ident| $u:expr;)*) => {
        $(impl PackKey for $t { #[inline(always)] fn pack(self) -> u64 { let $s = self; $p } #[inline(always)] fn unpack($r: u64) -> Self { $u } })*
    };
}
#[rustfmt::skip] pack_key! {
    u32 => |v| v as u64, |r| r as u32;
    i32 => |v| (v as u32 ^ 0x8000_0000) as u64, |r| (r as u32 ^ 0x8000_0000) as i32;
    u64 => |v| v, |r| r;
    i64 => |v| v as u64 ^ (1 << 63), |r| (r ^ (1 << 63)) as i64;
    [u8; 4] => |v| u32::from_be_bytes(v) as u64, |r| (r as u32).to_be_bytes();
    (u32, u32) => |v| ((v.0 as u64) << 32) | v.1 as u64, |r| ((r >> 32) as u32, r as u32);
    [u32; 2] => |v| ((v[0] as u64) << 32) | v[1] as u64, |r| [(r >> 32) as u32, r as u32];
    Option<u32> => |v| v.map_or(0, |x| x as u64 + 1), |r| (r != 0).then(|| (r - 1) as u32);
}

/// Reusable storage for the engine's one concrete `(u64, u32)` slice-sort driver.
#[rustfmt::skip] #[derive(Clone, Default)]
pub struct SortScratch { pairs: Vec<(u64, u32)>, destination: Vec<u32>, #[cfg(debug_assertions)] fault: SortFault }
#[rustfmt::skip] impl SortScratch {
    pub fn new() -> Self { Self::default() }
    #[doc(hidden)] pub fn set_fault(&mut self, fault: SortFault) { #[cfg(debug_assertions)] { self.fault = fault; } #[cfg(not(debug_assertions))] { let _ = fault; } }
    fn fault(&self) -> SortFault { #[cfg(debug_assertions)] { self.fault } #[cfg(not(debug_assertions))] { SortFault::None } }
}
/// A broken sort kept for the acceptance check to refuse.
#[doc(hidden)] #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] #[rustfmt::skip]
pub enum SortFault { #[default] None, ReverseEqual, Allocate }

#[rustfmt::skip] #[inline(never)]
fn finish_sort(len: usize, scratch: &mut SortScratch, mut cmp: Option<&mut dyn FnMut(u32, u32) -> Ordering>) {
    let rev = cfg!(debug_assertions) && scratch.fault() == SortFault::ReverseEqual;
    scratch.pairs.sort_unstable_by(|a, b| match &mut cmp { Some(f) => f(a.1, b.1), None => a.0.cmp(&b.0) }.then_with(|| if rev { b.1.cmp(&a.1) } else { a.1.cmp(&b.1) }));
    scratch.destination.clear(); scratch.destination.resize(len, 0);
    for (new, &(_, old)) in scratch.pairs.iter().enumerate() { scratch.destination[old as usize] = new as u32; }
}
#[rustfmt::skip] #[inline(never)]
fn prepare_sort(len: usize, scratch: &mut SortScratch) -> bool {
    if len < 2 { return false; }
    #[cfg(debug_assertions)] if scratch.fault() == SortFault::Allocate { *scratch = SortScratch::new(); scratch.set_fault(SortFault::Allocate); }
    assert!(len <= u32::MAX as usize, "a shared sort holds at most u32::MAX values");
    scratch.pairs.clear(); true
}
#[rustfmt::skip] #[inline(never)]
fn sort_keyed(len: usize, scratch: &mut SortScratch, key_of: &mut dyn FnMut(usize) -> u64) -> bool {
    if !prepare_sort(len, scratch) { return false; }
    for i in 0..len { scratch.pairs.push((key_of(i), i as u32)); }
    finish_sort(len, scratch, None); true
}
#[rustfmt::skip] #[inline(never)]
fn sort_cmp(len: usize, scratch: &mut SortScratch, cmp: &mut dyn FnMut(u32, u32) -> Ordering) -> bool {
    if !prepare_sort(len, scratch) { return false; }
    for i in 0..len as u32 { scratch.pairs.push((0, i)); }
    finish_sort(len, scratch, Some(cmp)); true
}
#[rustfmt::skip] #[inline(never)]
fn apply_permutation(dest: &mut [u32], swap: &mut dyn FnMut(usize, usize)) {
    for at in 0..dest.len() { while dest[at] as usize != at { let to = dest[at] as usize; swap(at, to); dest.swap(at, to); } }
}
#[rustfmt::skip] #[inline(never)]
fn permute<T>(values: &mut [T], dest: &mut [u32]) { apply_permutation(dest, &mut |a, b| values.swap(a, b)); }

/// Stably orders a slice by a packed `u64` key, reusing caller-owned storage.
#[rustfmt::skip] pub fn shared_sort_by_key_with<T>(values: &mut [T], scratch: &mut SortScratch, mut key: impl FnMut(&T) -> u64) {
    if sort_keyed(values.len(), scratch, &mut |i| key(&values[i])) { permute(values, &mut scratch.destination); }
}
/// Stably orders a one-off slice by a packed `u64` key. Repeated callers use [`shared_sort_by_key_with`].
#[rustfmt::skip] pub fn shared_sort_by_key<T>(values: &mut [T], key: impl FnMut(&T) -> u64) { shared_sort_by_key_with(values, &mut SortScratch::new(), key); }
/// Stably orders a slice and reuses caller-owned storage after its largest call.
#[rustfmt::skip] pub fn shared_sort_by_with<T>(values: &mut [T], scratch: &mut SortScratch, mut compare: impl FnMut(&T, &T) -> Ordering) {
    if sort_cmp(values.len(), scratch, &mut |a, b| compare(&values[a as usize], &values[b as usize])) { permute(values, &mut scratch.destination); }
}
/// Stably orders a one-off slice. Repeated callers use [`shared_sort_by_with`].
#[rustfmt::skip] pub fn shared_sort_by<T>(values: &mut [T], compare: impl FnMut(&T, &T) -> Ordering) { shared_sort_by_with(values, &mut SortScratch::new(), compare); }

/// A broken index kept for the acceptance check to refuse.
#[doc(hidden)] #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] #[rustfmt::skip]
pub enum IndexFault { #[default] None, Linear, AllocatingWalk, SortedVec, CastAfterPush }

#[rustfmt::skip] trait KeyCmp { fn cmp_slot(&self, slot: u32) -> Ordering; }
#[rustfmt::skip] struct Probe<'a, K, V>(&'a K, &'a [(K, V)]);
#[rustfmt::skip] impl<K: Ord, V> KeyCmp for Probe<'_, K, V> { fn cmp_slot(&self, slot: u32) -> Ordering { self.0.cmp(&self.1[slot as usize].0) } }

#[rustfmt::skip] #[derive(Clone, Copy)] struct Node { key: u64, slot: u32, left: u32, right: u32, height: u8 }
struct Slots<'a> {
    nodes: &'a [Node],
    stack: [u32; MAX_HEIGHT],
    len: usize,
    #[cfg(debug_assertions)]
    visited: &'a Cell<u64>,
    #[cfg(debug_assertions)]
    heap: Option<Vec<u32>>,
    #[cfg(debug_assertions)]
    sorted: Option<&'a [(u64, u32)]>,
}
impl<'a> Slots<'a> {
    fn empty(t: &'a Tree) -> Self {
        Self {
            nodes: &t.nodes,
            stack: [0; MAX_HEIGHT],
            len: 0,
            #[cfg(debug_assertions)]
            visited: &t.visited,
            #[cfg(debug_assertions)]
            heap: (t.fault == IndexFault::AllocatingWalk).then(Vec::new),
            #[cfg(debug_assertions)]
            sorted: (t.fault == IndexFault::SortedVec).then_some(t.sorted.as_slice()),
        }
    }
    fn push(&mut self, at: u32) {
        #[cfg(debug_assertions)]
        if let Some(h) = &mut self.heap {
            h.push(at);
            return;
        }
        assert!(
            self.len < MAX_HEIGHT,
            "balanced index height exceeded stack bound"
        );
        self.stack[self.len] = at;
        self.len += 1;
    }
    fn pop(&mut self) -> Option<u32> {
        #[cfg(debug_assertions)]
        if let Some(h) = &mut self.heap {
            return h.pop();
        }
        (self.len > 0).then(|| {
            self.len -= 1;
            self.stack[self.len]
        })
    }
    fn left(&mut self, mut at: u32) {
        #[cfg(debug_assertions)]
        if self.sorted.is_some() {
            return;
        }
        while at != NONE {
            #[cfg(debug_assertions)]
            self.visited.set(self.visited.get() + 1);
            self.push(at);
            at = self.nodes[at as usize].left;
        }
    }
}
impl Iterator for Slots<'_> {
    type Item = (u64, u32);
    fn next(&mut self) -> Option<(u64, u32)> {
        #[cfg(debug_assertions)]
        if let Some(s) = &mut self.sorted {
            let (&first, rest) = s.split_first()?;
            *s = rest;
            self.visited.set(self.visited.get() + 1);
            return Some(first);
        }
        let at = self.pop()?;
        let n = self.nodes[at as usize];
        self.left(n.right);
        Some((n.key, n.slot))
    }
}

struct Tree {
    root: u32,
    nodes: Vec<Node>,
    free: Vec<u32>,
    slot_to_node: Vec<u32>,
    len: usize,
    #[cfg(debug_assertions)]
    comparisons: Cell<u64>,
    #[cfg(debug_assertions)]
    visited: Cell<u64>,
    #[cfg(debug_assertions)]
    moves: Cell<u64>,
    #[cfg(debug_assertions)]
    sorted: Vec<(u64, u32)>,
    #[cfg(debug_assertions)]
    fault: IndexFault,
    #[cfg(debug_assertions)]
    limit: u32,
}
#[rustfmt::skip] impl Tree {
    #[inline(never)] fn new() -> Self { Self { root: NONE, nodes: Vec::new(), free: Vec::new(), slot_to_node: Vec::new(), len: 0, #[cfg(debug_assertions)] comparisons: Cell::new(0), #[cfg(debug_assertions)] visited: Cell::new(0), #[cfg(debug_assertions)] moves: Cell::new(0), #[cfg(debug_assertions)] sorted: Vec::new(), #[cfg(debug_assertions)] fault: IndexFault::None, #[cfg(debug_assertions)] limit: LIMIT } }
    #[inline(always)] fn add_moves(&self, n: u64) { #[cfg(debug_assertions)] self.moves.set(self.moves.get() + n); #[cfg(not(debug_assertions))] { let _ = n; } }
    #[inline(always)] fn push_moves(&self, len: usize, cap: usize) { self.add_moves(1 + if len == cap { len as u64 } else { 0 }); }
    fn height(&self, at: u32) -> u8 { if at != NONE { self.nodes[at as usize].height } else { 0 } }
    fn fix(&mut self, at: u32) { let n = self.nodes[at as usize]; self.nodes[at as usize].height = 1 + self.height(n.left).max(self.height(n.right)); }
    fn rot_l(&mut self, at: u32) -> u32 { self.add_moves(2); let n = self.nodes[at as usize].right; self.nodes[at as usize].right = self.nodes[n as usize].left; self.nodes[n as usize].left = at; self.fix(at); self.fix(n); n }
    fn rot_r(&mut self, at: u32) -> u32 { self.add_moves(2); let n = self.nodes[at as usize].left; self.nodes[at as usize].left = self.nodes[n as usize].right; self.nodes[n as usize].right = at; self.fix(at); self.fix(n); n }
    fn balance(&mut self, at: u32) -> u32 { self.fix(at); let n = self.nodes[at as usize]; let s = self.height(n.left) as i16 - self.height(n.right) as i16; if s > 1 { let l = self.nodes[n.left as usize]; if self.height(l.right) > self.height(l.left) { self.nodes[at as usize].left = self.rot_l(n.left); } self.rot_r(at) } else if s < -1 { let r = self.nodes[n.right as usize]; if self.height(r.left) > self.height(r.right) { self.nodes[at as usize].right = self.rot_r(n.right); } self.rot_l(at) } else { at } }
    fn limit(&self) -> u32 { #[cfg(debug_assertions)] { self.limit } #[cfg(not(debug_assertions))] { LIMIT } }
    /// The index a new node or slot takes when `len` are in use, refused at the limit before anything changes.
    fn index(&self, len: usize) -> u32 { match u32::try_from(len) { Ok(at) if at < self.limit() => at, _ => crate::refusal::index_full(self.limit()) } }
    /// The seeded unchecked index: `len as u32`, at the width the limit stands for.
    #[cfg(debug_assertions)] fn cast(&self, len: usize) -> Option<u32> { (self.fault == IndexFault::CastAfterPush).then(|| (len as u64 % (self.limit as u64 + 1)) as u32) }
    fn slot_index(&self) -> u32 { #[cfg(debug_assertions)] if let Some(at) = self.cast(self.slot_to_node.len()) { return at; } self.index(self.slot_to_node.len()) }
    fn make(&mut self, key: u64, slot: u32) -> u32 {
        let n = Node { key, slot, left: NONE, right: NONE, height: 1 };
        if let Some(at) = self.free.pop() { self.add_moves(1); self.nodes[at as usize] = n; return at; }
        #[cfg(debug_assertions)] if self.cast(0).is_some() { self.push_moves(self.nodes.len(), self.nodes.capacity()); self.nodes.push(n); return self.cast(self.nodes.len()).unwrap() - 1; }
        let at = self.index(self.nodes.len()); self.push_moves(self.nodes.len(), self.nodes.capacity()); self.nodes.push(n); at
    }
    fn min(&mut self, at: u32) -> (u32, u64, u32) { let l = self.nodes[at as usize].left; if l == NONE { let n = self.nodes[at as usize]; self.free.push(at); return (n.right, n.key, n.slot); } let (l, k, s) = self.min(l); self.nodes[at as usize].left = l; (self.balance(at), k, s) }
    #[inline(never)] fn slots(&self) -> Slots<'_> { let mut out = Slots::empty(self); out.left(self.root); out }
    #[inline(always)] fn cmp_at(&self, key: u64, n: Node, cmp: Option<&dyn KeyCmp>) -> Ordering { #[cfg(debug_assertions)] { self.comparisons.set(self.comparisons.get() + 1); } match cmp { Some(c) => c.cmp_slot(n.slot), None => key.cmp(&n.key) } }
    #[inline(never)] fn lookup(&self, key: u64, mode: u8, cmp: Option<&dyn KeyCmp>) -> Option<(u64, u32)> {
        #[cfg(debug_assertions)] if mode == 0 && self.fault == IndexFault::Linear { for (k, s) in self.slots() { if self.cmp_at(key, Node { key: k, slot: s, left: NONE, right: NONE, height: 0 }, cmp) == Ordering::Equal { return Some((k, s)); } } return None; }
        #[cfg(debug_assertions)] if mode == 0 && self.fault == IndexFault::SortedVec { return self.sorted.binary_search_by(|&(k, s)| self.cmp_at(key, Node { key: k, slot: s, left: NONE, right: NONE, height: 0 }, cmp).reverse()).ok().map(|i| self.sorted[i]); }
        let (mut at, mut found) = (self.root, None);
        while at != NONE {
            let n = self.nodes[at as usize];
            match self.cmp_at(key, n, cmp) {
                Ordering::Less => { if mode == 1 || mode == 3 { found = Some((n.key, n.slot)); } at = n.left; }
                Ordering::Greater => { if mode == 2 { found = Some((n.key, n.slot)); } at = n.right; }
                Ordering::Equal if mode == 0 => return Some((n.key, n.slot)),
                Ordering::Equal if mode == 3 => at = n.right,
                Ordering::Equal => { if mode == 1 { found = Some((n.key, n.slot)); } at = n.left; }
            }
        }
        found
    }
    #[inline(never)] fn first(&self) -> Option<(u64, u32)> { let mut at = self.root; if at == NONE { return None; } while self.nodes[at as usize].left != NONE { at = self.nodes[at as usize].left; } let n = self.nodes[at as usize]; Some((n.key, n.slot)) }
    #[inline(never)] fn lower_slots(&self, key: u64, cmp: Option<&dyn KeyCmp>) -> Slots<'_> { let mut out = Slots::empty(self); let mut at = self.root; while at != NONE { let n = self.nodes[at as usize]; match self.cmp_at(key, n, cmp) { Ordering::Less | Ordering::Equal => { out.push(at); at = n.left; } Ordering::Greater => at = n.right } } out }
    fn put_node(&mut self, at: u32, key: u64, alloc_slot: bool, cmp: Option<&dyn KeyCmp>) -> (u32, Option<u32>) {
        if at == NONE {
            let slot = if alloc_slot { self.slot_index() } else { 0 };
            let node = self.make(key, slot);
            if alloc_slot { self.push_moves(self.slot_to_node.len(), self.slot_to_node.capacity()); self.slot_to_node.push(node); }
            self.len += 1; return (node, None);
        }
        let cur = self.nodes[at as usize];
        match self.cmp_at(key, cur, cmp) {
            Ordering::Equal => (at, Some(cur.slot)),
            Ordering::Less => { let (c, r) = self.put_node(cur.left, key, alloc_slot, cmp); if r.is_none() { self.nodes[at as usize].left = c; (self.balance(at), r) } else { (at, r) } }
            Ordering::Greater => { let (c, r) = self.put_node(cur.right, key, alloc_slot, cmp); if r.is_none() { self.nodes[at as usize].right = c; (self.balance(at), r) } else { (at, r) } }
        }
    }
    #[inline(never)] fn put(&mut self, key: u64, alloc_slot: bool, cmp: Option<&dyn KeyCmp>) -> Option<u32> {
        #[cfg(debug_assertions)] if self.fault == IndexFault::SortedVec { return match self.sorted.binary_search_by(|&(k, s)| self.cmp_at(key, Node { key: k, slot: s, left: NONE, right: NONE, height: 0 }, cmp).reverse()) { Ok(i) => Some(self.sorted[i].1), Err(i) => { let slot = if alloc_slot { let s = self.index(self.slot_to_node.len()); self.push_moves(self.slot_to_node.len(), self.slot_to_node.capacity()); self.slot_to_node.push(0); s } else { 0 }; let shift = (self.sorted.len() - i) as u64; self.push_moves(self.sorted.len(), self.sorted.capacity()); self.add_moves(shift); self.sorted.insert(i, (key, slot)); self.len += 1; None } }; }
        let (root, existing) = self.put_node(self.root, key, alloc_slot, cmp); self.root = root; existing
    }
    fn take_node(&mut self, at: u32, key: u64, cmp: Option<&dyn KeyCmp>) -> (u32, Option<u32>) {
        if at == NONE { return (NONE, None); }
        let side = self.cmp_at(key, self.nodes[at as usize], cmp);
        let (next, found) = match side {
            Ordering::Less => self.take_node(self.nodes[at as usize].left, key, cmp),
            Ordering::Greater => self.take_node(self.nodes[at as usize].right, key, cmp),
            Ordering::Equal => { let n = self.nodes[at as usize]; if n.left == NONE || n.right == NONE { self.free.push(at); return (if n.left == NONE { n.right } else { n.left }, Some(n.slot)); } let (r, k, s) = self.min(n.right); self.nodes[at as usize].key = k; self.nodes[at as usize].slot = s; if !self.slot_to_node.is_empty() { self.slot_to_node[s as usize] = at; } self.nodes[at as usize].right = r; return (self.balance(at), Some(n.slot)); }
        };
        match side { Ordering::Less => self.nodes[at as usize].left = next, _ => self.nodes[at as usize].right = next }
        (self.balance(at), found)
    }
    #[inline(never)] fn take(&mut self, key: u64, cmp: Option<&dyn KeyCmp>) -> Option<u32> {
        #[cfg(debug_assertions)] if self.fault == IndexFault::SortedVec { let i = self.sorted.binary_search_by(|&(k, s)| self.cmp_at(key, Node { key: k, slot: s, left: NONE, right: NONE, height: 0 }, cmp).reverse()).ok()?; let (_, slot) = self.sorted.remove(i); self.add_moves((self.sorted.len() - i) as u64); self.len -= 1; if self.slot_to_node.pop().is_some() { let last = self.slot_to_node.len() as u32; if slot < last { if let Some(e) = self.sorted.iter_mut().find(|(_, s)| *s == last) { e.1 = slot; } } } return Some(slot); }
        let (root, found) = self.take_node(self.root, key, cmp); self.root = root;
        let slot = found?; self.len -= 1;
        if let Some(moved) = self.slot_to_node.pop() {
            if (slot as usize) < self.slot_to_node.len() { self.slot_to_node[slot as usize] = moved; self.nodes[moved as usize].slot = slot; }
        }
        Some(slot)
    }
    #[inline(never)] fn pop_first_key(&mut self) -> Option<u64> { let (k, _) = self.first()?; self.take(k, None); Some(k) }
    #[inline(never)] fn retain_keys(&mut self, keep: &mut dyn FnMut(u64) -> bool) { let mut next = self.first(); while let Some((k, _)) = next { if !keep(k) { self.take(k, None); } next = self.lookup(k, 3, None); } }
    #[inline(never)] fn order_dest(&self) -> Vec<u32> { let mut dest = vec![0u32; self.len]; for (new, (_, old)) in self.slots().enumerate() { dest[old as usize] = new as u32; } dest }
    #[inline(never)] fn drain_dest(&mut self) -> Vec<u32> { let dest = self.order_dest(); self.root = NONE; self.nodes.clear(); self.free.clear(); self.slot_to_node.clear(); self.len = 0; dest }
    #[inline(never)] fn compact_order(&mut self) -> Vec<u32> {
        let dest = self.order_dest(); let mut next = vec![0u32; self.len];
        for (old, &new) in dest.iter().enumerate() { let node = self.slot_to_node[old]; self.nodes[node as usize].slot = new; next[new as usize] = node; }
        self.slot_to_node = next; dest
    }
    fn comparisons(&self) -> u64 { #[cfg(debug_assertions)] { self.comparisons.get() } #[cfg(not(debug_assertions))] { 0 } }
    fn reset_comparisons(&self) { #[cfg(debug_assertions)] { self.comparisons.set(0); } } fn moves(&self) -> u64 { #[cfg(debug_assertions)] { self.moves.get() } #[cfg(not(debug_assertions))] { 0 } } fn reset_moves(&self) { #[cfg(debug_assertions)] { self.moves.set(0); } }
    fn set_fault(&mut self, fault: IndexFault) { #[cfg(debug_assertions)] { self.fault = fault; } #[cfg(not(debug_assertions))] { let _ = fault; } }
    #[cfg(debug_assertions)] fn set_limit(&mut self, limit: u32) { assert!(self.nodes.is_empty(), "lower the limit of an empty index"); self.limit = limit; }
}

#[rustfmt::skip] struct IntMap<V> { tree: Tree, values: Vec<V> }
#[rustfmt::skip] impl<V> IntMap<V> {
    fn new() -> Self { Self { tree: Tree::new(), values: Vec::new() } }
    fn get(&self, key: u64) -> Option<&V> { Some(&self.values[self.tree.lookup(key, 0, None)?.1 as usize]) }
    fn get_mut(&mut self, key: u64) -> Option<&mut V> { let s = self.tree.lookup(key, 0, None)?.1; Some(&mut self.values[s as usize]) }
    fn set(&mut self, key: u64, value: V) { match self.tree.put(key, true, None) { Some(s) => self.values[s as usize] = value, None => { self.tree.push_moves(self.values.len(), self.values.capacity()); self.values.push(value); } } }
    fn insert(&mut self, key: u64, value: V) -> Option<V> { match self.tree.put(key, true, None) { Some(s) => Some(core::mem::replace(&mut self.values[s as usize], value)), None => { self.tree.push_moves(self.values.len(), self.values.capacity()); self.values.push(value); None } } }
    fn remove(&mut self, key: u64) -> Option<V> { Some(self.values.swap_remove(self.tree.take(key, None)? as usize)) }
    fn erase(&mut self, key: u64) { if let Some(s) = self.tree.take(key, None) { self.values.swap_remove(s as usize); } }
    fn first(&self) -> Option<(u64, &V)> { let (k, s) = self.tree.first()?; Some((k, &self.values[s as usize])) }
    fn lookup_pair(&self, key: u64, mode: u8) -> Option<(u64, &V)> { let (k, s) = self.tree.lookup(key, mode, None)?; Some((k, &self.values[s as usize])) }
    fn iter(&self) -> impl Iterator<Item = (u64, &V)> { self.tree.slots().map(|(k, s)| (k, &self.values[s as usize])) }
    fn retain(&mut self, keep: &mut dyn FnMut(u64, &mut V) -> bool) { let mut next = self.tree.first(); while let Some((k, s)) = next { if !keep(k, &mut self.values[s as usize]) { self.erase(k); } next = self.tree.lookup(k, 3, None); } }
    fn for_each_mut(&mut self, f: &mut dyn FnMut(u64, &mut V)) { for (k, s) in self.tree.slots() { f(k, &mut self.values[s as usize]); } }
}

/// An ordered map for keys that pack order-preservingly into `u64`, backed by the shared integer index.
#[rustfmt::skip] pub struct KeyMap<K, V> { inner: IntMap<V>, _key: PhantomData<K> }
#[rustfmt::skip] impl<K: PackKey, V> Default for KeyMap<K, V> { fn default() -> Self { Self::new() } }
#[rustfmt::skip] impl<K: PackKey, V> KeyMap<K, V> {
    #[inline(always)] pub fn new() -> Self { Self { inner: IntMap::new(), _key: PhantomData } }
    #[inline(always)] pub fn get(&self, key: K) -> Option<&V> { self.inner.get(key.pack()) }
    #[inline(always)] pub fn get_mut(&mut self, key: K) -> Option<&mut V> { self.inner.get_mut(key.pack()) }
    #[inline(always)] pub fn contains_key(&self, key: K) -> bool { self.inner.tree.lookup(key.pack(), 0, None).is_some() }
    #[inline(always)] pub fn set(&mut self, key: K, value: V) { self.inner.set(key.pack(), value); }
    #[inline(always)] pub fn insert(&mut self, key: K, value: V) -> Option<V> { self.inner.insert(key.pack(), value) }
    #[inline(always)] pub fn remove(&mut self, key: K) -> Option<V> { self.inner.remove(key.pack()) }
    #[inline(always)] pub fn erase(&mut self, key: K) { self.inner.erase(key.pack()); }
    #[inline(always)] pub fn first_key_value(&self) -> Option<(K, &V)> { self.inner.first().map(|(k, v)| (K::unpack(k), v)) }
    #[inline(always)] pub fn lower_bound(&self, key: K) -> Option<(K, &V)> { self.inner.lookup_pair(key.pack(), 1).map(|(k, v)| (K::unpack(k), v)) }
    #[inline(always)] pub fn predecessor(&self, key: K) -> Option<(K, &V)> { self.inner.lookup_pair(key.pack(), 2).map(|(k, v)| (K::unpack(k), v)) }
    #[inline(always)] pub fn iter(&self) -> impl Iterator<Item = (K, &V)> { self.inner.iter().map(|(k, v)| (K::unpack(k), v)) }
    #[inline(always)] pub fn keys(&self) -> impl Iterator<Item = K> + '_ { self.inner.tree.slots().map(|(k, _)| K::unpack(k)) }
    #[inline(always)] pub fn values(&self) -> impl Iterator<Item = &V> { self.inner.iter().map(|(_, v)| v) }
    #[inline(always)] pub fn retain(&mut self, mut keep: impl FnMut(K, &mut V) -> bool) { self.inner.retain(&mut |k, v| keep(K::unpack(k), v)); }
    #[inline(always)] pub fn for_each_mut(&mut self, mut f: impl FnMut(K, &mut V)) { self.inner.for_each_mut(&mut |k, v| f(K::unpack(k), v)); }
    #[inline(always)] pub fn clear(&mut self) { *self = Self::new(); } #[inline(always)] pub fn len(&self) -> usize { self.inner.tree.len } #[inline(always)] pub fn is_empty(&self) -> bool { self.inner.tree.len == 0 }
    #[inline(always)] pub fn comparisons(&self) -> u64 { self.inner.tree.comparisons() } #[doc(hidden)] #[inline(always)] pub fn reset_comparisons(&self) { self.inner.tree.reset_comparisons(); } #[inline(always)] pub fn moves(&self) -> u64 { self.inner.tree.moves() } #[doc(hidden)] #[inline(always)] pub fn reset_moves(&self) { self.inner.tree.reset_moves(); } #[doc(hidden)] #[inline(always)] pub fn set_fault(&mut self, fault: IndexFault) { self.inner.tree.set_fault(fault); }
    #[cfg(debug_assertions)] #[doc(hidden)] pub fn set_limit(&mut self, limit: u32) { self.inner.tree.set_limit(limit); }
}

#[cfg(debug_assertions)]
impl<K: PackKey, V> KeyMap<K, V> {
    /// Entries visited inside the index walk, including its prefetched left path.
    #[doc(hidden)]
    pub fn visited(&self) -> u64 {
        self.inner.tree.visited.get()
    }
    /// Starts a new measurement of entries visited by iteration.
    #[doc(hidden)]
    pub fn reset_visited(&self) {
        self.inner.tree.visited.set(0);
    }
}

/// An ordered set for keys that pack order-preservingly into `u64`, with no value slab.
#[rustfmt::skip] pub struct KeySet<K> { tree: Tree, _key: PhantomData<K> }
#[rustfmt::skip] impl<K: PackKey> Default for KeySet<K> { fn default() -> Self { Self::new() } }
#[rustfmt::skip] impl<K: PackKey> KeySet<K> {
    #[inline(always)] pub fn new() -> Self { Self { tree: Tree::new(), _key: PhantomData } }
    #[inline(always)] pub fn insert(&mut self, key: K) -> bool { self.tree.put(key.pack(), false, None).is_none() }
    #[inline(always)] pub fn remove(&mut self, key: K) -> bool { self.tree.take(key.pack(), None).is_some() }
    #[inline(always)] pub fn contains(&self, key: K) -> bool { self.tree.lookup(key.pack(), 0, None).is_some() }
    #[inline(always)] pub fn pop_first(&mut self) -> Option<K> { self.tree.pop_first_key().map(K::unpack) }
    #[inline(always)] pub fn iter(&self) -> impl Iterator<Item = K> + '_ { self.tree.slots().map(|(k, _)| K::unpack(k)) }
    #[inline(always)] pub fn extend(&mut self, keys: impl IntoIterator<Item = K>) { for k in keys { self.insert(k); } }
    #[inline(always)] pub fn retain(&mut self, mut keep: impl FnMut(K) -> bool) { self.tree.retain_keys(&mut |k| keep(K::unpack(k))); }
    #[inline(always)] pub fn clear(&mut self) { *self = Self::new(); } #[inline(always)] pub fn len(&self) -> usize { self.tree.len } #[inline(always)] pub fn is_empty(&self) -> bool { self.tree.len == 0 }
    #[inline(always)] pub fn comparisons(&self) -> u64 { self.tree.comparisons() } #[doc(hidden)] #[inline(always)] pub fn reset_comparisons(&self) { self.tree.reset_comparisons(); } #[inline(always)] pub fn moves(&self) -> u64 { self.tree.moves() } #[doc(hidden)] #[inline(always)] pub fn reset_moves(&self) { self.tree.reset_moves(); } #[doc(hidden)] #[inline(always)] pub fn set_fault(&mut self, fault: IndexFault) { self.tree.set_fault(fault); }
    #[cfg(debug_assertions)] #[doc(hidden)] pub fn set_limit(&mut self, limit: u32) { self.tree.set_limit(limit); }
}

/// An ordered map for general `Ord` keys that do not pack into `u64`, sharing the same balanced index.
#[rustfmt::skip] pub struct OrderedMap<K, V> { tree: Tree, values: Vec<(K, V)> }
#[rustfmt::skip] impl<K: Ord, V> Default for OrderedMap<K, V> { fn default() -> Self { Self::new() } }
#[rustfmt::skip] impl<K: Ord, V> OrderedMap<K, V> {
    pub fn new() -> Self { Self { tree: Tree::new(), values: Vec::new() } }
    #[inline(never)] fn locate(&self, key: &K, mode: u8) -> Option<u32> { let p = Probe(key, &self.values); self.tree.lookup(0, mode, Some(&p)).map(|(_, s)| s) }
    fn pair(&self, slot: u32) -> (&K, &V) { let (k, v) = &self.values[slot as usize]; (k, v) }
    pub fn get(&self, key: &K) -> Option<&V> { Some(&self.values[self.locate(key, 0)? as usize].1) }
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> { let s = self.locate(key, 0)?; Some(&mut self.values[s as usize].1) }
    pub fn contains_key(&self, key: &K) -> bool { self.locate(key, 0).is_some() }
    pub fn insert(&mut self, key: K, value: V) -> Option<V> { let p = Probe(&key, &self.values); match self.tree.put(0, true, Some(&p)) { Some(s) => Some(core::mem::replace(&mut self.values[s as usize].1, value)), None => { self.tree.push_moves(self.values.len(), self.values.capacity()); self.values.push((key, value)); None } } }
    pub fn remove(&mut self, key: &K) -> Option<V> { let p = Probe(key, &self.values); let s = self.tree.take(0, Some(&p))?; Some(self.values.swap_remove(s as usize).1) }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> { self.tree.slots().map(|(_, s)| self.pair(s)) }
    pub fn lower_bound(&self, key: &K) -> Option<(&K, &V)> { Some(self.pair(self.locate(key, 1)?)) }
    pub fn predecessor(&self, key: &K) -> Option<(&K, &V)> { Some(self.pair(self.locate(key, 2)?)) }
    pub fn range<'a>(&'a self, r: std::ops::Range<&'a K>) -> impl Iterator<Item = (&'a K, &'a V)> + 'a { let end = r.end; self.range_from(r.start).take_while(move |(k, _)| *k < end) }
    pub fn range_from<'a>(&'a self, start: &K) -> impl Iterator<Item = (&'a K, &'a V)> + 'a { let p = Probe(start, &self.values); self.tree.lower_slots(0, Some(&p)).map(|(_, s)| self.pair(s)) }
    pub fn keys(&self) -> impl Iterator<Item = &K> { self.iter().map(|(k, _)| k) } pub fn values(&self) -> impl Iterator<Item = &V> { self.iter().map(|(_, v)| v) }
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> { let mut dest = self.tree.compact_order(); permute(&mut self.values, &mut dest); self.values.iter_mut().map(|(_, v)| v) }
    pub fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) { let mut next = self.tree.first().map(|(_, s)| s); while let Some(s) = next { let (k, v) = &mut self.values[s as usize]; if keep(k, v) { next = self.tree.lookup(0, 3, Some(&Probe(&self.values[s as usize].0, &self.values))).map(|(_, s)| s); } else { let rm = self.tree.take(0, Some(&Probe(&self.values[s as usize].0, &self.values))).unwrap(); let (old_k, _) = self.values.swap_remove(rm as usize); next = self.tree.lookup(0, 3, Some(&Probe(&old_k, &self.values))).map(|(_, s)| s); } } }
    pub fn first_key_value(&self) -> Option<(&K, &V)> { Some(self.pair(self.tree.first()?.1)) }
    pub fn clear(&mut self) { *self = Self::new(); } pub fn len(&self) -> usize { self.tree.len } pub fn is_empty(&self) -> bool { self.tree.len == 0 }
    pub fn comparisons(&self) -> u64 { self.tree.comparisons() } #[doc(hidden)] pub fn reset_comparisons(&self) { self.tree.reset_comparisons(); } pub fn moves(&self) -> u64 { self.tree.moves() } #[doc(hidden)] pub fn reset_moves(&self) { self.tree.reset_moves(); } #[doc(hidden)] pub fn set_fault(&mut self, fault: IndexFault) { self.tree.set_fault(fault); }
    #[cfg(debug_assertions)] #[doc(hidden)] pub fn set_limit(&mut self, limit: u32) { self.tree.set_limit(limit); }
    pub fn drain(&mut self) -> std::vec::IntoIter<(K, V)> where K: Clone { let mut dest = self.tree.drain_dest(); permute(&mut self.values, &mut dest); std::mem::take(&mut self.values).into_iter() }
}

#[cfg(debug_assertions)]
impl<K, V> OrderedMap<K, V> {
    /// Heap bytes and live backing allocations, excluding storage owned by keys and values.
    pub fn retained_storage(&self) -> (usize, usize) {
        let bytes = [
            self.tree.nodes.capacity() * core::mem::size_of::<Node>(),
            self.tree.free.capacity() * core::mem::size_of::<u32>(),
            self.tree.slot_to_node.capacity() * core::mem::size_of::<u32>(),
            self.tree.sorted.capacity() * core::mem::size_of::<(u64, u32)>(),
            self.values.capacity() * core::mem::size_of::<(K, V)>(),
        ];
        (
            bytes.iter().sum(),
            bytes.iter().filter(|n| **n != 0).count(),
        )
    }
}

/// An ordered set over the shared balanced index.
pub struct OrderedSet<K>(OrderedMap<K, ()>);
#[rustfmt::skip] impl<K: Ord> Default for OrderedSet<K> { fn default() -> Self { Self::new() } }
#[rustfmt::skip] impl<K: Ord> OrderedSet<K> {
    pub fn new() -> Self { Self(OrderedMap::new()) } pub fn insert(&mut self, key: K) -> bool { self.0.insert(key, ()).is_none() }
    pub fn remove(&mut self, key: &K) -> bool { self.0.remove(key).is_some() } pub fn contains(&self, key: &K) -> bool { self.0.contains_key(key) }
    pub fn iter(&self) -> impl Iterator<Item = &K> { self.0.keys() } pub fn is_empty(&self) -> bool { self.0.is_empty() }
    pub fn range<'a>(&'a self, r: std::ops::Range<&'a K>) -> impl Iterator<Item = &'a K> + 'a { self.0.range(r).map(|(k, _)| k) }
    pub fn range_from<'a>(&'a self, start: &K) -> impl Iterator<Item = &'a K> + 'a { self.0.range_from(start).map(|(k, _)| k) }
    pub fn predecessor(&self, key: &K) -> Option<&K> { self.0.predecessor(key).map(|(k, _)| k) }
    pub fn pop_first(&mut self) -> Option<K> where K: Clone { let k = self.0.first_key_value()?.0.clone(); self.remove(&k); Some(k) }
    pub fn drain(&mut self) -> impl Iterator<Item = K> where K: Clone { self.0.drain().map(|(k, ())| k) }
    pub fn extend(&mut self, keys: impl IntoIterator<Item = K>) { for k in keys { self.insert(k); } }
    pub fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) { self.0.retain(|k, _| keep(k)); }
    pub fn comparisons(&self) -> u64 { self.0.comparisons() } #[doc(hidden)] pub fn reset_comparisons(&self) { self.0.reset_comparisons(); } pub fn moves(&self) -> u64 { self.0.moves() } #[doc(hidden)] pub fn reset_moves(&self) { self.0.reset_moves(); } #[doc(hidden)] pub fn set_fault(&mut self, fault: IndexFault) { self.0.set_fault(fault); }
    #[cfg(debug_assertions)] #[doc(hidden)] pub fn set_limit(&mut self, limit: u32) { self.0.set_limit(limit); }
}

/// A bounded map sharing the engine's one ordered index.
pub type SortedMap<K, V> = OrderedMap<K, V>;
/// A bounded set sharing the engine's one ordered index.
pub type SortedSet<K> = OrderedSet<K>;
