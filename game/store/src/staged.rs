//! Rows read for the entities a spawn will make, apart from the store (LLP
//! 1183.004 K22), as a load reads its columns apart: each row is decoded into a
//! page of its column's kind that only the staging holds, so a row refused
//! leaves the store as it was, and an installed row is moved into its column
//! once.
//!
//! A staging is one store's and one batch's: it holds the store's identity and
//! the handles of the batch, and keeps each row at its entity's ordinal in the
//! batch, so its tables are as long as the batch, never the entity space. Every
//! call checks the store before it reads or writes anything, and a commit checks
//! that the store still gives the batch's handles next before it spawns one.

use crate::column::Shared;
use crate::page::{Kind, Slot, Table};
use crate::work::Count;
use crate::{Entity, Fault, Store};
use exact_game_data::{DecodeError, Reader};
use std::cell::Cell;
use std::rc::Rc;

/// Rows decoded for the next entities of one store, each kept at its entity's
/// ordinal in the batch ([`Store::staging`]). Dropped, it drops the rows it
/// still holds.
pub struct Staged {
    store: Rc<Shared>,
    batch: Vec<Entity>,
    rows: Vec<(u32, usize)>,
    tables: Vec<(usize, Table)>,
    /// Seeded: rows kept at their entity's index. Read once, when the staging is
    /// made, so a fault injected later cannot move a row already staged.
    by_index: bool,
}

impl Staged {
    /// The handle the batch's `k`-th spawn takes.
    pub fn entity(&self, k: u32) -> Entity {
        self.batch[k as usize]
    }

    /// Where the `k`-th entity's row is kept: its ordinal, or, seeded, its index.
    fn place(&self, k: u32) -> usize {
        match self.by_index {
            true => self.batch[k as usize].index as usize,
            false => k as usize,
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let cells = self.tables.iter().map(|(_, t)| t.slots.len() as u64).sum();
        self.store.work.add(Count::StagedCells, cells);
    }
}

/// Clears a row's presence bit, so its value is the caller's to move or drop.
///
/// # Safety
/// `ptr` is a page a table still holds.
unsafe fn take(ptr: *mut u8, row: usize) {
    let word = &Kind::mask(ptr)[row / 64];
    word.set(word.get() & !(1 << (row % 64)));
}

impl Store {
    /// Appends the handles the next `n` spawns take, in order, without taking
    /// them: the free indexes from the lowest, then fresh ones. False, with
    /// nothing appended, when the entity space or handle buffer has no room for
    /// `n`; retry with a smaller batch. Checks both limits before allocating.
    #[track_caller]
    pub fn upcoming(&self, n: u32, to: &mut Vec<Entity>) -> bool {
        self.shared.whole();
        let skip = self.work().fault(Fault::UpcomingSkipsFree);
        let reused = if skip {
            0
        } else {
            n.min(self.free - self.retired)
        };
        let Some(end) = self.len.checked_add(n - reused) else {
            return false;
        };
        if to.try_reserve(n as usize).is_err() {
            return false;
        }
        let mut from = self.lowest;
        for _ in 0..reused {
            // An index below `len` has a generation (invariant 6).
            let index = self.first_free(from);
            let generation = self.generation(index);
            to.push(Entity { index, generation });
            from = index + 1;
        }
        let generation = 0;
        to.extend((self.len..end).map(|index| Entity { index, generation }));
        true
    }

    /// A staging for the next `n` entities of this store, with no row; none
    /// when the entity space or handle buffer has no room for them; retry with
    /// a smaller batch. Retired slots are excluded.
    #[track_caller]
    pub fn staging(&self, n: u32) -> Option<Staged> {
        let mut batch = Vec::new();
        self.upcoming(n, &mut batch).then(|| Staged {
            store: self.shared.clone(),
            batch,
            rows: Vec::new(),
            tables: Vec::new(),
            by_index: self.work().fault(Fault::StagedByIndex),
        })
    }

    #[track_caller]
    fn ours(&self, staged: &Staged) {
        self.shared.whole();
        let ours = Rc::ptr_eq(&staged.store, &self.shared);
        assert!(
            ours,
            "a staging of another store; stage in the store it was made by"
        );
    }

