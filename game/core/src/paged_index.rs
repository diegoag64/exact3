//! Persistent key directories. Children stay attached across comparison unwinds.
//!
//! A node is a page of at most 32 entries shared by reference: a clone shares
//! them all, and a write copies the nodes on its path that another holds. A
//! directory whose values are nothing is the whole map ([`Index::digest`],
//! [`Index::changes`]); each node keeps its entries' hash until it is written.
use exact_game_store::{Count, Work};
use std::cell::Cell;
use std::rc::Rc;
const FANOUT: usize = 32;
#[derive(Clone)]
enum Link<K: Copy + Ord> {
    Slot(u32),
    Child(Rc<Node<K>>),
}
#[derive(Clone)]
struct Node<K: Copy + Ord> {
    entries: Vec<(K, Link<K>)>,
    leaf: bool,
    hash: Cell<Option<u64>>,
}
/// The node behind `node`, copied where another directory shares it, and its
/// hash forgotten.
fn owned<'a, K: Copy + Ord>(node: &'a mut Rc<Node<K>>, work: &Work) -> &'a mut Node<K> {
    if Rc::strong_count(node) > 1 {
        work.add(Count::PagesCopied, 1);
    }
    let node = Rc::make_mut(node);
    node.hash.set(None);
    node
}
impl<K: Copy + Ord> Node<K> {
    fn new(entries: Vec<(K, Link<K>)>, leaf: bool) -> Self {
        Self {
            entries,
            leaf,
            hash: Cell::new(None),
        }
    }
    fn position(&self, key: &K) -> Result<usize, usize> {
        self.entries.binary_search_by(|(k, _)| k.cmp(key))
    }
    /// Where a search for `key` (or past it) goes in this node; with no key,
    /// its first entry.
    fn place(&self, key: Option<&K>, after: bool) -> usize {
        match (key, self.leaf) {
            (None, _) => 0,
            (Some(key), true) => self
                .position(key)
                .map_or_else(|i| i, |i| i + usize::from(after)),
            (Some(key), false) => self.child(key),
        }
    }
    fn child(&self, key: &K) -> usize {
        self.position(key).unwrap_or_else(|i| i.saturating_sub(1))
    }
    fn get(&self, key: &K) -> Option<(&K, &u32)> {
        if self.entries.is_empty() {
            return None;
        }
        let at = if self.leaf {
            self.position(key).ok()?
        } else {
            self.child(key)
        };
        match &self.entries[at] {
            (k, Link::Slot(i)) => Some((k, i)),
            (_, Link::Child(c)) => c.get(key),
        }
    }
    fn insert(&mut self, key: K, slot: u32, work: &Work) -> Option<Rc<Self>> {
        if self.leaf {
            match self.position(&key) {
                Ok(i) => self.entries[i].1 = Link::Slot(slot),
                Err(i) => self.entries.insert(i, (key, Link::Slot(slot))),
            }
        } else {
            let at = self.child(&key);
            let Link::Child(child) = &mut self.entries[at].1 else {
                unreachable!()
            };
            let split = owned(child, work).insert(key, slot, work);
            self.entries[at].0 = child.entries[0].0;
            if let Some(right) = split {
                self.entries
                    .insert(at + 1, (right.entries[0].0, Link::Child(right)));
            }
        }
        (self.entries.len() > FANOUT)
            .then(|| Rc::new(Self::new(self.entries.split_off(FANOUT / 2), self.leaf)))
    }
    fn remove(&mut self, key: &K, work: &Work) {
        if self.leaf {
            if let Ok(i) = self.position(key) {
                self.entries.remove(i);
            }
        } else {
            let at = self.child(key);
            let Link::Child(child) = &mut self.entries[at].1 else {
                unreachable!()
            };
            owned(child, work).remove(key, work);
            if child.entries.is_empty() {
                self.entries.remove(at);
            } else {
                self.entries[at].0 = child.entries[0].0;
            }
        }
    }
    /// The wrapping sum of `row` over the keys, kept until a write.
    fn sum(&self, cached: bool, row: &mut dyn FnMut(&K) -> u64, work: &Work) -> u64 {
        if let Some(hash) = self.hash.get().filter(|_| cached) {
            return hash;
        }
        work.add(Count::PagedHashes, u64::from(self.leaf));
        let sum = self.entries.iter().fold(0u64, |sum, (key, link)| {
            sum.wrapping_add(match link {
                Link::Slot(_) => row(key),
                Link::Child(c) => c.sum(cached, row, work),
            })
        });
        self.hash.set(Some(sum));
        sum
    }
}
#[derive(Clone)]
pub(crate) struct Index<K: Copy + Ord> {
    root: Rc<Node<K>>,
    len: usize,
    pub work: Work,
}
impl<K: Copy + Ord> Index<K> {
    pub fn new() -> Self {
        Self {
            root: Rc::new(Node::new(Vec::new(), true)),
            len: 0,
            work: Work::default(),
        }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    /// The nodes on a path from the root to a leaf.
    pub fn depth(&self) -> usize {
        let mut n = &*self.root;
        let mut depth = 1;
        while let Some((_, Link::Child(c))) = n.entries.first() {
            (n, depth) = (c, depth + 1);
        }
        depth
    }
    /// The slot of a key, with the key as it was inserted.
    pub fn get(&self, key: &K) -> Option<(&K, &u32)> {
        self.root.get(key)
    }
    pub fn insert(&mut self, key: K, slot: u32) {
        let new = self.get(&key).is_none();
        self.work.add(Count::RowsWritten, 1);
        if let Some(right) = owned(&mut self.root, &self.work).insert(key, slot, &self.work) {
            let left = (self.root.entries[0].0, Link::Child(self.root.clone()));
            let right = (right.entries[0].0, Link::Child(right));
            self.root = Rc::new(Node::new(vec![left, right], false));
        }
        self.len += usize::from(new);
    }
    pub fn remove(&mut self, key: &K) {
        self.work.add(Count::RowsWritten, 1);
        owned(&mut self.root, &self.work).remove(key, &self.work);
        self.len -= 1;
        if self.len == 0 {
            self.root = Rc::new(Node::new(Vec::new(), true));
        }
    }
    /// The entries from the least at or after `key`, or from the first with
    /// none, in order: one search from the root, then along each leaf and up
    /// and down the path between leaves, so each node is entered once. Where
    /// `reseek`, a seeded read searches from the root again at each leaf.
    pub fn range(&self, key: Option<&K>, reseek: bool) -> Range<'_, K> {
        let root = &*self.root;
        let mut r = Range {
            path: [(root, 0); DEEPEST],
            depth: 0,
            work: &self.work,
            #[cfg(debug_assertions)]
            reseek,
        };
        let _ = reseek;
        r.seek(key, false);
        r
    }
    /// The wrapping sum of `row` over every key: each node's part is kept
    /// until it is written, unless `cached` is false.
    pub fn digest(&self, cached: bool, row: &mut dyn FnMut(&K) -> u64) -> u64 {
        self.root.sum(cached, row, &self.work)
    }
    /// Calls `f` with every key of each leaf one directory holds and the
    /// other does not share: what is shared is skipped as one node. A node is
    /// shared only with one of its own height, so the taller directory first
    /// descends alone to the other's height; then both descend together, each
    /// into the children of the nodes they do not share. Each node read counts
    /// a visit. Where `unaligned`, a seeded comparison descends both at once.
    pub fn changes(&self, before: &Self, unaligned: bool, f: &mut dyn FnMut(&K)) {
        let (mut a, mut b) = (vec![&*self.root], vec![&*before.root]);
        let (mut ha, mut hb) = (self.depth(), before.depth());
        self.work.add(Count::PagedSpine, 2);
        loop {
            if ha == hb || unaligned {
                let (x, y) = (a.clone(), b.clone());
                a.retain(|n| !shared(n, &y));
                b.retain(|n| !shared(n, &x));
                if a.iter().chain(&b).all(|n| n.leaf) {
                    break;
                }
            }
            let (down_a, down_b) = (ha >= hb || unaligned, hb >= ha || unaligned);
            for (side, height, down) in [(&mut a, &mut ha, down_a), (&mut b, &mut hb, down_b)] {
                if down {
                    *side = descend(std::mem::take(side));
                    *height = height.saturating_sub(1);
                    self.work.add(Count::PagedSpine, side.len() as u64);
                }
            }
        }
        for (key, _) in a.iter().chain(&b).flat_map(|n| &n.entries) {
            f(key);
        }
    }
}
/// Whether a node is one of `others`, nodes in key order.
fn shared<K: Copy + Ord>(n: &Node<K>, others: &[&Node<K>]) -> bool {
    let first = |n: &Node<K>| n.entries.first().map(|e| e.0);
    let at = others.binary_search_by(|o| first(o).cmp(&first(n)));
    at.is_ok_and(|i| std::ptr::eq(others[i], n))
}
/// The nodes one level below each of `nodes`: a leaf's is itself.
fn descend<K: Copy + Ord>(nodes: Vec<&Node<K>>) -> Vec<&Node<K>> {
    nodes.into_iter().flat_map(below).collect()
}
/// A leaf, or the children of a branch.
fn below<K: Copy + Ord>(n: &Node<K>) -> impl Iterator<Item = &Node<K>> {
    let children = n.entries.iter().filter(|_| !n.leaf);
    n.leaf
        .then_some(n)
        .into_iter()
        .chain(children.map(|(_, link)| match link {
            Link::Child(c) => &**c,
            Link::Slot(_) => unreachable!("a branch holds children"),
        }))
}
/// The most nodes on a path from a root to a leaf. A node at a height above
/// the leaves gains a child only when one below it splits, and splits only
/// past 32, sixteen more than it was made with; so each height takes sixteen
/// times the inserts of the one below to fill, and 2^64 inserts make a
/// directory 17 deep.
const DEEPEST: usize = 17;
/// A cursor over a directory's entries in order: the path from the root to
/// the leaf it reads, each node with the place in it of what it reads next.
pub(crate) struct Range<'a, K: Copy + Ord> {
    path: [(&'a Node<K>, usize); DEEPEST],
    /// The nodes on the path; none once every entry is read.
    depth: usize,
    work: &'a Work,
    /// Whether a seeded read searches from the root again at each leaf.
    #[cfg(debug_assertions)]
    reseek: bool,
}
impl<'a, K: Copy + Ord> Range<'a, K> {
    /// Searches from the root for the least entry at or after `key` (or
    /// strictly after it); with no key, the first.
    fn seek(&mut self, key: Option<&K>, after: bool) {
        let root = self.path[0].0;
        self.path[0].1 = root.place(key, after);
        self.work.add(Count::PagedSpine, 1);
        self.down(0, key, after);
        self.settle();
    }
    /// From the node at `d` on the path, its place set, down to a leaf: each
    /// node below at the place `key` finds in it, or at its first.
    fn down(&mut self, mut d: usize, key: Option<&K>, after: bool) {
        loop {
            let (n, at) = self.path[d];
            let Some((_, Link::Child(c))) = n.entries.get(at) else {
                break;
            };
            self.work.add(Count::PagedSpine, 1);
            d += 1;
            self.path[d] = (c, c.place(key, after));
        }
        self.depth = d + 1;
    }
    /// Past the end of a leaf, climbs to the nearest node with a child after
    /// the one below it, and descends to that child's first leaf; or ends.
    fn settle(&mut self) {
        let (leaf, at) = self.path[self.depth - 1];
        if at < leaf.entries.len() {
            return;
        }
        let mut d = self.depth - 1;
        loop {
            if d == 0 {
                self.depth = 0;
                return;
            }
            d -= 1;
            let (n, at) = &mut self.path[d];
            if *at + 1 < n.entries.len() {
                *at += 1;
                break;
            }
        }
        self.down(d, None, false);
    }
}
impl<'a, K: Copy + Ord> Iterator for Range<'a, K> {
    type Item = (&'a K, &'a u32);
    fn next(&mut self) -> Option<Self::Item> {
        let top = self.depth.checked_sub(1)?;
        let (leaf, at) = self.path[top];
        let (key, Link::Slot(slot)) = &leaf.entries[at] else {
            unreachable!("a leaf holds slots")
        };
        self.path[top].1 = at + 1;
        #[cfg(debug_assertions)]
        let reseek = self.reseek;
        #[cfg(not(debug_assertions))]
        let reseek = false;
        match reseek && at + 1 == leaf.entries.len() {
            true => self.seek(Some(key), true),
            false => self.settle(),
        }
        Some((key, slot))
    }
}
