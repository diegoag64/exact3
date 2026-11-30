//! Guards: one row, read or written (LLP 1183 D4).

use crate::column::Column;
use std::fmt;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

/// The hold of a guard that a query's hold covers.
pub(crate) const COVERED: u32 = u32::MAX;

/// One row, read.
pub struct Ref<'w, C> {
    column: &'w Column,
    index: u32,
    hold: u32,
    extra: Option<(&'w Column, u32)>,
    _row: PhantomData<&'w C>,
}

impl<'w, C> Ref<'w, C> {
    /// A guard over a present row of `C`'s column (or its fallback), under holds already taken.
    pub(crate) fn new(
        column: &'w Column,
        index: u32,
        hold: u32,
        extra: Option<(&'w Column, u32)>,
    ) -> Self {
        column.shared.work.add(crate::Count::GuardsMade, 1);
        Ref {
            column,
            index,
            hold,
            extra,
            _row: PhantomData,
        }
    }
}

impl<C> Deref for Ref<'_, C> {
    type Target = C;
    #[inline]
    fn deref(&self) -> &C {
        // SAFETY: the row is present and of `C` (or a layout-identical fallback),
        // and this guard's hold keeps every writer away from it. The row is
        // reached through the page table, so it is read where it is now; a page a
        // write replaced stays alive while a hold is.
        unsafe { &*self.column.row_as::<C>(self.index) }
    }
}

impl<C> Drop for Ref<'_, C> {
    fn drop(&mut self) {
        if let Some((column, hold)) = self.extra {
            column.release(hold);
        }
        self.column.release(self.hold);
    }
}

impl<C: fmt::Debug> fmt::Debug for Ref<'_, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

/// One row, held for writing.
///
/// Reading through it marks nothing. The first mutable dereference marks the row,
/// and copies its page first if a capture shares it.
pub struct Mut<'w, C> {
    column: &'w Column,
    index: u32,
    hold: u32,
    /// The row's address once it has been marked. Null before.
    written: *mut C,
    _row: PhantomData<&'w mut C>,
}

impl<'w, C> Mut<'w, C> {
    /// A guard over a present row of `C`'s column, under an exclusive hold: its
    /// own, or a query's when `hold` is [`COVERED`].
    pub(crate) fn new(column: &'w Column, index: u32, hold: u32) -> Self {
        column.shared.work.add(crate::Count::GuardsMade, 1);
        Mut {
            column,
            index,
            hold,
            written: std::ptr::null_mut(),
            _row: PhantomData,
        }
    }

    /// Marks the row without counting a write (a seeded fault).
    pub(crate) fn mark(&mut self) {
        self.written = self.column.touch(self.index).cast();
    }
}

impl<C: PartialEq> Mut<'_, C> {
    /// Writes `value` if it differs from the row, and says whether it did. An equal
    /// value marks nothing.
    pub fn set_if_neq(&mut self, value: C) -> bool {
        let differs = **self != value;
        if differs {
            **self = value;
        }
        differs
    }
}

impl<C> Deref for Mut<'_, C> {
    type Target = C;
    #[inline]
    fn deref(&self) -> &C {
        // SAFETY: as `Ref`. Before this guard's own write the row is reached
        // through the page table, because another row's write may have replaced the
        // page; after it, the page is this store's own until the guard ends.
        unsafe {
            if self.written.is_null() {
                &*self.column.row_as::<C>(self.index)
            } else {
                &*self.written
            }
        }
    }
}

impl<C> DerefMut for Mut<'_, C> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut C {
        if self.written.is_null() {
            #[cfg(debug_assertions)]
            self.column.watch_write(self.index, false);
            // SAFETY: the guard was made over `C`'s column.
            self.written = unsafe { self.column.write_as::<C>(self.index) };
        }
        // SAFETY: the row is present and of `C`, the exclusive hold keeps every
        // other reader and writer away, and the write made its page unshared.
        unsafe { &mut *self.written }
    }
}

impl<C> Drop for Mut<'_, C> {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        self.column.watch_write(self.index, true);
        if self.hold != COVERED {
            self.column.release(self.hold);
        }
    }
}

impl<C: fmt::Debug> fmt::Debug for Mut<'_, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}
