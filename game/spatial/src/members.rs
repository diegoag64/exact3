//! The entities of a cell, and of the coarse list: their boxes laid out to be
//! walked, in one run for each layer mask they hold. The index keeps where in
//! its run each entry is, so adding, taking or reshaping one finds its run by
//! its mask and touches no other entry but the last of its run, which a taking
//! moves into the gap. Storage is amortized constant per edit: vectors double,
//! so an individual insert can relocate a run. Growth bytes count that possible
//! relocation separately from logical shifts.

/// What an edit of a set cost: the run masks it compared the entry's with, the
/// entries it moved to close a gap, and the bytes growth may have relocated.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cost {
    pub compared: u64,
    pub moved: u64,
    pub growth: u64,
    pub allocations: u64,
    pub masks: bool,
}

/// One entry as a cell keeps it: its box, its index, and which of the cell's
/// six neighbours its box reaches too ([`sides`]). Thirty-two bytes, so a walk
/// reads two to a cache line and fetches nothing else to reject one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Item {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub index: u32,
    pub sides: u8,
}

/// Which of the six neighbours of the cell `key` a span of cells reaches: bit
/// `2a` the one below on axis `a`, bit `2a + 1` the one above.
pub(crate) fn sides(key: &[i32; 3], (lo, hi): ([i32; 3], [i32; 3])) -> u8 {
    let side =
        |a: usize| u8::from(key[a] > lo[a]) << (2 * a) | u8::from(key[a] < hi[a]) << (2 * a + 1);
    side(0) | side(1) | side(2)
}

impl Item {
    /// Whether its box reaches more than one cell.
    pub fn spread(&self) -> bool {
        self.sides != 0
    }

    /// The box's six coordinates as bits.
    pub fn bits(&self) -> [u32; 6] {
        let (a, b) = (self.min, self.max);
        [a[0], a[1], a[2], b[0], b[1], b[2]].map(f32::to_bits)
    }
}

/// The entries of one layer mask, in no order.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub mask: u32,
    pub items: Vec<Item>,
}

/// Empty run buffers are pooled outside the active list and reused. Their count
/// is bounded by the peak simultaneously occupied masks in this cell slot; each
/// vector retains its peak occupancy rounded by doubling. A shrinking world
/// keeps this storage until the index is dropped or rebuilt.
/// A cell's entries, in runs by mask. Under its seed, taking one shifts every
/// entry after it in its run.
#[derive(Clone, Debug, Default)]
pub(crate) struct Members {
    pub runs: Vec<Run>,
    spare: Vec<Vec<Item>>,
    pub keep_empty: bool,
    len: u32,
    shifting: bool,
    growth: Growth,
}

/// Counts initialized bytes that growth may relocate, even if an allocator can
/// extend in place. The seeded allocator reserves only one new slot each time.
#[derive(Clone, Debug, Default)]
struct Growth {
    #[cfg(test)]
    linear: bool,
}
impl Growth {
    fn reserve<T>(&self, v: &mut Vec<T>, cost: &mut Cost) {
        if v.len() == v.capacity() {
            cost.allocations += 1;
            cost.growth += (v.len() * std::mem::size_of::<T>()) as u64;
            let extra = v.capacity().max(4);
            #[cfg(test)]
            let extra = if self.linear { 1 } else { extra };
            v.reserve_exact(extra);
        }
    }
    fn push<T>(&self, v: &mut Vec<T>, value: T, cost: &mut Cost) {
        self.reserve(v, cost);
        v.push(value);
    }
}

impl Members {
    /// An empty set; one that shifts, when `shifting`.
    pub fn new(shifting: bool) -> Members {
        Members {
            shifting,
            ..Members::default()
        }
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }

    /// The union of its runs' masks.
    pub fn layers(&self) -> u32 {
        self.runs
            .iter()
            .filter(|r| !r.items.is_empty())
            .fold(0, |all, r| all | r.mask)
    }

    /// The run of a mask, if the cell holds one; and the masks compared.
    fn run(&self, mask: u32, cost: &mut Cost) -> Result<usize, usize> {
        cost.compared += u64::from(usize::BITS - self.runs.len().leading_zeros());
        self.runs.binary_search_by_key(&mask, |r| r.mask)
    }

    /// Adds an entry on the layers of `mask`, and says where in its run it is.
    pub fn add(&mut self, item: Item, mask: u32) -> (u32, Cost) {
        let mut cost = Cost::default();
        let r = match self.run(mask, &mut cost) {
            Ok(r) => r,
            Err(r) => {
                let items = self.spare.pop().unwrap_or_else(|| {
                    // Reserve a spare slot before making a new run: taking the
                    // last entry then never allocates to keep its buffer.
                    let needed = self.runs.len() + 1;
                    if self.spare.capacity() < needed {
                        cost.allocations += 1;
                        cost.growth += (self.spare.len() * std::mem::size_of::<Vec<Item>>()) as u64;
                        self.spare
                            .reserve_exact(needed.max(self.spare.capacity() * 2));
                    }
                    Vec::new()
                });
                self.growth.reserve(&mut self.runs, &mut cost);
                self.runs.insert(r, Run { mask, items });
                r
            }
        };
        let items = &mut self.runs[r].items;
        let at = items.len() as u32;
        cost.masks = at == 0;
        self.growth.push(items, item, &mut cost);
        self.len += 1;
        (at, cost)
    }

    /// Takes the entry at `at` of the run of `mask`, and hands `moved` each
    /// entry that moved to close the gap, with where it now is.
    pub fn take(&mut self, at: u32, mask: u32, mut moved: impl FnMut(&Item, u32)) -> Cost {
        let mut cost = Cost::default();
        let r = self
            .run(mask, &mut cost)
            .expect("an entry is in the run of its mask");
        let (at, items) = (at as usize, &mut self.runs[r].items);
        match self.shifting {
            true => drop(items.remove(at)),
            false => drop(items.swap_remove(at)),
        }
        let after = match self.shifting {
            true => at..items.len(),
            false => at..items.len().min(at + 1),
        };
        for place in after {
            cost.moved += 1;
            moved(&items[place], place as u32);
        }
        cost.masks = items.is_empty();
        if cost.masks && !self.keep_empty {
            self.spare.push(self.runs.remove(r).items);
        }
        self.len -= 1;
        cost
    }

    /// Writes a new box over the entry at `at` of the run of `mask`.
    pub fn reshape(&mut self, at: u32, mask: u32, min: [f32; 3], max: [f32; 3]) -> Cost {
        let mut cost = Cost::default();
        let r = self
            .run(mask, &mut cost)
            .expect("an entry is in the run of its mask");
        let item = &mut self.runs[r].items[at as usize];
        (item.min, item.max) = (min, max);
        cost
    }

    /// Every entry as its index, mask, box and sides, by index, for a
    /// comparison of two indexes; with where each is kept.
    pub fn listed(&self) -> Vec<(u32, u32, [u32; 6], u8, u32)> {
        let mut all = Vec::with_capacity(self.len());
        for run in &self.runs {
            for (at, item) in run.items.iter().enumerate() {
                all.push((item.index, run.mask, item.bits(), item.sides, at as u32));
            }
        }
        all.sort_unstable_by_key(|e| e.0);
        all
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "members_tests.rs"]
mod tests;
