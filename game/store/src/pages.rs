//! A column's pages, read whole: for a consumer that copies runs of rows, and for
//! a loop written by hand over the pages a query would walk.

use crate::column::{Column, Reading};
use crate::component::Stored;
use crate::page::{offset_of, Kind, HEAD};
use std::cell::Cell;
use std::marker::PhantomData;
use std::mem::MaybeUninit;

/// One column held for reading, as a query's term holds it: while it lives, no row
/// of the column can be written through the store.
pub struct Pages<'w, C> {
    reading: Reading<'w>,
    _rows: PhantomData<&'w C>,
}

impl<'w, C: Stored> Pages<'w, C> {
    /// `column` holds `C`.
    pub(crate) fn new(reading: Reading<'w>) -> Self {
        Pages {
            reading,
            _rows: PhantomData,
        }
    }

    fn column(&self) -> &Column {
        self.reading.column()
    }

    /// How many rows a page holds.
    pub fn rows(&self) -> usize {
        self.column().kind().rows
    }

    /// How many page slots the column has. The page of entity `i` is `i / rows()`.
    pub fn len(&self) -> usize {
        self.column().pages()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Changed pages, their marked row bits, and whether the floor answers every
    /// row. A floor reads no row mark; absent marked rows are removals.
    pub fn changed(
        &self,
        since: crate::Revision,
    ) -> impl Iterator<Item = (usize, [u64; 8], bool)> + '_ {
        self.column().marked_words(since.0)
    }

    /// The row at an entity index, or `None` when the column has no row there.
    pub fn get(&self, index: u32) -> Option<&C> {
        let index = index as usize;
        self.page(index / self.rows())?.get(index % self.rows())
    }

    /// The page at a slot, or `None` when the column has no page there.
    pub fn page(&self, page: usize) -> Option<Page<'_, C>> {
        let ptr = self.column().page(page);
        // SAFETY: a non-null slot is a page of `rows()` rows of `C`, each initialized
        // or not, which the column's table holds while this hold is live; the hold
        // keeps every writer away, so the rows do not change under the slice.
        (!ptr.is_null()).then(|| unsafe {
            Page {
                #[cfg(debug_assertions)]
                work: self.column().work(),
                #[cfg(debug_assertions)]
                skip: self.column().work().fault(crate::Fault::PageRunsSkipFirst),
                mask: Kind::mask(ptr),
                rows: std::slice::from_raw_parts(ptr.add(offset_of::<C>()).cast(), self.rows()),
            }
        })
    }
}

/// One page of a column: its rows in index order, and which of them are present.
pub struct Page<'p, C> {
    #[cfg(debug_assertions)]
    work: &'p crate::Work,
    #[cfg(debug_assertions)]
    skip: bool,
    mask: &'p [Cell<u64>; HEAD / 8],
    rows: &'p [MaybeUninit<C>],
}

impl<'p, C> Page<'p, C> {
    /// Every row of the page, present or not, for a reader that copies bytes.
    pub fn rows(&self) -> &'p [MaybeUninit<C>] {
        self.rows
    }

    /// The presence bits of rows `64 * word..`.
    pub fn word(&self, word: usize) -> u64 {
        self.mask[word].get()
    }

    /// Lends each initialized run within `range`, with its first row. Rows outside
    /// the page are refused; absent rows end a run. A slice may outlive the
    /// callback, but cannot outlive the reader holding the column:
    ///
    /// ```compile_fail
    /// use exact_game_store::{Store, Stored};
    /// fn escape<C: Stored>(store: &Store) -> &[C] {
    ///     let pages = store.pages::<C>();
    ///     let mut kept = &[][..];
    ///     pages.page(0).unwrap().for_each_run(0..pages.rows(), |_, rows| kept = rows);
    ///     kept
    /// }
    /// ```
    pub fn for_each_run(&self, range: std::ops::Range<usize>, mut run: impl FnMut(usize, &'p [C])) {
        assert!(
            range.start <= range.end && range.end <= self.rows.len(),
            "read a range within the page"
        );
        let words = std::array::from_fn::<_, 8, _>(|word| self.word(word));
        crate::dense::runs(&words[..self.rows.len() / 64], |start, len| {
            let (start, end) = (start.max(range.start), (start + len).min(range.end));
            #[cfg(debug_assertions)]
            let start = start + usize::from(self.skip);
            if start < end {
                // SAFETY: invariants 1 and 2 of lib.rs give initialized C rows;
                // invariants 3 and 4 keep the reading hold and its page alive.
                run(start, unsafe {
                    std::slice::from_raw_parts(self.rows[start..end].as_ptr().cast(), end - start)
                });
            }
        });
    }

    /// A row, if it is present.
    #[inline]
    pub fn get(&self, row: usize) -> Option<&'p C> {
        #[cfg(debug_assertions)]
        self.work.add(crate::Count::PresenceProbes, 1);
        let present = row < self.rows.len() && self.word(row / 64) >> (row % 64) & 1 == 1;
        // SAFETY: a row whose bit is set is initialized.
        present.then(|| unsafe { self.rows[row].assume_init_ref() })
    }
}
