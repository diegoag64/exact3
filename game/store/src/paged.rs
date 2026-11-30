//! Persistent directories over the column allocator's pooled pages (LLP 1183 D4).
use crate::page::{Kind, Table};
use crate::{Count, Work};
use exact_game_data::{Data, DecodeError, Hasher, Reader, SavedField, Shape, Writer};
use std::cell::Cell;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

struct Node {
    work: Work,
    table: Option<Table>,
    children: Vec<Rc<Node>>,
    #[cfg(debug_assertions)]
    marks: Vec<u64>,
    hash: Cell<Option<u64>>,
}
impl Clone for Node {
    fn clone(&self) -> Self {
        self.work.add(Count::PagedSpine, self.children.len() as u64);
        Self {
            work: self.work.clone(),
            table: self.table.clone(),
            children: self.children.clone(),
            #[cfg(debug_assertions)]
            marks: self.marks.clone(),
            hash: self.hash.clone(),
        }
    }
}
impl Drop for Node {
    fn drop(&mut self) {
        self.work.add(Count::PagedRetired, 1);
    }
}
impl Node {
    fn branch(children: Vec<Rc<Node>>, work: &Work) -> Self {
        Self {
            work: work.clone(),
            table: None,
            children,
            #[cfg(debug_assertions)]
            marks: Vec::new(),
            hash: Cell::new(None),
        }
    }
    fn leaf(kind: &Rc<Kind>, work: &Work) -> Self {
        let mut table = Table::new(kind.clone());
        table.slots.push(Cell::new(kind.alloc(work)));
        let mut node = Self::branch(Vec::new(), work);
        node.table = Some(table);
        #[cfg(debug_assertions)]
        {
            node.marks = vec![0; kind.rows];
        }
        node
    }
    fn sum(
        &self,
        base: u32,
        shift: u32,
        indexed: bool,
        cached: bool,
        work: &Work,
        w: &mut Writer,
    ) -> u64 {
        if let Some(hash) = self.hash.get().filter(|_| cached) {
            return hash;
        }
        let mut sum = 0u64;
        if let Some(table) = &self.table {
            work.add(Count::PagedHashes, 1);
            // SAFETY: this table owns its page, and hashing borrows the vector immutably.
            for row in unsafe { table.kind.present(table.slot(0).ptr) } {
                w.clear();
                if indexed {
                    w.u32(base + row as u32);
                }
                // SAFETY: presence names initialized rows of the table's kind.
                unsafe { table.kind.encode_row(table.slot(0).ptr, row, w) };
                let mut hash = Hasher::new();
                hash.bytes(w.as_bytes());
                work.add(Count::BytesHashed, w.as_bytes().len() as u64);
                sum = sum.wrapping_add(hash.finish());
            }
        } else {
            for (i, child) in self.children.iter().enumerate() {
                work.add(Count::PagedSpine, 1);
                sum = sum.wrapping_add(child.sum(
                    base + ((i as u32) << shift),
                    shift.saturating_sub(5),
                    indexed,
                    cached,
                    work,
                    w,
                ));
            }
        }
        self.hash.set(Some(sum));
        sum
    }
}

