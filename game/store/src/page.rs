//! Pages: fixed runs of one component's rows, shared by reference (LLP 1183 D4, D5).
//!
//! A page is one allocation: eight presence words, then the rows. A [`Table`] is one
//! column's pages as a capture sees them. Copying a table takes a reference to each
//! page and copies none. The references are counted beside the pages, in the
//! [`Kind`], so a capture touches no page's memory.

use crate::component::Class;
use crate::work::{Count, Work};
use exact_game_data::{Data, DecodeError, Reader, Shape, Writer};
use std::alloc::{self, Layout};
use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The presence words at the head of a page: one bit a row, for up to 512 rows.
pub(crate) const HEAD: usize = 64;
/// How many unused pages a kind keeps for the next copy.
const POOL: usize = 1024;

/// The canonical encoding of one component, for a saved column.
struct Codec {
    encode: unsafe fn(*const u8, &mut Writer),
    decode: unsafe fn(&mut Reader, *mut u8) -> Result<(), DecodeError>,
    shape: fn() -> Shape,
}

/// One page of a table: where it is, and which count of references is its own.
#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub ptr: *mut u8,
    pub id: u32,
}

impl Slot {
    pub const NONE: Slot = Slot {
        ptr: std::ptr::null_mut(),
        id: 0,
    };
}

#[derive(Default)]
struct Slab {
    /// The number of tables holding each page, by the page's id.
    refs: Vec<u32>,
    /// Pages nothing holds, kept for the next allocation.
    pool: Vec<Slot>,
    /// Ids whose page was returned to the allocator.
    spare: Vec<u32>,
}

/// What a column stores: one component's layout, and the functions that copy, drop
/// and encode a row of it. It owns the reference counts and the pool of its pages.
///
/// A kind is made for one component type by a constructor that takes the type, and
/// nothing public changes it afterwards, so its layout and its functions are
/// always that type's.
pub struct Kind {
    id: u64,
    pub(crate) name: &'static str,
    class: Class,
    codec: Option<Codec>,
    pub(crate) type_id: TypeId,
    /// Rows a page: 64 or 512.
    pub(crate) rows: usize,
    pub(crate) size: usize,
    pub(crate) offset: usize,
    layout: Layout,
    drops: bool,
    copy_page: unsafe fn(&Kind, *mut u8, *mut u8),
    drop_row: unsafe fn(*mut u8),
    slab: RefCell<Slab>,
}

/// The layout and operations chosen together by a typed constructor.
struct RowKind {
    layout: Layout,
    type_id: TypeId,
    drops: bool,
    copy_page: unsafe fn(&Kind, *mut u8, *mut u8),
    drop_row: unsafe fn(*mut u8),
}

/// Copies a page into an empty one as bytes: its presence words and every
/// row, present or not. Only a `Copy` component is copied so.
///
/// # Safety
/// Invariants 2, 4 and 5: both are allocated pages of `kind`, whose typed
/// constructor requires `Copy`; `to` is held by the caller alone.
unsafe fn copy_bytes(kind: &Kind, from: *mut u8, to: *mut u8) {
    from.copy_to_nonoverlapping(to, kind.layout.size());
}

/// Clones each present row of a page of `C` into an empty one. A row's bit is set
/// after its clone, so the new page names exactly the rows it holds.
///
/// # Safety
/// Invariants 1, 2, 4 and 5: both are allocated pages of `kind`, whose component
/// is `C`; `to` is empty and held by the caller alone.
unsafe fn clone_rows<C: Clone>(kind: &Kind, from: *mut u8, to: *mut u8) {
    for row in kind.present(from) {
        let value = (*kind.row(from, row).cast::<C>()).clone();
        kind.row(to, row).cast::<C>().write(value);
        let word = &Kind::mask(to)[row / 64];
        word.set(word.get() | 1 << (row % 64));
    }
}

