//! A dense traversal (LLP 1183.005 P1): a query's rows lent as slices, a run of
//! consecutive rows at a time, and marked once, after the last call.

use crate::column::Column;
use crate::component::Stored;
use crate::holds::TERMS;
use crate::page::{offset_of, Kind};
use crate::query::{Cursor, Fetch, Query, Term};
use crate::work::Fault;

/// A term a dense traversal lends as a slice. `Option<&C>` is not one: a run is
/// of rows present in every term.
///
/// # Safety
/// `slice` reaches only the rows it is given, shared unless the term is mutable.
pub unsafe trait Run: Term {
    type Slice<'q>;
    /// # Safety
    /// `page` is a page of the term's column whose rows `start..start + len` are
    /// present, the query's hold on the column is live for `'q`, and the page of
    /// a mutable term was lent ([`Column::lend`]) under a hold on the whole column.
    #[doc(hidden)]
    unsafe fn slice<'q>(page: *mut u8, start: usize, len: usize) -> Self::Slice<'q>;
}

// SAFETY: a shared slice of the run's rows, which the hold keeps from writers.
unsafe impl<C: Stored> Run for &C {
    type Slice<'q> = &'q [C];
    #[inline(always)]
    unsafe fn slice<'q>(page: *mut u8, start: usize, len: usize) -> &'q [C] {
        let rows = page.add(offset_of::<C>()).cast::<C>().add(start);
        std::slice::from_raw_parts(rows, len)
    }
}

// SAFETY: the run's rows, of a page this store owns, under a hold on the whole
// column that keeps every other reader and writer away.
unsafe impl<C: Stored> Run for &mut C {
    type Slice<'q> = &'q mut [C];
    #[inline(always)]
    unsafe fn slice<'q>(page: *mut u8, start: usize, len: usize) -> &'q mut [C] {
        let rows = page.add(offset_of::<C>()).cast::<C>().add(start);
        std::slice::from_raw_parts_mut(rows, len)
    }
}

/// The terms of a dense traversal: one [`Run`], or a tuple of up to six.
pub trait Dense: Fetch {
    type Slices<'q>;
    /// # Safety
    /// As [`Run::slice`], for each term.
    #[doc(hidden)]
    unsafe fn slices<'q>(pages: &[*mut u8; TERMS], start: usize, len: usize) -> Self::Slices<'q>;
}

impl<T: Run> Dense for T {
    type Slices<'q> = T::Slice<'q>;
    #[inline(always)]
    unsafe fn slices<'q>(pages: &[*mut u8; TERMS], start: usize, len: usize) -> T::Slice<'q> {
        T::slice(pages[0], start, len)
    }
}

macro_rules! dense {
    ($($T:ident $i:tt),+) => {
        impl<$($T: Run),+> Dense for ($($T,)+) {
            type Slices<'q> = ($($T::Slice<'q>,)+);
            #[inline(always)]
            unsafe fn slices<'q>(
                pages: &[*mut u8; TERMS],
                start: usize,
                len: usize,
            ) -> Self::Slices<'q> {
                ($($T::slice(pages[$i], start, len),)+)
            }
        }
    };
}

dense!(A 0);
dense!(A 0, B 1);
dense!(A 0, B 1, C 2);
dense!(A 0, B 1, C 2, D 3);
dense!(A 0, B 1, C 2, D 3, E 4);
dense!(A 0, B 1, C 2, D 3, E 4, F 5);

