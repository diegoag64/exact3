use super::format::{boundary, damage, file_error, header, ENTRY_HEADER, UNIT};
use super::manifest::MAX_RUNS;
use super::run::{self, BlockBuilder, Cursor, Run, Tree};
use super::{advance, log, publish, required_writer, Rows, WebStore};
use exact_store_api::{Bound, Refusal};
use exact_store_files::{FileInventory, FileLayer, FileNumber};
use std::ops::Bound::{Excluded, Unbounded};

const RUN_FLUSH_BYTES: usize = 1 << 20;

enum Stage {
    Rows,
    Index,
    Ready { checksum: u32 },
}

/// What a job takes: the frozen memtable or not, and the runs from `from` up to `to` in
/// the list. Its one output takes their place. With the frozen memtable the stretch
/// begins at the newest run, and without it the stretch is two runs or more.
#[derive(Clone, Copy)]
pub(crate) struct Job {
    pub(crate) frozen: bool,
    pub(crate) from: usize,
    pub(crate) to: usize,
}

impl Job {
    /// The frozen memtable and every run of a list of `runs`.
    pub(crate) fn all(runs: usize) -> Self {
        Self {
            frozen: true,
            from: 0,
            to: runs,
        }
    }
}

pub(crate) struct Rewrite {
    pub(crate) file: FileNumber,
    pub(crate) offset: u64,
    pub(crate) job: Job,
    /// The output is the oldest run of the list it leaves, so it keeps no delete.
    oldest: bool,
    last: u64,
    rows: u64,
    deletes: u64,
    max_key: usize,
    flushed: u64,
    stage: Stage,
    after: Vec<u8>,
    cursors: [Cursor; MAX_RUNS],
    block: BlockBuilder,
    tree: Tree,
    pending: Vec<u8>,
    written: usize,
}

impl Rewrite {
    pub(crate) fn new(file: FileNumber, last: u64, job: Job, oldest: bool) -> Self {
        Self {
            file,
            job,
            oldest,
            last,
            rows: 0,
            deletes: 0,
            max_key: 0,
            flushed: 0,
            offset: 0,
            stage: Stage::Rows,
            after: Vec::new(),
            cursors: std::array::from_fn(|_| Cursor::new(false, false)),
            block: BlockBuilder::default(),
            tree: Tree::default(),
            pending: header(3),
            written: 0,
        }
    }

    fn queue_block(&mut self) -> Result<(), Refusal> {
        self.pending = std::mem::take(&mut self.block).finish(self.offset, &mut self.tree)?;
        Ok(())
    }

