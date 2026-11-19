use super::format::{boundary, damage, file_error, header, Checksum, ENTRY_HEADER, UNIT};
use super::run::{self, BlockBuilder, Cursor, Index, Run};
use super::{advance, log, publish, required_writer, Rows, WebStore};
use exact_store_api::Refusal;
use exact_store_files::{FileInventory, FileLayer, FileNumber};
use std::ops::Bound::{Excluded, Unbounded};

const RUN_FLUSH_BYTES: usize = 1 << 20;

enum Stage {
    Rows,
    Index,
    Footer { index_at: u64, index_len: u32 },
    Ready { checksum: u32 },
}

pub(crate) struct Rewrite {
    pub(crate) file: FileNumber,
    pub(crate) offset: u64,
    last: u64,
    rows: u64,
    max_key: usize,
    flushed: u64,
    stage: Stage,
    after: Vec<u8>,
    cursor: Cursor,
    block: BlockBuilder,
    index: Index,
    index_checksum: Checksum,
    pending: Vec<u8>,
    written: usize,
}

impl Rewrite {
    pub(crate) fn new(file: FileNumber, last: u64) -> Self {
        Self {
            file,
            last,
            rows: 0,
            max_key: 0,
            flushed: 0,
            offset: 0,
            stage: Stage::Rows,
            after: Vec::new(),
            cursor: Cursor::new(0..usize::MAX, false),
            block: BlockBuilder::default(),
            index: Index::default(),
            index_checksum: Checksum::default(),
            pending: header(3),
            written: 0,
        }
    }

    fn queue_block(&mut self) -> Result<(), Refusal> {
        let previous = self.index.encoded().len();
        self.pending = std::mem::take(&mut self.block).finish(self.offset, &mut self.index)?;
        self.index_checksum
            .update(&self.index.encoded()[previous..]);
        Ok(())
    }

    fn slice(
        &mut self,
        files: &mut impl FileLayer,
        run: Option<&Run>,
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
            self.cursor.advance();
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
            .map
            .range::<[u8], _>((Excluded(after.as_slice()), Unbounded))
            .peekable();
        while output > 0 {
            let pending = match self.stage {
                Stage::Footer { .. } => self.index.encoded(),
                _ => &self.pending,
            };
            if self.written < pending.len() {
                let left = &pending[self.written..];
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
                    if let Some(run) = run {
                        self.cursor.load(run, |index| {
                            run.read_block(
                                files,
                                index,
                                #[cfg(test)]
                                defect,
                            )
                        })?;
                    }
                    let old = self.cursor.entry();
                    let frozen = edits
                        .peek()
                        .map(|(key, value)| (key.as_slice(), value.as_deref()));
                    let key = match (old.map(|(key, _)| key), frozen.map(|(key, _)| key)) {
                        (Some(a), Some(b)) => a.min(b),
                        (Some(key), None) | (None, Some(key)) => key,
                        (None, None) => {
                            if !self.block.bytes.is_empty() {
                                self.queue_block()?;
                            }
                            self.stage = Stage::Index;
                            continue;
                        }
                    };
                    let old = old.filter(|(candidate, _)| *candidate == key);
                    let frozen = frozen.filter(|(candidate, _)| *candidate == key);
                    let value = match frozen {
                        Some((_, value)) => value,
                        None => old.map(|(_, value)| value),
                    };
                    #[cfg(test)]
                    let value = match (defect, frozen, old) {
                        (super::checks::Defect::KeepDeleted, Some((_, None)), Some((_, old))) => {
                            Some(old)
                        }
                        (super::checks::Defect::DropFrozen, Some((_, Some(_))), None) => None,
                        _ => value,
                    };
                    if let Some(value) = value {
                        if !self.block.fits(key, value) {
                            self.queue_block()?;
                            continue;
                        }
                        self.block.push(key, value);
                        self.max_key = self.max_key.max(key.len());
                        self.rows = self.rows.checked_add(1).ok_or(Refusal::Full)?;
                    }
                    let charge = ENTRY_HEADER
                        + key.len()
                        + value.map_or(0, <[u8]>::len)
                        + old
                            .filter(|_| frozen.is_some())
                            .map_or(0, |(_, value)| value.len());
                    input = input.saturating_sub(charge);
                    self.after.clear();
                    self.after.extend(key);
                    if old.is_some() {
                        self.cursor.advance();
                    }
                    if frozen.is_some() {
                        edits.next();
                    }
                }
                Stage::Index => {
                    let index_len = self.index.seal(self.index_checksum.finish())?;
                    self.stage = Stage::Footer {
                        index_at: self.offset,
                        index_len,
                    };
                }
                Stage::Footer {
                    index_at,
                    index_len,
                } => {
                    let (footer, checksum) =
                        run::footer(index_at, index_len, self.rows, self.max_key, self.last);
                    self.stage = Stage::Ready { checksum };
                    self.pending = footer;
                }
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

pub(crate) struct Retired {
    pub(crate) files: [Option<FileNumber>; 2],
    rows: Rows,
}

impl Retired {
    fn slice(&mut self, mut budget: usize) -> bool {
        while budget > 0 {
            if let Some((key, value)) = self.rows.map.pop_first() {
                budget =
                    budget.saturating_sub(ENTRY_HEADER + key.len() + value.map_or(0, |v| v.len()));
            } else {
                break;
            }
        }
        self.rows.map.is_empty()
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
        self.rewrite.is_some()
            || self.retired.is_some()
            || self.uncompacted() > extent_trigger
            || self.record_rewrite_due()
            || (self.pressed && self.log.end > UNIT)
    }

    pub(crate) fn record_rewrite_due(&self) -> bool {
        let run = self.run.as_ref().map_or(0, |run| run.file.length);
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
        if let Some(retired) = &mut self.retired {
            if retired.slice(self.options.slice_bytes) {
                let finished = retired.files;
                self.prune_finished()?;
                self.requests
                    .finished
                    .extend(finished.into_iter().flatten());
                self.retired = None;
            }
            return Ok(if self.owes_work() {
                Slice::More
            } else {
                Slice::Idle
            });
        }
        if self.rewrite.is_none() {
            return self.freeze_step();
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
        rewrite.slice(
            files,
            self.run.as_ref(),
            &self.frozen,
            self.options.slice_bytes,
            #[cfg(test)]
            self.defect,
        )?;
        #[cfg(test)]
        if self.defect == super::checks::Defect::EarlyReclaim && rewrite.ready().is_some() {
            self.requests.finished.extend(
                [self.state.frozen, self.state.run.map(|run| run.number)]
                    .into_iter()
                    .flatten(),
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

    fn freeze_step(&mut self) -> Result<Slice, Refusal> {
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
        self.rewrite = Some(Rewrite::new(output, self.log.number));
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
        let state = super::Manifest {
            next,
            first: rewrite.last.checked_add(1).ok_or(Refusal::Full)?,
            run: Some(file),
            frozen: None,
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
        self.run = Some(Run {
            file,
            index: rewrite.index,
            max_key: rewrite.max_key,
        });
        self.retired = Some(Retired {
            files: [self.state.frozen, self.state.run.map(|run| run.number)],
            rows: std::mem::take(&mut self.frozen),
        });
        if let Some(file) = self.state.frozen {
            self.quota.retire(file, self.frozen_extent);
        }
        if let Some(old_run) = self.state.run {
            self.quota.retire(old_run.number, old_run.length);
        }
        self.frozen_extent = 0;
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
