#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Backend {
    Web,
    Sqlite,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Excess {
    pub range: bool,
    pub gather: bool,
}

pub fn check(
    backend: Backend,
    large: bool,
    entries: u64,
    range: u64,
    gather: u64,
) -> Result<(), Excess> {
    // One seek traverses the index, then thin entries share data blocks. The
    // SQLite large shape budgets for overflow: a search can read four overflow
    // pages per comparison, plus the seek pages and the selected record.
    let (range_start, entries_per_read, reads_per_key) = match (backend, large) {
        (Backend::Web, _) => (32, 8, 8),
        (Backend::Sqlite, false) => (8, 8, 8),
        (Backend::Sqlite, true) => (48, 4, 72),
    };
    let excess = Excess {
        range: range > range_start + entries.div_ceil(entries_per_read),
        gather: gather > reads_per_key * entries,
    };
    if excess.range || excess.gather {
        Err(excess)
    } else {
        Ok(())
    }
}