    fn slice(
        &mut self,
        files: &mut impl FileLayer,
        runs: &[Run],
        frozen: &Rows,
        budget: usize,
        #[cfg(test)] defect: super::checks::Defect,
    ) -> Result<(), Refusal> {
        #[cfg(test)]
        let budget = if defect == super::checks::Defect::OversizeSlice {
            budget.saturating_mul(4)
        } else {
            budget
        };
        #[cfg(test)]
        if defect == super::checks::Defect::SkipResumedRow
            && self.written > 0
            && self.written < self.pending.len()
        {
            self.cursors[0].advance();
        }
        let flush_bytes = RUN_FLUSH_BYTES;
        #[cfg(test)]
        let flush_bytes = if defect == super::checks::Defect::FlushRunAtEnd {
            usize::MAX
        } else {
            flush_bytes
        };
        let mut output = budget.min(flush_bytes - (self.offset - self.flushed) as usize);
        let mut input = budget;
        let after = self.after.clone();
        let mut edits = frozen
            .range(Excluded(after.as_slice()), Unbounded)
            .peekable();
        while output > 0 {
            #[cfg(test)]
            if defect == super::checks::Defect::LevelInOneCall && matches!(self.stage, Stage::Index)
            {
                output = usize::MAX / 2;
            }
            if self.written < self.pending.len() {
                let left = &self.pending[self.written..];
                let count = output.min(left.len());
                let next = self.offset.checked_add(count as u64).ok_or(Refusal::Full)?;
                files
                    .write(self.file, self.offset, &left[..count])
                    .map_err(file_error)?;
                self.offset = next;
                self.written += count;
                output = output.saturating_sub(count);
                continue;
            }
            self.pending.clear();
            self.written = 0;
            match self.stage {
                Stage::Rows => {
                    if input == 0 {
                        break;
                    }
                    for (cursor, run) in self.cursors.iter_mut().zip(runs) {
                        cursor.load(
                            run,
                            files,
                            (Bound::Unbounded, Bound::Unbounded),
                            #[cfg(test)]
                            defect,
                        )?;
                    }
                    let held = || self.cursors.iter().filter_map(Cursor::entry);
                    let frozen = edits.peek().copied();
                    let Some(key) = held().chain(frozen).map(|(key, _)| key).min() else {
                        if !self.block.bytes.is_empty() {
                            self.queue_block()?;
                        }
                        self.stage = Stage::Index;
                        continue;
                    };
                    // The newest input that holds the key decides: the frozen memtable,
                    // then the runs newest first. `dead` is what the others hold for it.
                    let frozen = frozen.filter(|(candidate, _)| *candidate == key);
                    let mut old = held().filter(|(candidate, _)| *candidate == key);
                    let older = old.next();
                    let (value, mut dead) = match frozen {
                        Some((_, value)) => (
                            value,
                            older.map_or(0, |(_, value)| value.map_or(0, <[u8]>::len)),
                        ),
                        None => (older.and_then(|(_, value)| value), 0),
                    };
                    dead += old
                        .map(|(_, value)| value.map_or(0, <[u8]>::len))
                        .sum::<usize>();
                    #[cfg(test)]
                    let value = match (defect, frozen, older) {
                        (super::checks::Defect::KeepDeleted, Some((_, None)), Some((_, old))) => {
                            old
                        }
                        (super::checks::Defect::DropFrozen, Some((_, Some(_))), None) => None,
                        _ => value,
                    };
                    // A delete is kept while an older run may hold its key.
                    let kept = value.is_some() || !self.oldest;
                    #[cfg(test)]
                    let kept = match defect {
                        super::checks::Defect::DropFrozen => value.is_some() || frozen.is_none(),
                        super::checks::Defect::MergeDropsDelete => value.is_some(),
                        _ => kept,
                    };
                    if kept {
                        if !self.block.fits(key, value) {
                            self.queue_block()?;
                            continue;
                        }
                        self.block.push(key, value);
                        self.max_key = self.max_key.max(key.len());
                        self.rows = self.rows.checked_add(1).ok_or(Refusal::Full)?;
                        self.deletes += u64::from(value.is_none());
                    }
                    let charge = ENTRY_HEADER + key.len() + value.map_or(0, <[u8]>::len) + dead;
                    input = input.saturating_sub(charge);
                    self.after.clear();
                    self.after.extend(key);
                    let after = &self.after[..];
                    let matched: [bool; MAX_RUNS] = std::array::from_fn(
                        |at| matches!(self.cursors[at].entry(), Some((key, _)) if key == after),
                    );
                    for (cursor, matched) in self.cursors.iter_mut().zip(matched) {
                        if matched {
                            cursor.advance();
                        }
                    }
                    if frozen.is_some() {
                        edits.next();
                    }
                }
                // The leaf level, then a page of a level above for each turn of the loop,
                // so a level is written within the budget as the blocks are.
                Stage::Index => match self.tree.page(self.offset) {
                    Some(page) => self.pending = page,
                    None => {
                        let (footer, checksum) = self
                            .tree
                            .footer(
                                self.offset,
                                (self.rows, self.deletes),
                                self.max_key,
                                self.last,
                            )
                            .ok_or(Refusal::Full)?;
                        self.stage = Stage::Ready { checksum };
                        self.pending = footer;
                    }
                },
                Stage::Ready { .. } => break,
            }
        }
        if self.offset - self.flushed == flush_bytes as u64 && self.ready().is_none() {
            files.flush(self.file).map_err(file_error)?;
            self.flushed = self.offset;
        }
        Ok(())
    }