impl<Q: Dense> Query<'_, Q> {
    /// Lends the matching rows a run of consecutive rows at a time, with the index
    /// of the run's first entity. A page every row of which matches is one run.
    ///
    /// Every row of a written term it lends is marked, changed or not, at one
    /// revision taken after the last call, a whole page by its floor. A loop that
    /// writes few of the rows it visits is [`Query::for_each`]. Each written
    /// column is held whole meanwhile. A slice cannot outlive its call:
    ///
    /// ```compile_fail,E0521
    /// use exact_game_store::{Store, Stored};
    /// fn escape<C: Stored>(s: &Store) {
    ///     let mut held = None;
    ///     s.query::<&mut C>().for_each_run(|_, rows| held = Some(rows));
    /// }
    /// ```
    pub fn for_each_run(&mut self, mut each: impl FnMut(u32, Q::Slices<'_>)) {
        let store = self.store();
        let mut cursor = self.cursor(true);
        cursor.written().for_each(Column::close_writes);
        let early = cursor.work.fault(Fault::DenseRevisionFirst);
        let mut publish = Publish {
            cursor: cursor.clone(),
            pages: 0,
            all_full: true,
            revision: early.then(|| store.mark().0),
        };
        #[cfg(debug_assertions)]
        if let Some(seed) = cursor.work.permuted() {
            if !cursor.work.fault(Fault::DenseKeepsOrder) {
                publish.all_full = false;
                return cursor.lend_permuted::<Q>(seed, &mut publish.pages, &mut each);
            }
        }
        let mut words = [0u64; 8];
        for page in cursor.first_page..cursor.last {
            if !(cursor.enter(page, false) && cursor.page_words(&mut words)) {
                continue;
            }
            if page != publish.pages || !words[..cursor.words].iter().all(|w| *w == !0) {
                publish.all_full = false;
            }
            publish.pages = page + 1;
            cursor.lend(page);
            // SAFETY: each run is of rows `matching` named in the page `enter`
            // accepted, so present in every term; the query's holds are live,
            // whole on each written column, and `lend` made its page this store's.
            if cursor.has_alt() {
                runs(&words[..cursor.words], |start, len| unsafe {
                    cursor.call_mixed::<Q>(start, len, &mut each)
                });
            } else {
                runs(&words[..cursor.words], |start, len| unsafe {
                    cursor.call::<Q>(&cursor.pages, start, len, &mut each)
                });
            }
            if cursor.work.fault(Fault::DenseHashAfter) {
                cursor.written().for_each(|column| column.unhash(page));
            }
        }
    }
}

/// Calls `run` with the start and the length of each run of set bits, in order.
pub(crate) fn runs(words: &[u64], mut run: impl FnMut(usize, usize)) {
    let (end, mut row) = (words.len() * 64, 0);
    while row < end {
        let rest = words[row / 64] >> (row % 64);
        if rest == 0 {
            row = (row | 63) + 1;
            continue;
        }
        row += rest.trailing_zeros() as usize;
        let start = row;
        loop {
            row += (!(words[row / 64] >> (row % 64))).trailing_zeros() as usize;
            if row % 64 != 0 || row == end || words[row / 64] & 1 == 0 {
                break;
            }
        }
        run(start, row - start);
    }
}

