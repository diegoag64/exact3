//! Holds: who may read or write which rows of a column (LLP 1183 D4).
//!
//! A hold covers one row (`get`, `require`) or the rows a query's terms match. A
//! query takes one hold on each of its columns and nothing per row. A single-row
//! access scans the live holds, and conflicts with a query's only when its entity
//! matches that query's shape, so reading another entity's component inside a loop
//! over a mutable query works when that entity is outside the query's rows.

use crate::column::Column;
use std::cell::RefCell;
use std::panic::Location;

/// Where a hold was taken, for the refusal that names it.
pub type At = &'static Location<'static>;

/// The row of a hold that covers a shape's rows. No entity index reaches it.
pub(crate) const ROWS: u32 = u32::MAX;

/// The most terms a query has, and the most `with` and `without` filters.
pub(crate) const TERMS: usize = 6;
pub(crate) const FILTERS: usize = 4;

/// The rows a query matches: the columns it requires and the ones it excludes. It
/// has room for every term and every filter a query may have.
#[derive(Clone, Copy)]
pub(crate) struct Shape {
    columns: [*const Column; TERMS + FILTERS],
    len: u8,
    /// Bit `i` is set when `columns[i]` is excluded.
    excluded: u16,
}

impl Shape {
    pub const ALL: Shape = Shape {
        columns: [std::ptr::null(); TERMS + FILTERS],
        len: 0,
        excluded: 0,
    };

    pub fn push(&mut self, column: &Column, excluded: bool) {
        let at = self.len as usize;
        self.columns[at] = column;
        self.excluded |= (excluded as u16) << at;
        self.len += 1;
    }

    /// Each column with whether it is excluded.
    pub fn terms(&self) -> impl Iterator<Item = (&Column, bool)> {
        // SAFETY: a shape names columns of the store whose holds or query carry it.
        // The store's columns are allocated once and outlive both.
        (0..self.len as usize).map(|i| (unsafe { &*self.columns[i] }, self.excluded >> i & 1 == 1))
    }

    fn matches(&self, row: u32) -> bool {
        self.terms()
            .all(|(column, excluded)| column.has(row) != excluded)
    }

    /// Whether no entity can match both shapes: one requires a column the other
    /// excludes.
    fn disjoint(&self, other: &Shape) -> bool {
        self.terms().any(|(a, a_excluded)| {
            other
                .terms()
                .any(|(b, b_excluded)| std::ptr::eq(a, b) && a_excluded != b_excluded)
        })
    }
}

#[derive(Clone, Copy)]
struct Hold {
    row: u32,
    mutable: bool,
    live: bool,
    at: At,
    shape: Shape,
}

/// The live hold that refused another.
pub(crate) struct Conflict {
    pub at: At,
    pub mutable: bool,
    pub query: bool,
}

/// The live holds on one column, as a stack: a hold's place stays put until it is
/// released, and released tops are popped.
#[derive(Default)]
pub(crate) struct Holds {
    stack: RefCell<Vec<Hold>>,
}

impl Holds {
    /// Takes a hold on `row`, or on the rows of `shape` when `row` is [`ROWS`].
    /// With `check` false the scan is skipped (a seeded fault).
    pub fn acquire(
        &self,
        row: u32,
        mutable: bool,
        at: At,
        shape: &Shape,
        check: bool,
    ) -> Result<u32, Conflict> {
        let mut stack = self.stack.borrow_mut();
        let clash = |h: &&Hold| {
            h.live
                && (mutable || h.mutable)
                && match (row == ROWS, h.row == ROWS) {
                    (false, false) => row == h.row,
                    (false, true) => h.shape.matches(row),
                    (true, false) => shape.matches(h.row),
                    (true, true) => !shape.disjoint(&h.shape),
                }
        };
        if let Some(h) = stack.iter().find(clash).filter(|_| check) {
            return Err(Conflict {
                at: h.at,
                mutable: h.mutable,
                query: h.row == ROWS,
            });
        }
        stack.push(Hold {
            row,
            mutable,
            live: true,
            at,
            shape: *shape,
        });
        Ok(stack.len() as u32 - 1)
    }

    /// Releases a hold. True when none is left.
    pub fn release(&self, slot: u32) -> bool {
        let mut stack = self.stack.borrow_mut();
        stack[slot as usize].live = false;
        while stack.last().is_some_and(|h| !h.live) {
            stack.pop();
        }
        stack.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.borrow().is_empty()
    }

    #[cfg(debug_assertions)]
    pub fn writer(&self, index: u32) -> Option<At> {
        let covers = |h: &&Hold| {
            h.live && h.mutable && (h.row == index || h.row == ROWS && h.shape.matches(index))
        };
        self.stack.borrow().iter().rev().find(covers).map(|h| h.at)
    }
}