/// The offset of row 0 in a page of `C`.
#[inline]
pub(crate) const fn offset_of<C>() -> usize {
    HEAD.next_multiple_of(std::mem::align_of::<C>())
}

impl Kind {
    fn new<C: 'static>(
        identity: (u64, &'static str, usize),
        class: Class,
        codec: Option<Codec>,
        copy_page: unsafe fn(&Kind, *mut u8, *mut u8),
    ) -> Kind {
        // SAFETY (invariants 1 and 2): the caller passes an initialized row of C.
        unsafe fn drop_row<C>(row: *mut u8) {
            row.cast::<C>().drop_in_place();
        }
        Self::with_row(
            identity,
            class,
            codec,
            RowKind {
                layout: Layout::new::<C>(),
                type_id: TypeId::of::<C>(),
                drops: std::mem::needs_drop::<C>(),
                copy_page,
                drop_row: drop_row::<C>,
            },
        )
    }

    #[inline(never)]
    fn with_row(
        (id, name, rows): (u64, &'static str, usize),
        class: Class,
        codec: Option<Codec>,
        row: RowKind,
    ) -> Kind {
        assert!(
            rows == 64 || rows == 512,
            "a page holds 64 or 512 rows, not {rows}"
        );
        let (size, align) = (row.layout.size(), row.layout.align().max(8));
        let offset = HEAD.next_multiple_of(align);
        Kind {
            id,
            name,
            class,
            codec,
            type_id: row.type_id,
            rows,
            size,
            offset,
            layout: Layout::from_size_align(offset + rows * size, align).expect("a page's layout"),
            drops: row.drops,
            copy_page: row.copy_page,
            drop_row: row.drop_row,
            slab: RefCell::default(),
        }
    }

    fn codec<C: Data>() -> Option<Codec> {
        // SAFETY (both): the caller passes a pointer to a row of `C`: initialized
        // for `encode`, and writable and uninitialized for `decode`.
        unsafe fn encode<C: Data>(row: *const u8, w: &mut Writer) {
            (*row.cast::<C>()).encode(w);
        }
        unsafe fn decode<C: Data>(r: &mut Reader, row: *mut u8) -> Result<(), DecodeError> {
            row.cast::<C>().write(C::decode(r)?);
            Ok(())
        }
        Some(Codec {
            encode: encode::<C>,
            decode: decode::<C>,
            shape: C::shape,
        })
    }

    /// The kind of a saved component's column, with pages of `rows` rows. The
    /// component is `Copy`, so a page of it is copied as bytes.
    pub fn saved<C: Data + Copy + 'static>(id: u64, name: &'static str, rows: usize) -> Kind {
        let codec = Self::codec::<C>();
        Self::new::<C>((id, name, rows), Class::Saved, codec, copy_bytes)
    }