    pub(crate) fn ready(&self) -> Option<run::File> {
        match self.stage {
            Stage::Ready { checksum } if self.written == self.pending.len() => Some(run::File {
                number: self.file,
                length: self.offset,
                checksum,
            }),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Slice {
    Idle,
    More,
    Waiting,
    /// The allowance does not hold the rewrite that is owed.
    Full,
}

impl<F: FileLayer + FileInventory> WebStore<F> {
    pub(crate) fn owes_work(&self) -> bool {
        #[cfg(test)]
        if self.defect == super::checks::Defect::RewriteTooSoon && self.log.end > UNIT {
            return true;
        }
        let extent_trigger = self.options.backpressure_bytes / 4;
        #[cfg(test)]
        let extent_trigger = if self.defect == super::checks::Defect::LateExtentRewrite {
            self.options.backpressure_bytes
        } else {
            extent_trigger
        };
        #[cfg(test)]
        if self.plan.is_some() {
            return true;
        }
        self.rewrite.is_some()
            || self.retired.is_some()
            || self.uncompacted() > extent_trigger
            || self.record_rewrite_due()
            || (self.pressed && self.log.end > UNIT)
    }

    pub(crate) fn record_rewrite_due(&self) -> bool {
        let run: u64 = self.runs.iter().map(|run| run.file.length).sum();
        let record_bytes = self.log.record_bytes;
        #[cfg(test)]
        let record_bytes = if self.defect == super::checks::Defect::PaddedTrigger {
            self.log.end.saturating_sub(UNIT)
        } else {
            record_bytes
        };
        record_bytes
            > self
                .options
                .rewrite_floor
                .max(run / self.options.rewrite_ratio.get())
    }

    pub(crate) fn uncompacted(&self) -> u64 {
        self.log
            .end
            .saturating_sub(UNIT)
            .saturating_add(self.frozen_extent.saturating_sub(UNIT))
    }

    /// The writer check alone. A maintenance call makes it only before it writes, so a
    /// host makes it here before it serves a file request after one.
    pub fn claim(&mut self) -> Result<(), Refusal> {
        if self.stopped.is_none() {
            self.stopped = self.check_writer().err();
        }
        self.stopped.clone().map_or(Ok(()), Err)
    }

    pub(crate) fn maintenance_step(&mut self, force: bool) -> Result<Slice, Refusal> {
        if let Some(refusal) = &self.stopped {
            return Err(refusal.clone());
        }
        let result = self.step(force);
        self.stopped = result.as_ref().err().cloned();
        result
    }

    fn step(&mut self, force: bool) -> Result<Slice, Refusal> {
        if !force && !self.owes_work() {
            self.pressed = false;
            return Ok(Slice::Idle);
        }
        if let Some(finished) = self.retired {
            self.prune_finished()?;
            self.requests
                .finished
                .extend(finished.into_iter().flatten());
            self.retired = None;
            return Ok(if self.owes_work() {
                Slice::More
            } else {
                Slice::Idle
            });
        }
        if self.rewrite.is_none() {
            let job = self.choose();
            if job.frozen {
                return self.freeze_step(job);
            }
            // A job of runs alone freezes nothing: it takes the first file asked for ahead.
            let [output, ..] = self.requests.needed[..] else {
                return Err(Refusal::Full);
            };
            self.begin(output, self.runs[job.from].last, job);
            return Ok(Slice::More);
        }
        let rewrite = self
            .rewrite
            .as_mut()
            .ok_or_else(|| damage("missing rewrite"))?;
        let files = self.files.get_mut();
        if let Some(file) = rewrite.ready() {
            self.publish_run(file)?;
            return Ok(Slice::More);
        }
        if rewrite.offset == 0
            && !file_ready(
                files,
                rewrite.file,
                #[cfg(test)]
                self.defect,
            )?
        {
            return Ok(Slice::Waiting);
        }
        // A superseded writer's host may hold this file's number over another file.
        required_writer(
            files,
            self.state,
            #[cfg(test)]
            self.defect,
        )?;
        rewrite.slice(
            files,
            &self.runs[rewrite.job.from..rewrite.job.to],
            &self.frozen,
            self.options.slice_bytes,
            #[cfg(test)]
            self.defect,
        )?;
        #[cfg(test)]
        if self.defect == super::checks::Defect::EarlyReclaim && rewrite.ready().is_some() {
            self.requests.finished.extend(
                (self.state.frozen.into_iter()).chain(self.state.runs().map(|run| run.number)),
            );
        }
        Ok(Slice::More)
    }

    fn prune_finished(&mut self) -> Result<(), Refusal> {
        let finished = &mut self.requests.finished;
        let count = finished.len();
        if count == 0 {
            return Ok(());
        }
        // Each publication can add two finished files. Probe at most two older ones.
        let mut absent = [None; 2];
        let files = self.files.get_mut();
        let probes = count.min(absent.len());
        for (offset, missing) in absent.iter_mut().take(probes).enumerate() {
            let index = (self.finished_cursor + offset) % count;
            if super::space::present_length(files, finished[index])?.is_none() {
                *missing = Some(index);
            }
        }
        if absent[0] > absent[1] {
            absent.swap(0, 1);
        }
        for index in absent.into_iter().flatten().rev() {
            self.quota.forget_removed(finished.swap_remove(index));
        }
        self.finished_cursor = (self.finished_cursor + probes) % finished.len().max(1);
        Ok(())
    }

    /// The job maintenance starts next: the frozen memtable and every run, so the store
    /// it alone maintains keeps one run. A policy of levels replaces this choice.
    fn choose(&self) -> Job {
        #[cfg(test)]
        if let Some(job) = self.plan {
            return job;
        }
        Job::all(self.runs.len())
    }

    fn begin(&mut self, output: FileNumber, last: u64, job: Job) {
        let oldest = job.to == self.runs.len();
        self.rewrite = Some(Rewrite::new(output, last, job, oldest));
        #[cfg(test)]
        {
            self.plan = None;
        }
    }

    fn freeze_step(&mut self, job: Job) -> Result<Slice, Refusal> {
        let [file, output] = self.requests.needed[..] else {
            return Err(Refusal::Full);
        };
        // A rewrite the allowance does not hold stays owed, and nothing changes.
        let fits = self.fits([self.charge(self.log.end, 0, 0, false)[0], 0])?;
        #[cfg(test)]
        let fits = fits || self.defect == super::checks::Defect::FreezeWithoutRoom;
        if !fits {
            return Ok(Slice::Full);
        }
        let next = output.checked_add(1).ok_or(Refusal::Full)?;
        let old = self.live();
        let state = super::Manifest {
            next,
            frozen: Some(old),
            ..advance(self.state, self.state.epoch, Some(file))?
        };
        let files = self.files.get_mut();
        required_writer(
            files,
            self.state,
            #[cfg(test)]
            self.defect,
        )?;
        if !file_ready(
            files,
            file,
            #[cfg(test)]
            self.defect,
        )? {
            return Ok(Slice::Waiting);
        }
        #[cfg(test)]
        if self.defect == super::checks::Defect::StallFreeze
            && self.prepared_cut.replace(self.log.number) != Some(self.log.number)
        {
            // Separate calls require a stable cut while commits can advance it.
            return Ok(Slice::More);
        }
        let flush_old = self.log.through != self.log.number;
        #[cfg(test)]
        let flush_old = flush_old && self.defect != super::checks::Defect::FreezeWithoutOldFlush;
        let end = if flush_old {
            let end = boundary(self.log.end)?;
            files.flush(old).map_err(file_error)?;
            end
        } else {
            self.log.end
        };
        let log = log::initialize(files, file, self.state.epoch, self.log.number)?;
        #[cfg(test)]
        if self.defect == super::checks::Defect::TwoFlushSlice {
            files.flush(file).map_err(file_error)?;
        }
        // The header certifies this cut. Publish it before another append can move it.
        let publish_log = true;
        #[cfg(test)]
        let publish_log = publish_log && self.defect != super::checks::Defect::UnnamedLog;
        let slot = if publish_log {
            publish(
                files,
                self.slot,
                state,
                #[cfg(test)]
                self.defect,
            )?
        } else {
            self.slot
        };
        self.begin(output, self.log.number, job);
        self.pressed = false;
        self.frozen = std::mem::take(&mut self.rows);
        self.frozen_extent = end;
        self.state = state;
        self.slot = slot;
        self.log = log;
        self.requests.needed = vec![output];
        self.requests.needed.extend(upcoming(next, false));
        Ok(Slice::More)
    }

    fn publish_run(&mut self, file: run::File) -> Result<(), Refusal> {
        let rewrite = self
            .rewrite
            .as_mut()
            .ok_or_else(|| damage("missing rewrite"))?;
        let next = self
            .state
            .next
            .max(file.number.checked_add(1).ok_or(Refusal::Full)?);
        // The output takes its inputs' place in the list, in one publish.
        let job = rewrite.job;
        let old = self.state.runs;
        let mut runs = [None; MAX_RUNS];
        let output = [Some(file)];
        let list = old[..job.from].iter().chain(&output);
        for (place, run) in runs.iter_mut().zip(list.chain(&old[job.to..])) {
            *place = *run;
        }
        let (first, frozen) = if job.frozen {
            (rewrite.last.checked_add(1).ok_or(Refusal::Full)?, None)
        } else {
            (self.state.first, self.state.frozen)
        };
        let state = super::Manifest {
            next,
            first,
            runs,
            frozen,
            ..advance(self.state, self.state.epoch, self.state.log)?
        };
        let files = self.files.get_mut();
        required_writer(
            files,
            self.state,
            #[cfg(test)]
            self.defect,
        )?;
        if rewrite.flushed != file.length {
            let flush = true;
            #[cfg(test)]
            let flush = flush && self.defect != super::checks::Defect::RunBeforeFlush;
            #[cfg(test)]
            let flush = flush
                && !(self.defect == super::checks::Defect::PublishUnflushed
                    && files.flush(file.number).is_err());
            if flush {
                files.flush(file.number).map_err(file_error)?;
            }
            rewrite.flushed = file.length;
            return Ok(());
        }
        let slot = publish(
            files,
            self.slot,
            state,
            #[cfg(test)]
            self.defect,
        )?;
        self.requests.needed = upcoming(next, false);
        let rewrite = self
            .rewrite
            .take()
            .ok_or_else(|| damage("published run lost its index"))?;
        let shape = (rewrite.max_key, rewrite.last, rewrite.deletes);
        let run = rewrite
            .tree
            .run(file, shape, self.options.index_cache_bytes);
        let mut retired = [None; MAX_RUNS + 1];
        if job.frozen {
            // The frozen memtable is a few buffers, so it is dropped here in one step.
            retired[MAX_RUNS] = self.state.frozen;
            self.frozen = Rows::default();
            if let Some(file) = self.state.frozen {
                self.quota.retire(file, self.frozen_extent);
            }
            self.frozen_extent = 0;
        }
        for (place, old) in retired
            .iter_mut()
            .zip(self.runs.splice(job.from..job.to, [run]))
        {
            *place = Some(old.file.number);
            self.quota.retire(old.file.number, old.file.length);
        }
        self.retired = Some(retired);
        self.state = state;
        self.slot = slot;
        Ok(())
    }
}

fn file_ready(
    files: &mut (impl FileLayer + FileInventory),
    file: FileNumber,
    #[cfg(test)] defect: super::checks::Defect,
) -> Result<bool, Refusal> {
    #[cfg(test)]
    if defect == super::checks::Defect::InventoryReadiness {
        return Ok(files.present().contains(&file));
    }
    match files.len(file) {
        Ok(0) => Ok(true),
        Ok(_) => Err(damage("a requested new file is not empty")),
        Err(exact_store_files::Refusal::NotFound) => Ok(false),
        Err(error) => Err(file_error(error)),
    }
}

pub(crate) fn upcoming(next: FileNumber, rewriting: bool) -> Vec<FileNumber> {
    if rewriting {
        let mut needed = vec![next];
        if let Some(future) = next.checked_add(1) {
            needed.extend(upcoming(future, false));
        }
        return needed;
    }
    // The high-water mark must fit after reserving both file numbers.
    if next.checked_add(2).is_some() {
        return vec![next, next + 1];
    }
    Vec::new()
}
