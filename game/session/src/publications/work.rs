#[cfg(debug_assertions)]
use super::PublicationReader;
use exact_game_core::Looks;

#[cfg(debug_assertions)]
#[derive(Default)]
pub(super) struct Work {
    reader: [u64; 3],
    core_seen: [u64; 2],
    core: [u64; 2],
}

#[cfg(not(debug_assertions))]
#[derive(Default)]
pub(super) struct Work;

impl Work {
    #[inline(always)]
    pub(super) fn accept(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.reader[0] += 1;
            self.reader[1] += 1;
        }
    }

    #[inline(always)]
    pub(super) fn lookup(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.reader[1] += 1;
        }
    }

    #[inline(always)]
    pub(super) fn callback(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.reader[2] += 1;
        }
    }

    #[inline(always)]
    pub(super) fn new_lifetime(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.core_seen = [0; 2];
        }
    }

    #[inline(always)]
    pub(super) fn observe(&mut self, _looks: &Looks) {
        #[cfg(debug_assertions)]
        for (i, value) in _looks.publication_name_work().into_iter().enumerate() {
            self.core[i] += value.checked_sub(self.core_seen[i]).unwrap_or(value);
            self.core_seen[i] = value;
        }
    }

    #[cfg(all(test, debug_assertions))]
    pub(super) fn seed_visual_scan(&mut self) {
        self.reader[0] += 1;
    }
}

#[cfg(debug_assertions)]
impl PublicationReader {
    /// Visits, name lookups, callbacks, then each table's comparisons and shifts.
    pub fn work(&self) -> [u64; 7] {
        let names = self.names.work();
        [
            self.work.reader[0],
            self.work.reader[1],
            self.work.reader[2],
            self.work.core[0],
            self.work.core[1],
            names[0],
            names[1],
        ]
    }
}