    /// As [`Kind::saved`], for a component that owns what it holds: a page of it is
    /// copied by cloning each row.
    pub fn saved_owned<C: Data + Clone + 'static>(
        id: u64,
        name: &'static str,
        rows: usize,
    ) -> Kind {
        let codec = Self::codec::<C>();
        Self::new::<C>((id, name, rows), Class::Saved, codec, clone_rows::<C>)
    }

    /// The kind of a derived component's column: no encoding. The component is
    /// `Copy`, so a page of it is copied as bytes.
    pub fn derived<C: Copy + 'static>(id: u64, name: &'static str, rows: usize) -> Kind {
        Self::new::<C>((id, name, rows), Class::Derived, None, copy_bytes)
    }

    /// As [`Kind::derived`], for a component that owns what it holds.
    pub fn derived_owned<C: Clone + 'static>(id: u64, name: &'static str, rows: usize) -> Kind {
        Self::new::<C>((id, name, rows), Class::Derived, None, clone_rows::<C>)
    }

    /// The component's id: what a save and a hash order columns by.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The component's declared name.
    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn class(&self) -> Class {
        self.class
    }

    /// The component's shape, for a save's header. `None` for a derived one.
    pub fn shape(&self) -> Option<Shape> {
        self.codec.as_ref().map(|codec| (codec.shape)())
    }

    /// The bytes of a page's rows: what a copy of one page copies.
    pub fn page_bytes(&self) -> u64 {
        (self.rows * self.size) as u64
    }

    /// The presence words of a page.
    ///
    /// # Safety
    /// `ptr` is a page of this kind that a table still holds.
    #[inline]
    pub(crate) unsafe fn mask<'a>(ptr: *mut u8) -> &'a [Cell<u64>; HEAD / 8] {
        // SAFETY: a page begins with `HEAD` bytes that are only ever read and
        // written as these cells; no `&mut` to them is formed.
        &*ptr.cast()
    }

    /// The address of a row.
    ///
    /// # Safety
    /// `ptr` is a page of this kind and `row` is less than `self.rows`.
    #[inline]
    pub(crate) unsafe fn row(&self, ptr: *mut u8, row: usize) -> *mut u8 {
        ptr.add(self.offset + row * self.size)
    }

    /// The rows present in a page, in order.
    ///
    /// # Safety
    /// `ptr` is a page of this kind that a table still holds.
    pub(crate) unsafe fn present(&self, ptr: *mut u8) -> impl Iterator<Item = usize> {
        let mask = Self::mask(ptr);
        (0..self.rows).filter(move |row| mask[row / 64].get() >> (row % 64) & 1 == 1)
    }

    /// How many rows a page holds.
    ///
    /// # Safety
    /// `ptr` is a page of this kind that a table still holds.
    pub(crate) unsafe fn present_count(&self, ptr: *mut u8) -> usize {
        Self::mask(ptr)
            .iter()
            .map(|word| word.get().count_ones() as usize)
            .sum()
    }

    /// Whether dropping a row does anything.
    pub(crate) fn drops(&self) -> bool {
        self.drops
    }

    /// Drops one row's value.
    ///
    /// # Safety
    /// `row` holds a value of this kind that nothing else reads, and its presence
    /// bit is already clear.
    pub(crate) unsafe fn drop_one(&self, row: *mut u8) {
        if self.drops {
            (self.drop_row)(row);
        }
    }

    /// A page with no rows, held once.
    pub(crate) fn alloc(&self, work: &Work) -> Slot {
        let mut slab = self.slab.borrow_mut();
        let slot = slab.pool.pop().unwrap_or_else(|| {
            work.add(Count::PagesAllocated, 1);
            // SAFETY: the layout has a nonzero size: it begins with `HEAD` bytes.
            let ptr = unsafe { alloc::alloc(self.layout) };
            if ptr.is_null() {
                alloc::handle_alloc_error(self.layout);
            }
            let id = slab.spare.pop().unwrap_or_else(|| {
                slab.refs.push(0);
                slab.refs.len() as u32 - 1
            });
            Slot { ptr, id }
        });
        slab.refs[slot.id as usize] = 1;
        // SAFETY: the page is `layout` bytes and nothing else refers to it.
        unsafe { slot.ptr.write_bytes(0, HEAD) };
        slot
    }

    /// Takes one more reference to each page of a table.
    fn retain(&self, slots: &[Cell<Slot>]) {
        let mut slab = self.slab.borrow_mut();
        for slot in slots
            .iter()
            .map(Cell::get)
            .filter(|slot| !slot.ptr.is_null())
        {
            slab.refs[slot.id as usize] += 1;
        }
    }

    /// Gives up one reference to a page. The last one drops its rows and returns
    /// the page to the pool. The count falls before a row is dropped, so a `Drop`
    /// that panics leaves it exact: the page is then in no table and not in the
    /// pool, and the rows it still holds are leaked with it.
    pub(crate) fn release(&self, slot: Slot) {
        if slot.ptr.is_null() {
            return;
        }
        {
            let mut slab = self.slab.borrow_mut();
            let refs = &mut slab.refs[slot.id as usize];
            *refs -= 1;
            if *refs > 0 {
                return;
            }
        }
        if self.drops {
            // SAFETY: that was the last reference, so the page is this call's
            // alone, and its mask names exactly its initialized rows. Nothing
            // reads the mask again before `alloc` clears it.
            unsafe {
                for row in self.present(slot.ptr) {
                    (self.drop_row)(self.row(slot.ptr, row));
                }
            }
        }
        let mut slab = self.slab.borrow_mut();
        if slab.pool.len() < POOL {
            slab.pool.push(slot);
        } else {
            // SAFETY: the page was allocated with this layout, and nothing holds it.
            unsafe { alloc::dealloc(slot.ptr, self.layout) };
            slab.spare.push(slot.id);
        }
    }

    /// Whether another table holds this page too.
    #[inline]
    pub(crate) fn shared(&self, id: u32) -> bool {
        self.slab.borrow().refs[id as usize] > 1
    }

    /// A new page with the same rows: as bytes for a `Copy` component, and row by
    /// row otherwise. A `Clone` that panics leaks the new page, which no table
    /// holds, with the rows cloned into it.
    ///
    /// # Safety
    /// `from` is a page of this kind that a table still holds.
    pub(crate) unsafe fn copy(&self, from: Slot, work: &Work) -> Slot {
        let to = self.alloc(work);
        // SAFETY: both pages are `layout` bytes and distinct, the new one is empty
        // and this call's alone, and `copy_page` was made for this kind's component.
        (self.copy_page)(self, from.ptr, to.ptr);
        to
    }

    /// Appends the canonical encoding of one row.
    ///
    /// # Safety
    /// `ptr` is a page of this kind that a table still holds, `row` is present in
    /// it, and no row of it is being written.
    pub(crate) unsafe fn encode_row(&self, ptr: *mut u8, row: usize, w: &mut Writer) {
        let codec = self.codec.as_ref().expect("a saved column");
        (codec.encode)(self.row(ptr, row), w);
    }

    /// Reads one row into a page and makes it present. The bit is set after the
    /// row is, so a page refused part-way drops what it holds and no more.
    ///
    /// # Safety
    /// `ptr` is a page of this kind that only the caller's table holds, and `row`
    /// is absent from it.
    pub(crate) unsafe fn decode_row(
        &self,
        ptr: *mut u8,
        row: usize,
        r: &mut Reader,
    ) -> Result<(), DecodeError> {
        let codec = self.codec.as_ref().expect("a saved column");
        (codec.decode)(r, self.row(ptr, row))?;
        let word = &Self::mask(ptr)[row / 64];
        word.set(word.get() | 1 << (row % 64));
        Ok(())
    }
}

