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
enum Body<K: Copy + Ord> {
    Leaf(Vec<(K, u32)>),
    Branch(Vec<(K, Rc<Node<K>>)>),
}

#[derive(Clone)]
struct Node<K: Copy + Ord> {
    body: Body<K>,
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

#[inline]
fn branch_child<K: Copy + Ord>(children: &[(K, Rc<Node<K>>)], key: &K) -> usize {
    if children.last().is_some_and(|entry| key >= &entry.0) {
        return children.len() - 1;
    }
    children
        .binary_search_by(|(k, _)| k.cmp(key))
        .unwrap_or_else(|i| i.saturating_sub(1))
}

fn split_tail<T>(entries: &mut Vec<T>) -> Vec<T> {
    let mut right = Vec::with_capacity(FANOUT + 1);
    right.extend(entries.drain(FANOUT / 2..));
    right
}

impl<K: Copy + Ord> Node<K> {
    fn leaf(entries: Vec<(K, u32)>) -> Self {
        Self {
            body: Body::Leaf(entries),
            hash: Cell::new(None),
        }
    }

    fn branch(children: Vec<(K, Rc<Node<K>>)>) -> Self {
        Self {
            body: Body::Branch(children),
            hash: Cell::new(None),
        }
    }

    #[inline]
    fn is_leaf(&self) -> bool {
        matches!(self.body, Body::Leaf(_))
    }

    #[inline]
    fn len(&self) -> usize {
        match &self.body {
            Body::Leaf(e) => e.len(),
            Body::Branch(c) => c.len(),
        }
    }

    #[inline]
    fn first_entry_key(&self) -> K {
        match &self.body {
            Body::Leaf(e) => e[0].0,
            Body::Branch(c) => c[0].0,
        }
    }

    #[inline]
    fn first_entry_key_opt(&self) -> Option<K> {
        match &self.body {
            Body::Leaf(e) => e.first().map(|(k, _)| *k),
            Body::Branch(c) => c.first().map(|(k, _)| *k),
        }
    }

    /// Where a search for `key` (or past it) goes in this node; with no key,
    /// its first entry.
    fn place(&self, key: Option<&K>, after: bool) -> usize {
        match (key, &self.body) {
            (None, _) => 0,
            (Some(key), Body::Leaf(entries)) => entries
                .binary_search_by(|(k, _)| k.cmp(key))
                .map_or_else(|i| i, |i| i + usize::from(after)),
            (Some(key), Body::Branch(children)) => branch_child(children, key),
        }
    }

    fn get(&self, key: &K, work: &Work) -> Option<(&K, &u32)> {
        let mut n = self;
        loop {
            match &n.body {
                Body::Leaf(entries) => {
                    work.add(Count::PagedSpine, 1);
                    if entries.is_empty() {
                        return None;
                    }
                    let i = entries.binary_search_by(|(k, _)| k.cmp(key)).ok()?;
                    let (k, slot) = &entries[i];
                    return Some((k, slot));
                }
                Body::Branch(children) => {
                    if children.is_empty() {
                        return None;
                    }
                    let at = branch_child(children, key);
                    n = &children[at].1;
                }
            }
        }
    }

    /// Descends once. A shared parent lends a temporary child handle, then
    /// installs it only if the leaf changed. A miss keeps the original path.
    fn edit(node: &mut Rc<Self>, key: Option<K>, edit: Edit, work: &Work) -> Change<K> {
        let children = match &node.body {
            Body::Branch(children) => children,
            Body::Leaf(entries) => {
                work.add(Count::PagedSpine, 1);
                let position = key.map_or(Ok(0), |k| {
                    if entries.last().is_some_and(|e| k > e.0) {
                        Err(entries.len())
                    } else {
                        entries.binary_search_by(|e| e.0.cmp(&k))
                    }
                });
                let old = position.ok().map(|i| entries[i]);
                if matches!(
                    (edit, old),
                    (Edit::Insert(_), Some(_)) | (Edit::Remove, None)
                ) {
                    return Change {
                        old,
                        changed: false,
                        split: None,
                    };
                }
                let Body::Leaf(entries) = &mut owned(node, work).body else {
                    unreachable!()
                };
                match edit {
                    Edit::Insert(slot) => {
                        entries.insert(position.unwrap_err(), (key.unwrap(), slot))
                    }
                    Edit::Move(slot) => entries[position.expect("the moved key exists")].1 = slot,
                    Edit::Remove => {
                        entries.remove(position.unwrap());
                    }
                }
                let split =
                    (entries.len() > FANOUT).then(|| Rc::new(Self::leaf(split_tail(entries))));
                return Change {
                    old,
                    changed: true,
                    split,
                };
            }
        };
        let at = key.map_or(0, |k| branch_child(children, &k));
        let mut detached;
        let shared = Rc::strong_count(node) > 1;
        let child = if shared {
            detached = children[at].1.clone();
            &mut detached
        } else {
            let Body::Branch(children) = &mut Rc::get_mut(node).unwrap().body else {
                unreachable!()
            };
            &mut children[at].1
        };
        let mut change = Self::edit(child, key, edit, work);
        if change.changed {
            let replacement = shared.then(|| child.clone());
            let Body::Branch(children) = &mut owned(node, work).body else {
                unreachable!()
            };
            if let Some(child) = replacement {
                children[at].1 = child;
            }
            if let Some(first) = children[at].1.first_entry_key_opt() {
                children[at].0 = first;
            } else {
                children.remove(at);
            }
            if let Some(right) = change.split.take() {
                children.insert(at + 1, (right.first_entry_key(), right));
            }
            change.split =
                (children.len() > FANOUT).then(|| Rc::new(Self::branch(split_tail(children))));
        }
        change
    }

