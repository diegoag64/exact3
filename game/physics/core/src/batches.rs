//! Constraint batches (LLP 1188 D3): rows grouped so that no two rows of one batch
//! touch the same body, in an order that is a function of the solve order alone.

/// The batches of one step's rows. A row's batch is one more than the latest batch of
/// an earlier row, in solve order, that touches one of its bodies, or zero. Two rows
/// that touch a common body therefore keep their solve order, so walking the batches
/// in turn reads and writes every body in the order the solve order does, and the
/// rows of one batch may run in any order or together.
#[derive(Default)]
pub struct Batches {
    /// Per body, one more than the batch of the latest row that writes it.
    next: Vec<u32>,
    /// Per row, its batch; then reused as each batch's fill position.
    batch: Vec<u32>,
    /// Row indices by batch, then by solve position.
    order: Vec<usize>,
    /// `order[starts[k]..starts[k + 1]]` is batch `k`.
    starts: Vec<usize>,
    /// Elements visited by the last colouring, counted at each loop.
    work: u64,
    /// A seeded extra traversal of the rows inside the colouring, which the counted
    /// law must refuse.
    #[cfg(test)]
    pub(crate) seed_extra_traversal: bool,
}

impl Batches {
    /// Colour `rows`, given in solve order as `(row index, endpoints)`, over `bodies`
    /// bodies. Row indices are below the number of rows given. Visits each body
    /// once, each row three times and each batch twice: `3r + n + 2b` elements.
    pub fn colour(
        &mut self,
        bodies: usize,
        rows: impl ExactSizeIterator<Item = (usize, [Option<usize>; 2])> + Clone,
    ) {
        let count = rows.len();
        let mut work = bodies as u64;
        self.next.clear();
        self.next.resize(bodies, 0);
        self.batch.clear();
        self.batch.resize(count, 0);
        let mut batches = 0;
        #[cfg(test)]
        if self.seed_extra_traversal {
            for (row, _) in rows.clone() {
                work += 1;
                self.batch[row] = 0;
            }
        }
        for (row, ends) in rows.clone() {
            work += 1;
            let level = ends.iter().flatten().map(|&b| self.next[b]).max();
            let level = level.unwrap_or(0);
            for &b in ends.iter().flatten() {
                self.next[b] = level + 1;
            }
            self.batch[row] = level;
            batches = batches.max(level as usize + 1);
        }
        self.starts.clear();
        self.starts.resize(batches + 1, 0);
        for &level in &self.batch {
            work += 1;
            self.starts[level as usize + 1] += 1;
        }
        for k in 0..batches {
            work += 1;
            self.starts[k + 1] += self.starts[k];
        }
        // Fill each batch in solve order.
        let mut fill = core::mem::take(&mut self.next);
        fill.clear();
        fill.extend(self.starts[..batches].iter().map(|&s| s as u32));
        work += batches as u64;
        self.order.clear();
        self.order.resize(count, 0);
        for (row, _) in rows {
            work += 1;
            let level = self.batch[row] as usize;
            self.order[fill[level] as usize] = row;
            fill[level] += 1;
        }
        self.next = fill;
        self.work = work;
    }

    /// Batch `k`'s row indices, in solve order.
    pub fn batch(&self, k: usize) -> &[usize] {
        &self.order[self.starts[k]..self.starts[k + 1]]
    }

    pub fn len(&self) -> usize {
        self.starts.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every row index, batch by batch.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// Rows, bodies and batches the last colouring visited, counted at its loops.
    pub fn work(&self) -> u64 {
        self.work
    }

    /// Bytes the buffers hold.
    pub fn held_bytes(&self) -> usize {
        self.next.capacity() * 4
            + self.batch.capacity() * 4
            + (self.order.capacity() + self.starts.capacity()) * core::mem::size_of::<usize>()
    }
}

#[cfg(test)]
#[path = "../tests/unit/batches.rs"]
mod tests;