/// Picks a component's kind by whether the component is `Copy`, for `components!`.
/// With [`RowsOwned`] in scope, `Rows::<C>::new().saved(..)` is [`Kind::saved`] when
/// `C: Copy`, because an inherent method is found before a trait's, and
/// [`Kind::saved_owned`] otherwise.
pub struct Rows<C>(std::marker::PhantomData<C>);

impl<C> Rows<C> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Rows(std::marker::PhantomData)
    }
}

impl<C: Copy + 'static> Rows<C> {
    pub fn saved(&self, id: u64, name: &'static str, rows: usize) -> Kind
    where
        C: Data,
    {
        Kind::saved::<C>(id, name, rows)
    }

    pub fn derived(&self, id: u64, name: &'static str, rows: usize) -> Kind {
        Kind::derived::<C>(id, name, rows)
    }
}

/// The kinds of a component that is not `Copy` ([`Rows`]).
pub trait RowsOwned<C> {
    fn saved(&self, id: u64, name: &'static str, rows: usize) -> Kind
    where
        C: Data;
    fn derived(&self, id: u64, name: &'static str, rows: usize) -> Kind;
}

impl<C: Clone + 'static> RowsOwned<C> for Rows<C> {
    fn saved(&self, id: u64, name: &'static str, rows: usize) -> Kind
    where
        C: Data,
    {
        Kind::saved_owned::<C>(id, name, rows)
    }

    fn derived(&self, id: u64, name: &'static str, rows: usize) -> Kind {
        Kind::derived_owned::<C>(id, name, rows)
    }
}

impl Drop for Kind {
    fn drop(&mut self) {
        for slot in self.slab.get_mut().pool.drain(..) {
            // SAFETY: a pooled page was allocated with this layout and holds no rows.
            unsafe { alloc::dealloc(slot.ptr, self.layout) };
        }
    }
}

/// One column's pages, as a capture holds them: a reference to each.
pub struct Table {
    pub(crate) kind: Rc<Kind>,
    pub(crate) slots: Vec<Cell<Slot>>,
}

impl Table {
    pub(crate) fn new(kind: Rc<Kind>) -> Table {
        Table {
            kind,
            slots: Vec::new(),
        }
    }

    /// The page at an index, or `NONE`.
    #[inline]
    pub(crate) fn slot(&self, page: usize) -> Slot {
        self.slots.get(page).map_or(Slot::NONE, Cell::get)
    }

    /// Whether the row is present.
    pub(crate) fn has(&self, index: u32) -> bool {
        let (page, row) = (
            index as usize / self.kind.rows,
            index as usize % self.kind.rows,
        );
        let ptr = self.slot(page).ptr;
        // SAFETY: a non-null slot is a page this table holds.
        !ptr.is_null() && unsafe { Kind::mask(ptr)[row / 64].get() } >> (row % 64) & 1 == 1
    }

    /// How many rows are present.
    pub(crate) fn len(&self) -> usize {
        let pages = self.slots.iter().map(|slot| slot.get().ptr);
        // SAFETY: a non-null slot is a page this table holds.
        let count = |page| unsafe { self.kind.present_count(page) };
        pages.filter(|page| !page.is_null()).map(count).sum()
    }

    /// Reads what [`crate::Column::encode`] wrote into a new table that no store
    /// holds yet. Every run is checked before any row is read: runs are in order,
    /// do not overlap, end at or before `len`, and, given `within`, name only rows
    /// that table has (the refusal says `within`'s words). Given `each` (the bytes a
    /// row is written in), the bytes left hold a row for every index below `len`, so
    /// the pages made are bounded by the bytes read. A table refused part-way is
    /// dropped with the rows it read.
    pub(crate) fn decode(
        kind: &Rc<Kind>,
        r: &mut Reader,
        len: u32,
        within: Option<(&Table, &'static str)>,
        each: Option<usize>,
        work: &Work,
    ) -> Result<Table, DecodeError> {
        let invalid = |at, what| Err(DecodeError::Invalid { at, what });
        let run_count = r.count()?;
        // Each run header consumes 8 bytes on the wire; refuse oversized counts before allocation.
        if (run_count as u64).saturating_mul(8) > r.rest().len() as u64 {
            return invalid(r.position(), "run count exceeds remaining input bytes");
        }
        let (mut runs, mut next, mut total_rows) = (Vec::with_capacity(run_count), 0u32, 0u64);
        for _ in 0..run_count {
            let at = r.position();
            let (start, rows) = (r.u32()?, r.u32()?);
            let end = start.checked_add(rows).filter(|end| *end <= len);
            let Some(end) = end.filter(|_| rows > 0 && start >= next) else {
                return invalid(at, "runs of rows in order, within the entities ever made");
            };
            let all = |of: &Table| (start..end).all(|index| of.has(index));
            if let Some((_, what)) = within.filter(|(of, _)| !all(of)) {
                return invalid(at, what);
            }
            total_rows = total_rows.saturating_add(u64::from(rows));
            runs.push((start, end));
            next = end;
        }
        if each.is_some_and(|each| (len as usize).saturating_mul(each) > r.rest().len()) {
            return invalid(r.position(), "a generation for every entity ever made");
        }
        // Pre-compute exact touched pages and combined slot + page allocation bytes
        // BEFORE any allocation on BOTH `within.is_none()` and `within.is_some()` paths (LLP 1193 D3.3).
        let mut max_pages = 0usize;
        if next > 0 {
            const MAX_TABLE_ALLOC_BYTES: usize = 16 * 1024 * 1024;
            let remaining = r.rest().len();
            if kind.size > 0 && total_rows > remaining as u64 {
                return invalid(
                    r.position(),
                    "table row count exceeds remaining input bytes",
                );
            }
            let mut touched_pages = 0usize;
            let mut last_page: Option<usize> = None;
            for &(start, end) in &runs {
                let first_p = start as usize / kind.rows;
                let last_p = (end - 1) as usize / kind.rows;
                let overlap = usize::from(last_page == Some(first_p));
                touched_pages = touched_pages.saturating_add(last_p - first_p + 1 - overlap);
                last_page = Some(last_p);
            }
            max_pages = ((next - 1) as usize / kind.rows).saturating_add(1);
            let slot_bytes = max_pages.saturating_mul(std::mem::size_of::<Cell<Slot>>());
            let page_bytes = touched_pages.saturating_mul(kind.layout.size());
            let total_alloc = slot_bytes.saturating_add(page_bytes);
            // Include this table's already-consumed run headers and, when every row was
            // validated against an already-decoded table (`within`), the allocator wire
            // bytes that backed those slots; zero-sized tables such as `alive` and marker
            // components leave `remaining == 0` after their run headers.
            let run_bytes = runs.len().saturating_mul(8);
            let within_backed = within.map_or(0, |(of, _)| {
                if of.slots.is_empty() {
                    0
                } else {
                    (of.slots.len() - 1)
                        .saturating_mul(of.kind.rows)
                        .saturating_add(1)
                        .saturating_mul(4)
                }
            });
            let budget_bytes = remaining
                .saturating_add(run_bytes)
                .saturating_add(within_backed);
            let alloc_cap = budget_bytes.saturating_mul(64).min(MAX_TABLE_ALLOC_BYTES);
            // Enforce the combined (slot_bytes + page_bytes) budget against `alloc_cap`
            // for every multi-page table; a single-page table checks `slot_bytes` against
            // its own 4-slot grace separately from the 1-page grace so a sparse high page
            // index cannot hide behind a wide page layout.
            let fits_budget = if touched_pages <= 1 {
                let slot_cap = alloc_cap.max(std::mem::size_of::<Cell<Slot>>() * 4);
                let page_cap = alloc_cap.max(kind.layout.size());
                slot_bytes <= slot_cap && page_bytes <= page_cap
            } else {
                total_alloc <= alloc_cap
            };
            if !fits_budget || total_alloc > MAX_TABLE_ALLOC_BYTES {
                return invalid(
                    r.position(),
                    "table allocation exceeds remaining input budget",
                );
            }
        }
        let mut table = Table::new(kind.clone());
        // Reserve the validated final slot capacity once so Vec growth never overshoots.
        table.slots.reserve_exact(max_pages);
        for index in runs.into_iter().flat_map(|(start, end)| start..end) {
            let (page, row) = (index as usize / kind.rows, index as usize % kind.rows);
            if table.slot(page).ptr.is_null() {
                let pages = table.slots.len().max(page + 1);
                table.slots.resize(pages, Cell::new(Slot::NONE));
                table.slots[page].set(kind.alloc(work));
            }
            // SAFETY: the page is this table's alone, and the runs name each row
            // once, so the row is absent.
            unsafe { kind.decode_row(table.slot(page).ptr, row, r)? };
        }
        Ok(table)
    }
}

impl Clone for Table {
    fn clone(&self) -> Table {
        self.kind.retain(&self.slots);
        Table {
            kind: self.kind.clone(),
            slots: self.slots.clone(),
        }
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        let slots = self.slots.iter();
        slots.for_each(|slot| self.kind.release(slot.get()));
    }
}