impl Cursor<'_> {
    /// False when no row of the current page matches.
    fn page_words(&self, words: &mut [u64; 8]) -> bool {
        let words = &mut words[..self.words];
        words
            .iter_mut()
            .enumerate()
            .for_each(|(i, word)| *word = self.matching(i));
        words.iter().any(|word| *word != 0)
    }

    fn written(&self) -> impl Iterator<Item = &Column> {
        let plan = self.plan;
        (0..plan.len)
            .filter(move |i| plan.mutable >> i & 1 == 1)
            .map(move |i| plan.column(i))
    }

    /// Lends the current page of each written column before any row of it is.
    fn lend(&mut self, page: usize) {
        for i in (0..self.plan.len).filter(|i| self.plan.mutable >> i & 1 == 1) {
            self.pages[i] = self.plan.column(i).lend(page);
        }
    }

    #[inline(always)]
    fn has_alt(&self) -> bool {
        (0..self.plan.len).any(|i| !self.alt_pages[i].is_null())
    }

    /// # Safety
    /// As [`Dense::slices`].
    #[inline(always)]
    unsafe fn call<Q: Dense>(
        &self,
        pages: &[*mut u8; TERMS],
        start: usize,
        len: usize,
        each: &mut impl FnMut(u32, Q::Slices<'_>),
    ) {
        let len = len - self.work.fault(Fault::DenseShortRun) as usize;
        let first = self.first | start as u32;
        #[cfg(debug_assertions)]
        self.written().for_each(|c| c.watch_run(first, len, false));
        #[cfg(debug_assertions)]
        let _closing = Closing(self, first, len);
        if len > 0 {
            each(first, Q::slices(pages, start, len));
        }
    }

    /// Splits a run on a mixed page where a fallback read term switches between
    /// its own page and its fallback page.
    ///
    /// # Safety
    /// As [`Dense::slices`], with at least one non-null entry in `self.alt_pages`.
    #[cold]
    unsafe fn call_mixed<Q: Dense>(
        &self,
        start: usize,
        len: usize,
        each: &mut impl FnMut(u32, Q::Slices<'_>),
    ) {
        let (mut at, end) = (start, start + len);
        while at < end {
            let mut pages = self.pages;
            let mut primary_mask = 0u8;
            for (i, page) in pages.iter_mut().enumerate().take(self.plan.len) {
                if !self.alt_pages[i].is_null() {
                    let primary = Kind::mask(self.pages[i])[at / 64].get() >> (at % 64) & 1 != 0;
                    if primary {
                        primary_mask |= 1 << i;
                    } else {
                        *page = self.alt_pages[i];
                    }
                }
            }
            let mut next = at + 1;
            while next < end {
                let same = (0..self.plan.len).all(|i| {
                    self.alt_pages[i].is_null()
                        || (Kind::mask(self.pages[i])[next / 64].get() >> (next % 64) & 1 != 0)
                            == (primary_mask >> i & 1 != 0)
                });
                if !same {
                    break;
                }
                next += 1;
            }
            self.call::<Q>(&pages, at, next - at, each);
            at = next;
        }
    }

    /// The order test's walk (LLP 1183.001 A10): runs of one row, in the seed's
    /// order. Every page is published once one is lent.
    #[cfg(debug_assertions)]
    #[cold]
    fn lend_permuted<Q: Dense>(
        &mut self,
        seed: u64,
        published: &mut usize,
        each: &mut impl FnMut(u32, Q::Slices<'_>),
    ) {
        let mut entered = usize::MAX;
        for index in self.shuffled(seed, false) {
            let page = (index >> self.shift) as usize;
            if page != entered {
                *published = self.last;
                assert!(self.enter(page, false), "the walk's page must exist");
                self.lend(page);
                entered = page;
            }
            let row = index as usize & ((1 << self.shift) - 1);
            // SAFETY: `shuffled` found the row in this page's presence words, and
            // the page of each written column was lent.
            if self.has_alt() {
                unsafe { self.call_mixed::<Q>(row, 1, each) };
            } else {
                unsafe { self.call::<Q>(&self.pages, row, 1, each) };
            }
        }
    }
}

/// Closes a run's watched observations once its slices have expired, when its
/// call returns or unwinds, as a guard's drop closes a row's.
#[cfg(debug_assertions)]
struct Closing<'c, 'q>(&'c Cursor<'q>, u32, usize);

#[cfg(debug_assertions)]
impl Drop for Closing<'_, '_> {
    fn drop(&mut self) {
        let Closing(cursor, first, len) = *self;
        cursor.written().for_each(|c| c.watch_run(first, len, true));
    }
}

/// Marks what a dense traversal lent, at one revision taken after its last call
/// or on unwind, on the pages below `pages`; `revision` is a seeded fault's.
struct Publish<'q> {
    cursor: Cursor<'q>,
    pages: usize,
    all_full: bool,
    revision: Option<u64>,
}

impl Drop for Publish<'_> {
    fn drop(&mut self) {
        let Some(first) = self.cursor.written().next() else {
            return;
        };
        let revision = match self.revision {
            Some(revision) => revision,
            None if self.pages > 0 => first.shared.advance(),
            None => return,
        };
        let work = first.work();
        if self.all_full
            && !work.fault(Fault::DenseMarkEachRow)
            && !work.fault(Fault::DenseSkipLastRow)
            && !work.fault(Fault::MatchDropsRow)
        {
            self.cursor
                .written()
                .for_each(|column| column.publish_full(self.pages, revision));
            return;
        }
        let (cursor, mut words) = (&mut self.cursor, [0u64; 8]);
        for page in cursor.first_page..self.pages {
            if cursor.enter(page, false) && cursor.page_words(&mut words) {
                let words = &words[..cursor.words];
                cursor
                    .written()
                    .for_each(|column| column.publish(page, words, revision));
            }
        }
    }
}