    /// Reads one row of the saved column at `slot` from exactly `bytes`, its
    /// canonical encoding in this build's layout, for the batch's `k`-th
    /// entity. Refused, with nothing staged: a column that is not saved, a row
    /// staged twice, and bytes the column's reader refuses or that hold more
    /// than one value.
    ///
    /// # Panics
    /// Before anything is read: a staging of another store; `k` past the batch.
    #[track_caller]
    pub fn stage(
        &self,
        staged: &mut Staged,
        slot: usize,
        k: u32,
        bytes: &[u8],
    ) -> Result<(), DecodeError> {
        self.ours(staged);
        let past = k as usize >= staged.batch.len();
        assert!(
            !past,
            "a row of an entity past the batch; stage one of its own"
        );
        let kind = &self.columns[slot].table.kind;
        if kind.class() != crate::Class::Saved {
            let what = "a row of a saved column";
            return Err(DecodeError::Invalid { at: 0, what });
        }
        let at = staged.place(k);
        if !staged.tables.iter().any(|(s, _)| *s == slot) {
            staged.tables.push((slot, Table::new(kind.clone())));
        }
        let found = staged.tables.iter_mut().find(|(s, _)| *s == slot);
        let table = &mut found.expect("a table for each slot staged").1;
        if table.has(at as u32) {
            let what = "a row staged once";
            return Err(DecodeError::Invalid { at: 0, what });
        }
        let (page, row) = (at / kind.rows, at % kind.rows);
        if table.slot(page).ptr.is_null() {
            let pages = table.slots.len().max(page + 1);
            self.work()
                .add(Count::StagedCells, (pages - table.slots.len()) as u64);
            table.slots.resize(pages, Cell::new(Slot::NONE));
            table.slots[page].set(kind.alloc(self.work()));
        }
        let (ptr, mut r) = (table.slot(page).ptr, Reader::new(bytes));
        // SAFETY: the page is the staging's alone, which no store holds and
        // which is never cloned, and `has` found the row absent.
        unsafe { kind.decode_row(ptr, row, &mut r)? };
        if let Err(e) = r.finish() {
            // SAFETY: the row was just decoded into the staging's own page; its
            // bit is cleared before its value is dropped, so it is dropped once.
            unsafe {
                take(ptr, row);
                kind.drop_one(kind.row(ptr, row));
            }
            return Err(e);
        }
        staged.rows.push((k, slot));
        Ok(())
    }

    /// Spawns the batch's entities, in order, and moves every staged row into
    /// its column, by entity and then by column. Gives the entities spawned.
    ///
    /// # Panics
    /// Before anything is written: a staging of another store, or one whose
    /// handles are no longer the next this store gives.
    #[track_caller]
    pub fn commit(&mut self, mut staged: Staged) -> Vec<Entity> {
        self.ours(&staged);
        let mut next = Vec::with_capacity(staged.batch.len());
        let same = self.upcoming(staged.batch.len() as u32, &mut next) && next == staged.batch;
        assert!(
            same,
            "the store changed after its staging began; stage again"
        );
        for &e in &staged.batch {
            let made = self.spawn(());
            debug_assert_eq!(made, e);
        }
        let mut rows = std::mem::take(&mut staged.rows);
        exact_game_data::shared_sort_by_key(&mut rows, |&(k, s)| (k as u64) << 32 | s as u64);
        for (moved, (k, slot)) in rows.into_iter().enumerate() {
            let at = staged.place(k);
            let found = staged.tables.iter().find(|(s, _)| *s == slot);
            let table = &found.expect("a table for each slot staged").1;
            let ptr = table.slot(at / table.kind.rows).ptr;
            let row = at % table.kind.rows;
            if moved == 1 && self.work().fault(Fault::CommitPanics) {
                panic!("a commit stopped after its first row (a seeded fault)");
            }
            // SAFETY: the page is the staging's alone, the row is present in it,
            // and its kind is the column's (the staging is this store's). Its bit
            // is cleared before the value moves, so the staging never drops it,
            // and a panic before it lands leaks it.
            unsafe {
                take(ptr, row);
                let index = staged.batch[k as usize].index;
                self.columns[slot].insert_moved(index, table.kind.row(ptr, row));
            }
        }
        std::mem::take(&mut staged.batch)
    }
}