    /// The wrapping sum of `row` over the keys, kept until a write.
    fn sum(&self, cached: bool, row: &mut dyn FnMut(&K) -> u64, work: &Work) -> u64 {
        if let Some(hash) = self.hash.get().filter(|_| cached) {
            return hash;
        }
        let sum = match &self.body {
            Body::Leaf(entries) => {
                work.add(Count::PagedHashes, 1);
                entries
                    .iter()
                    .fold(0u64, |sum, (key, _)| sum.wrapping_add(row(key)))
            }
            Body::Branch(children) => children.iter().fold(0u64, |sum, (_, c)| {
                sum.wrapping_add(c.sum(cached, row, work))
            }),
        };
        self.hash.set(Some(sum));
        sum
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Insert(u32),
    Move(u32),
    Remove,
}

struct Change<K: Copy + Ord> {
    old: Option<(K, u32)>,
    changed: bool,
    split: Option<Rc<Node<K>>>,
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
            root: Rc::new(Node::leaf(Vec::new())),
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
        while let Body::Branch(children) = &n.body {
            let Some((_, c)) = children.first() else {
                break;
            };
            (n, depth) = (c, depth + 1);
        }
        depth
    }

    /// A branch keeps the least key of each child, including its first.
    pub fn first_key(&self) -> Option<&K> {
        match &self.root.body {
            Body::Leaf(e) => e.first().map(|e| &e.0),
            Body::Branch(c) => c.first().map(|c| &c.0),
        }
    }
    pub fn get(&self, key: &K) -> Option<(&K, &u32)> {
        self.root.get(key, &self.work)
    }
    fn edit(&mut self, key: Option<K>, edit: Edit) -> Option<(K, u32)> {
        let change = Node::edit(&mut self.root, key, edit, &self.work);
        if change.changed {
            self.work.add(Count::RowsWritten, 1);
            match edit {
                Edit::Insert(_) => self.len += 1,
                Edit::Move(_) => (),
                Edit::Remove => self.len -= 1,
            }
            if let Some(right) = change.split {
                let left = (self.root.first_entry_key(), self.root.clone());
                self.root = Rc::new(Node::branch(vec![left, (right.first_entry_key(), right)]));
            } else if self.len == 0 {
                self.root = Rc::new(Node::leaf(Vec::new()));
            }
        }
        change.old
    }
    pub fn insert_if_absent(&mut self, key: K, slot: u32) -> Option<u32> {
        self.edit(Some(key), Edit::Insert(slot)).map(|(_, i)| i)
    }
    pub fn update_slot(&mut self, key: &K, slot: u32) {
        self.edit(Some(*key), Edit::Move(slot));
    }
    pub fn remove_entry(&mut self, key: &K) -> Option<(K, u32)> {
        self.edit(Some(*key), Edit::Remove)
    }
    pub fn pop_first(&mut self) -> Option<(K, u32)> {
        self.edit(None, Edit::Remove)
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
                if a.iter().chain(&b).all(|n| n.is_leaf()) {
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
        for n in a.iter().chain(&b) {
            if let Body::Leaf(entries) = &n.body {
                for (key, _) in entries {
                    f(key);
                }
            }
        }
    }
}

/// Whether a node is one of `others`, nodes in key order.
fn shared<K: Copy + Ord>(n: &Node<K>, others: &[&Node<K>]) -> bool {
    let first = |n: &Node<K>| n.first_entry_key_opt();
    let at = others.binary_search_by(|o| first(o).cmp(&first(n)));
    at.is_ok_and(|i| std::ptr::eq(others[i], n))
}

/// The nodes one level below each of `nodes`: a leaf's is itself.
fn descend<K: Copy + Ord>(nodes: Vec<&Node<K>>) -> Vec<&Node<K>> {
    let mut out = Vec::new();
    for n in nodes {
        match &n.body {
            Body::Leaf(_) => out.push(n),
            Body::Branch(children) => out.extend(children.iter().map(|(_, c)| &**c)),
        }
    }
    out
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
            let Body::Branch(children) = &n.body else {
                break;
            };
            let Some((_, c)) = children.get(at) else {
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
        if at < leaf.len() {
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
            if *at + 1 < n.len() {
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
        let Body::Leaf(entries) = &leaf.body else {
            unreachable!("a leaf holds slots")
        };
        let (key, slot) = &entries[at];
        self.path[top].1 = at + 1;
        #[cfg(debug_assertions)]
        let reseek = self.reseek;
        #[cfg(not(debug_assertions))]
        let reseek = false;
        match reseek && at + 1 == entries.len() {
            true => self.seek(Some(key), true),
            false => self.settle(),
        }
        Some((key, slot))
    }
}
