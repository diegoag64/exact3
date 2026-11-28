//! Work at the loops whose cost can grow with a table: what a turn renders and reconciles,
//! what a publication projects, compares and copies, and what an acknowledgement releases.
//! Development builds count it; a release build keeps no counter and counts nothing.

/// Each field counts one unit of work in the loop it names.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCounters {
    /// Nodes a keyed region's render produced at the region's parent.
    pub rows_rendered: u64,
    /// Rows at a keyed region's parent that reconciliation compared or edited.
    pub rows_reconciled: u64,
    /// Binding bodies evaluated: the demand graph's and every rendered node's fields.
    pub bindings_run: u64,
    /// Keys read or compared to match a collection's rows with a render's.
    pub keys_compared: u64,
    /// Scene nodes a publication built from the session's rows.
    pub sites_projected: u64,
    /// Node items and side rows the revision builder compared.
    pub entries_compared: u64,
    /// Node items and side rows an acknowledgement released or visited.
    pub acknowledgement_visits: u64,
    /// Bytes of retained scene copied to build or keep a revision.
    pub bytes_copied: u64,
}

/// The counters a session keeps, written through a shared reference so that a publisher
/// reading the session can count its own loops.
#[derive(Default)]
pub struct TableWork {
    #[cfg(debug_assertions)]
    counts: core::cell::Cell<TableCounters>,
}
impl TableWork {
    #[inline(always)]
    pub fn count(&self, _add: impl FnOnce(&mut TableCounters)) {
        #[cfg(debug_assertions)]
        {
            let mut c = self.counts.get();
            _add(&mut c);
            self.counts.set(c);
        }
    }
    /// The counts so far; zero in a release build.
    pub fn read(&self) -> TableCounters {
        #[cfg(debug_assertions)]
        {
            self.counts.get()
        }
        #[cfg(not(debug_assertions))]
        {
            TableCounters::default()
        }
    }
}