/// A plain-data vector whose clones share pooled pages and a persistent directory.
/// Equality and changes compare canonical row encodings, so NaNs compare with their saved value.
/// Shared subtrees cost one probe; unshared equal vectors compare every row once.
/// Lengths above `u32::MAX` are refused; indexes and saved lengths are architecture independent.
#[derive(Clone)]
pub struct PagedVec<T: Data + Copy + 'static> {
    root: Rc<Node>,
    kind: Rc<Kind>,
    #[cfg(debug_assertions)]
    serial: Rc<Cell<u64>>,
    len: u32,
    levels: u32,
    indexed: bool,
    work: Work,
    #[cfg(debug_assertions)]
    fault: Option<PagedFault>,
    marker: PhantomData<T>,
}
/// Deliberately excessive work for the paged acceptance checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagedFault {
    CopyAll,
    HashAll,
    KeepHash,
    ScanGrowth,
    WalkAll,
    SkipCopy,
    IdentityEq,
    MarkChanges,
}
impl<T: Data + Copy + 'static> PartialEq for PagedVec<T> {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(debug_assertions)]
        if self.fault == Some(PagedFault::IdentityEq) {
            return self.len == other.len && Rc::ptr_eq(&self.root, &other.root);
        }
        if self.len != other.len {
            return false;
        }
        if self.indexed == other.indexed
            && matches!((self.root.hash.get(), other.root.hash.get()), (Some(a), Some(b)) if a != b)
        {
            self.work.add(Count::MarkPagesProbed, 1);
            return false;
        }
        self.first_difference(other).is_none()
    }
}
impl<T: Data + Copy + 'static> Default for PagedVec<T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T: Data + Copy + 'static> PagedVec<T> {
    pub fn new() -> Self {
        let rows = if std::mem::size_of::<T>() > 128 {
            64
        } else {
            512
        };
        let kind = Rc::new(Kind::saved::<T>(0, "paged", rows));
        let work = Work::default();
        Self {
            root: Rc::new(Node::leaf(&kind, &work)),
            kind,
            work,
            #[cfg(debug_assertions)]
            serial: Rc::new(Cell::new(0)),
            len: 0,
            levels: 0,
            indexed: true,
            marker: PhantomData,
            #[cfg(debug_assertions)]
            fault: None,
        }
    }
    /// Storage for keyed rows: the row's encoding supplies its identity to the hash.
    #[doc(hidden)]
    pub fn keyed() -> Self {
        Self {
            indexed: false,
            ..Self::new()
        }
    }
    pub fn len(&self) -> u32 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    fn shift(&self) -> u32 {
        self.kind.rows.trailing_zeros()
    }
    fn leaf(&self, index: u32) -> &Node {
        self.work.add(Count::MarkPagesProbed, 1);
        let mut node = &*self.root;
        for level in (0..self.levels).rev() {
            self.work.add(Count::MarkPagesProbed, 1);
            node = &node.children[((index >> (self.shift() + level * 5)) & 31) as usize];
        }
        node
    }
    fn leaf_mut(&mut self, index: u32) -> &mut Node {
        #[cfg(debug_assertions)]
        let clear = self.fault != Some(PagedFault::KeepHash);
        #[cfg(not(debug_assertions))]
        let clear = true;
        let shift = self.shift();
        let mut node = Rc::make_mut(&mut self.root);
        if clear {
            node.hash.set(None);
        }
        for level in (0..self.levels).rev() {
            let at = ((index >> (shift + level * 5)) & 31) as usize;
            if at == node.children.len() {
                let child = if level == 0 {
                    Node::leaf(&self.kind, &self.work)
                } else {
                    Node::branch(Vec::new(), &self.work)
                };
                node.children.push(Rc::new(child));
            }
            self.work.add(Count::PagedSpine, 1);
            node = Rc::make_mut(&mut node.children[at]);
            if clear {
                node.hash.set(None);
            }
        }
        node
    }
    fn prepare(&mut self, index: u32) -> (*mut T, &mut Node) {
        let row = index as usize % self.kind.rows;
        #[cfg(debug_assertions)]
        let serial = {
            let serial = self
                .serial
                .get()
                .checked_add(1)
                .expect("paged revision exhausted");
            self.serial.set(serial);
            serial
        };
        #[cfg(debug_assertions)]
        let skip = self.fault == Some(PagedFault::SkipCopy);
        #[cfg(not(debug_assertions))]
        let skip = false;
        self.work.add(Count::RowsWritten, 1);
        let leaf = self.leaf_mut(index);
        #[cfg(debug_assertions)]
        {
            leaf.marks[row] = serial;
        }
        let table = leaf.table.as_mut().expect("a leaf holds a page");
        let mut slot = table.slot(0);
        if !skip && table.kind.shared(slot.id) {
            // SAFETY: the old table holds the source; the new page is exclusively owned.
            let copied = unsafe { table.kind.copy(slot, &leaf.work) };
            table.slots[0].set(copied);
            table.kind.release(slot);
            slot = copied;
            leaf.work.add(Count::PagesCopied, 1);
            leaf.work.add(Count::BytesCopied, table.kind.page_bytes());
        }
        // SAFETY: row is within the page; the caller initializes or accesses it under &mut self.
        let ptr = unsafe { table.kind.row(slot.ptr, row).cast() };
        (ptr, leaf)
    }
    pub fn get(&self, index: u32) -> Option<&T> {
        if index >= self.len {
            return None;
        }
        let table = self.leaf(index).table.as_ref().unwrap();
        let row = index as usize % self.kind.rows;
        if !table.has(row as u32) {
            return None;
        }
        // SAFETY: T made this kind, the row is present, and a write requires an exclusive vector borrow and an owned page.
        Some(unsafe { &*table.kind.row(table.slot(0).ptr, row).cast::<T>() })
    }
    pub fn get_mut(&mut self, index: u32) -> Option<PagedMut<'_, T>> {
        self.get(index)?;
        Some(PagedMut {
            values: self,
            index,
        })
    }
    pub fn push(&mut self, value: T) {
        let next = self
            .len
            .checked_add(1)
            .expect("paged length exhausted; split the resource");
        if u64::from(self.len) == (self.kind.rows as u64) << (self.levels * 5) {
            self.root = Rc::new(Node::branch(vec![self.root.clone()], &self.work));
            self.levels += 1;
        }
        let index = self.len;
        let row = index as usize % self.kind.rows;
        let (ptr, leaf) = self.prepare(index);
        let table = leaf.table.as_ref().unwrap();
        // SAFETY: prepare owns the page and the appended row is absent; Copy has no destructor.
        unsafe {
            ptr.write(value);
            let mask = &Kind::mask(table.slot(0).ptr)[row / 64];
            mask.set(mask.get() | (1 << (row % 64)));
        }
        self.len = next;
    }
    /// Removes an indexed row for a keyed container; it does not shift later indexes.
    #[doc(hidden)]
    pub fn erase(&mut self, index: u32) {
        if self.get(index).is_none() {
            return;
        }
        let row = index as usize % self.kind.rows;
        let (_, leaf) = self.prepare(index);
        let table = leaf.table.as_ref().unwrap();
        // SAFETY: the page is owned and the row is Copy, so clearing presence drops no resource.
        unsafe {
            let mask = &Kind::mask(table.slot(0).ptr)[row / 64];
            mask.set(mask.get() & !(1 << (row % 64)));
        }
    }
    /// Removes a dense row, moving the last into its slot and retiring empty tail pages.
    pub fn swap_remove(&mut self, index: u32) -> Option<T> {
        self.swap_remove_pair(index).map(|(removed, _)| removed)
    }
    /// Also returns the moved row so a keyed caller can update its directory.
    #[doc(hidden)]
    pub fn swap_remove_pair(&mut self, index: u32) -> Option<(T, Option<T>)> {
        if index >= self.len {
            return None;
        }
        let last = self.len - 1;
        let rows = self.kind.rows as u32;
        let (dst_row, tail_row) = (index % rows, last % rows);
        let (dst, leaf) = self.prepare(index);
        let table = leaf.table.as_ref().unwrap();
        if !table.has(dst_row) {
            return None;
        }
        let tail_table = if index / rows == last / rows {
            #[cfg(debug_assertions)]
            {
                leaf.marks[tail_row as usize] = leaf.marks[dst_row as usize];
            }
            table
        } else {
            self.prepare(last).1.table.as_ref().unwrap()
        };
        assert!(
            tail_table.has(tail_row),
            "dense removal requires a present tail"
        );
        let page = tail_table.slot(0).ptr;
        // SAFETY: both rows have presence bits. Each page is exclusively owned.
        // Preparing a different leaf cannot move the destination's pooled allocation.
        // Both reads precede either write, including when the two rows coincide.
        let (value, moved) = unsafe {
            let value = dst.read();
            let moved = (index != last).then(|| {
                let tail = tail_table
                    .kind
                    .row(page, tail_row as usize)
                    .cast::<T>()
                    .read();
                dst.write(tail);
                tail
            });
            let mask = &Kind::mask(page)[tail_row as usize / 64];
            mask.set(mask.get() & !(1 << (tail_row % 64)));
            (value, moved)
        };
        self.len = last;
        if last > 0 && (last as usize).is_multiple_of(self.kind.rows) {
            fn trim(node: &mut Rc<Node>, page: u32, levels: u32) {
                let node = Rc::make_mut(node);
                let at = ((page >> ((levels - 1) * 5)) & 31) as usize;
                if levels == 1 {
                    node.children.pop();
                } else {
                    trim(&mut node.children[at], page, levels - 1);
                    if node.children[at].children.is_empty() {
                        node.children.pop();
                    }
                }
            }
            trim(&mut self.root, last / self.kind.rows as u32, self.levels);
            while self.levels > 0 && self.root.children.len() == 1 {
                self.root = self.root.children[0].clone();
                self.levels -= 1;
            }
        }
        Some((value, moved))
    }
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        (0..self.len).filter_map(|i| self.get(i))
    }
    /// The sum of cached canonical row hashes, independent of the directory's shape.
    pub fn digest(&self, cached: bool) -> u64 {
        #[cfg(debug_assertions)]
        let cached = cached && self.fault != Some(PagedFault::HashAll);
        self.root.sum(
            0,
            self.shift() + self.levels.saturating_sub(1) * 5,
            self.indexed,
            cached,
            &self.work,
            &mut Writer::new(),
        )
    }
    /// Visits exactly the differing or missing indexes, in ascending order, from canonical contents.
    /// Sharing skips retained subtrees; equal cached hashes never skip a comparison.
    pub fn changes(&self, before: &Self, visit: impl FnMut(u32)) {
        self.visit(before, true, visit);
    }
    fn visit(&self, before: &Self, _marks: bool, mut visit: impl FnMut(u32)) {
        struct Walk<'a> {
            work: &'a Work,
            visit: &'a mut dyn FnMut(u32),
            bytes: [Writer; 2],
            scan: bool,
            #[cfg(debug_assertions)]
            marks: bool,
            len: u32,
        }
        impl Walk<'_> {
            fn walk(&mut self, a: Option<&Rc<Node>>, b: Option<&Rc<Node>>, base: u32, shift: u32) {
                self.work.add(Count::MarkPagesProbed, 1);
                if !self.scan && matches!((a, b), (Some(a), Some(b)) if Rc::ptr_eq(a,b)) {
                    return;
                }
                let n = a.or(b).unwrap();
                if let Some(table) = &n.table {
                    for i in 0..table.kind.rows.min((self.len - base) as usize) {
                        self.work.add(Count::RowMarksProbed, 1);
                        #[cfg(debug_assertions)]
                        if self.marks {
                            if a.map_or(0, |n| n.marks[i]) != b.map_or(0, |n| n.marks[i]) {
                                (self.visit)(base + i as u32);
                            }
                            continue;
                        }
                        let mut present = [false; 2];
                        for (side, node) in [a, b].into_iter().enumerate() {
                            let w = &mut self.bytes[side];
                            w.clear();
                            if let Some(table) = node
                                .and_then(|n| n.table.as_ref())
                                .filter(|t| t.has(i as u32))
                            {
                                present[side] = true;
                                // SAFETY: both immutable nodes retain their pages, and presence names an initialized row of the table's kind.
                                unsafe { table.kind.encode_row(table.slot(0).ptr, i, w) };
                            }
                        }
                        if present[0] != present[1]
                            || self.bytes[0].as_bytes() != self.bytes[1].as_bytes()
                        {
                            (self.visit)(base + i as u32);
                        }
                    }
                } else {
                    for i in 0..a
                        .map_or(0, |n| n.children.len())
                        .max(b.map_or(0, |n| n.children.len()))
                    {
                        self.walk(
                            a.and_then(|n| n.children.get(i)),
                            b.and_then(|n| n.children.get(i)),
                            base + ((i as u32) << shift),
                            shift.saturating_sub(5),
                        );
                    }
                }
            }
        }
        #[cfg(debug_assertions)]
        let marks = _marks && self.fault == Some(PagedFault::MarkChanges);
        #[cfg(debug_assertions)]
        if (self.fault == Some(PagedFault::ScanGrowth) && self.levels != before.levels)
            || (marks && !Rc::ptr_eq(&self.serial, &before.serial))
        {
            for i in 0..self.len.max(before.len) {
                visit(i);
            }
            return;
        }
        let levels = self.levels.max(before.levels);
        let raise = |mut root: Rc<Node>, from| {
            for _ in from..levels {
                self.work.add(Count::PagedSpine, 1);
                root = Rc::new(Node::branch(vec![root], &self.work));
            }
            root
        };
        let a = raise(self.root.clone(), self.levels);
        let b = raise(before.root.clone(), before.levels);
        let mut walk = Walk {
            work: &self.work,
            visit: &mut visit,
            bytes: [Writer::new(), Writer::new()],
            scan: self.full_walk(),
            #[cfg(debug_assertions)]
            marks,
            len: self.len.max(before.len),
        };
        walk.walk(
            Some(&a),
            Some(&b),
            0,
            self.shift() + levels.saturating_sub(1) * 5,
        );
    }
    fn full_walk(&self) -> bool {
        #[cfg(debug_assertions)]
        {
            self.fault == Some(PagedFault::WalkAll)
        }
        #[cfg(not(debug_assertions))]
        false
    }
    /// Visits physical indexes with differing canonical contents, skipping shared subtrees.
    pub fn differing_rows(&self, other: &Self, visit: impl FnMut(u32)) {
        self.visit(other, false, visit);
    }
    /// The first index whose canonical contents differ, including a missing element after an equal prefix.
    pub fn first_difference(&self, other: &Self) -> Option<u32> {
        let mut first = None;
        self.differing_rows(other, |i| {
            first.get_or_insert(i);
        });
        first
    }
    #[cfg(debug_assertions)]
    pub fn work(&self) -> Work {
        self.work.clone()
    }
    #[cfg(debug_assertions)]
    pub fn inject(&mut self, fault: PagedFault) {
        assert!(
            fault != PagedFault::SkipCopy,
            "use inject_unsound for a sharing fault"
        );
        self.fault = Some(fault);
    }
    /// Disables page isolation for the sharing acceptance check.
    /// # Safety
    /// While SkipCopy is set, hold no reference into any shared page being written.
    #[cfg(debug_assertions)]
    pub unsafe fn inject_unsound(&mut self, fault: PagedFault) {
        self.fault = Some(fault);
    }
}
/// A writer that leaves marks and page sharing untouched until mutably dereferenced.
pub struct PagedMut<'a, T: Data + Copy + 'static> {
    values: &'a mut PagedVec<T>,
    index: u32,
}
impl<T: Data + Copy + 'static> Deref for PagedMut<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.values.get(self.index).unwrap()
    }
}
impl<T: Data + Copy + 'static> DerefMut for PagedMut<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        #[cfg(debug_assertions)]
        if self.values.fault == Some(PagedFault::CopyAll) {
            for i in (0..self.values.len).step_by(self.values.kind.rows) {
                self.values.prepare(i);
            }
        }
        // SAFETY: the guard exclusively borrows its vector, prepare makes its page owned, and get_mut checked presence.
        unsafe { &mut *self.values.prepare(self.index).0 }
    }
}
impl<T: Data + Copy + 'static> FromIterator<T> for PagedVec<T> {
    fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
        let mut out = Self::new();
        for value in values {
            out.push(value);
        }
        out
    }
}
impl<T: Data + Copy + 'static> Data for PagedVec<T> {
    fn encode(&self, w: &mut Writer) {
        w.u32(self.len);
        for i in 0..self.len {
            self.work.add(Count::RowsEncoded, 1);
            self.get(i)
                .expect("save dense vectors; encode keyed rows through their map")
                .encode(w);
        }
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        let n = r.count()?;
        let mut out = Self::new();
        for _ in 0..n {
            let at = r.position();
            let item = T::decode(r)?;
            if r.position() == at {
                return Err(DecodeError::Invalid {
                    at,
                    what: "a growing list whose items encode to at least one byte",
                });
            }
            out.push(item);
        }
        Ok(out)
    }
    fn shape() -> Shape {
        let item = T::shape();
        debug_assert!(
            item.least() > 0,
            "a growing list's item must encode to at least one byte; fix: keep the count as a number, or use `Seq<T, N>`"
        );
        Shape::Seq(Box::new(item), exact_game_data::Cap::NONE)
    }
}
impl<T: Data + Copy + 'static> SavedField for PagedVec<T> {
    const INLINE: bool = false;
}

#[path = "paged_cursor.rs"]
mod cursor;
pub use cursor::PagedPage;
