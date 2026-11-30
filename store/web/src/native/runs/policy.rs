//! Format 1's rules over the list (LLP 1172.026.004 §5), read from the tables' sums: a
//! run's level from its weight, the flush's place, the join of three, the merge of a pair
//! that is due and the merge down that deletes owe. One job runs at a time here, so no
//! run is ever held by a job in flight.
use super::{Parts, Run, APPEND_BYTES, PUBLICATION_CALLS};
use crate::maintenance::Job;
use crate::Options;

/// The runs of the newest level that one merge joins, once the leading runs are so many.
const JOIN: usize = 3;

impl<F> super::Native<F> {
    /// The next owed rewrite's input bytes and estimated calls. Disjoint parts can move
    /// without reading their rows. Read and append budgets run together within a call.
    pub fn rewrite_work(&self) -> (u64, u64, bool) {
        let Some(parts) = &self.parts else {
            return (0, 0, false);
        };
        let merge = parts.merge_job(&self.store.options);
        let bytes = if let Some(job) = merge {
            parts.merge_bytes(job)
        } else if (parts.relocating.is_some() || parts.binds()) && parts.values_owed() {
            parts.relocation_bytes()
        } else if parts.cleaning_owed() {
            parts.cleaning_bytes()
        } else {
            0
        };
        let calls = bytes.div_ceil(APPEND_BYTES) + bytes.div_ceil(parts.stop()) * PUBLICATION_CALLS;
        let advanced = merge
            .and(parts.holder.as_ref())
            .map_or(0, super::hold::Holder::merge_calls);
        let full = parts.list.len() >= self.store.options.list_runs;
        (bytes, calls.saturating_sub(advanced), full)
    }
}

impl Parts {
    fn merge_bytes(&self, job: Job) -> u64 {
        let runs = &self.list[job.from..job.to];
        let Some((oldest, newer)) = runs.split_last() else {
            return 0;
        };
        let mut bytes = oldest.sums.bytes;
        if let (Some(merge), Some(parts)) = (&self.merging, &*oldest.held.borrow()) {
            let done = parts.partition_point(|part| part.last < merge.after);
            let remaining = (parts.len() - done) as u128;
            bytes = (u128::from(bytes) * remaining / parts.len().max(1) as u128) as u64;
        }
        bytes + newer.iter().map(|run| run.sums.bytes).sum::<u64>()
    }

    /// A run's level, by its weight: its part bytes and the bytes its pointers name, so a
    /// run of pointers to large values is not in the newest level (LLP 1172.026.004.002.002
    /// §5).
    pub(crate) fn level(&self, run: &Run, options: &Options) -> u8 {
        let weight = run.sums.bytes + self.weighed(run.sums.values);
        let first = options.level_bytes;
        let next = first.saturating_mul(options.level_ratio.get());
        u8::from(weight >= first) + u8::from(weight >= next)
    }

    /// Value bytes as the level rules weigh them.
    fn weighed(&self, values: u64) -> u64 {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::PartBytesOnly {
            return 0;
        }
        values
    }

    /// The leading runs of the newest level.
    fn small(&self, options: &Options) -> usize {
        let small = |run: &&Run| self.level(run, options) == 0;
        self.list.iter().take_while(small).count()
    }

    /// The job of the flush: a run of its own where the list has a place, and in a full
    /// list the leading runs of the newest level. Where there are none it waits for the
    /// merge that is due, and with none due it takes every run.
    pub(crate) fn flush_job(&self, options: &Options) -> Option<Job> {
        let runs = self.list.len();
        // A flush in progress goes on; beside a merge, only a run of its own.
        if let Some(job) = self.merging() {
            if job.frozen {
                return Some(job);
            }
            return (runs < options.list_runs).then_some(Job {
                frozen: true,
                from: 0,
                to: 0,
            });
        }
        let to = match (runs < options.list_runs, self.small(options)) {
            (true, _) => 0,
            (false, 0) if self.merge_job(options).is_some() => return None,
            (false, 0) => runs,
            (false, small) => small,
        };
        Some(Job {
            frozen: true,
            from: 0,
            to,
        })
    }

    /// The merge between levels that is owed, by format 1's rule: the oldest pair that is
    /// due, a run at the level of the run after it or owing for its deletes, and otherwise
    /// the join of the newest level's leading runs once they are three, or two where one
    /// of them owes.
    pub(crate) fn merge_job(&self, options: &Options) -> Option<Job> {
        if let Some(job) = self.merging() {
            return (!job.frozen).then_some(job);
        }
        let last = self.list.len().checked_sub(1)?;
        let deletes = options.level_deletes;
        // A run's deletes also owe a merge where they would free more than the first level
        // holds, at the next run's value bytes a row.
        let owes = |at: usize| {
            let (run, next) = (&self.list[at], &self.list[at + 1]);
            let count = deletes.max(next.sums.rows / options.level_deletes_share);
            let each = self.weighed(next.sums.values) / next.sums.rows.max(1);
            let freed = run.sums.deletes.saturating_mul(each);
            run.adjacent.get() > deletes || run.sums.deletes > count || freed > options.level_bytes
        };
        let small = self.small(options);
        let leads = |at: usize| at < small && small > 1;
        let due = |&at: &usize| {
            let level =
                self.level(&self.list[at], options) >= self.level(&self.list[at + 1], options);
            (level && at + 1 >= small) || (owes(at) && !leads(at))
        };
        let pair = (0..last).rev().find(due).map(|from| Job {
            frozen: false,
            from,
            to: from + 2,
        });
        let joins = small >= JOIN || (0..small.min(last)).any(|at| owes(at) && leads(at));
        pair.or(joins.then_some(Job {
            frozen: false,
            from: 0,
            to: small,
        }))
    }
}
