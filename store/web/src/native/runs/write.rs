//! What a job writes (LLP 1172.026.004.002.000 §2.1 to §2.3, §2.6): the freeze, format 1's;
//! the job, its components walked by the plan and cut by the cutter; each written part as
//! format 1's run image; the output's table; and the publication, which syncs each run
//! file the job appended to and then writes the root slot.
#[cfg(test)]
use crate::checks::Defect;
use crate::format::{boundary, file_error, header, ENTRY_HEADER, UNIT};
use crate::maintenance::Job;
use crate::run::{BlockBuilder, Tree, BLOCK_BYTES};
use crate::{advance, log, manifest, publish, required_writer, Manifest, WebStore};
use exact_store_api::Refusal;
use exact_store_files::{FileInventory, FileLayer};
use std::collections::VecDeque;
use std::rc::Rc;

use super::super::parts::table::{Table, PAGE};
use super::super::parts::{Cutter, Limits, Out, Part, Plan, Source, Step};
use super::read::{Chain, PageIo};
use super::{ready, Frozen, Layout, Parts, Run, RunFile, RunFiles};

/// What a byte appended is for, as the counts read it.
#[derive(Clone, Copy)]
pub(crate) enum Cause {
    Part,
    Table,
}

/// A leaf entry's bytes before its key: its length, offset, block length and filter.
const LEAF: usize = 30;
const CHECKSUM: usize = 4;

/// Format 1's freeze: the live log is named frozen under a fresh log, in one publication.
/// `false` where the fresh log is not yet created.
pub(crate) fn freeze<F: FileLayer + FileInventory>(s: &mut WebStore<F>) -> Result<bool, Refusal> {
    let (file, Some(next)) = (s.ahead, s.ahead.checked_add(2)) else {
        return Err(Refusal::Full);
    };
    let old = s.live();
    let state = Manifest {
        next,
        frozen: Some(old),
        ..advance(s.state, s.state.epoch, Some(file))?
    };
    let files = s.files.get_mut();
    required_writer(
        files,
        s.state,
        #[cfg(test)]
        s.defect,
    )?;
    if !ready(files, file)? {
        s.requests.needed = vec![file];
        return Ok(false);
    }
    let end = if s.log.through != s.log.number {
        let end = boundary(s.log.end)?;
        files.flush(old).map_err(file_error)?;
        end
    } else {
        s.log.end
    };
    let log = log::initialize(files, file, s.state.epoch, s.log.number)?;
    s.slot = publish(
        files,
        s.slot,
        state,
        #[cfg(test)]
        s.defect,
    )?;
    s.written.1 += UNIT + manifest::MAX_BYTES as u64;
    s.pressed = false;
    s.frozen = std::mem::take(&mut s.rows);
    s.frozen_extent = end;
    s.frozen_records = s.log.record_bytes;
    s.state = state;
    s.log = log;
    s.ahead = file + 1;
    s.requests.needed = vec![s.ahead];
    Ok(true)
}

/// Where a job's bytes go: the open run file from the next tear unit past its published
/// end, and a fresh file before an append would carry it past 16 MiB.
pub(crate) struct Appends {
    file: u32,
    end: u64,
    /// The files this job appended to, each with the end of what it appended, which its
    /// publication syncs; and the files it created.
    pub(crate) touched: Vec<(u32, u64)>,
    created: Vec<u32>,
    ahead: u32,
    pub(crate) written: [u64; 2],
    seal: u64,
}

impl Appends {
    /// Appends `bytes`, beginning a fresh run file where the open one would pass 16 MiB,
    /// and answers their place.
    pub(crate) fn append<F: FileLayer + RunFiles>(
        &mut self,
        files: &mut F,
        bytes: &[u8],
        cause: Cause,
    ) -> Result<(u32, u64), Refusal> {
        if self.file == 0 || (self.end + bytes.len() as u64 > self.seal && self.end > UNIT) {
            let number = self.ahead;
            self.ahead = number.checked_add(1).ok_or(Refusal::Full)?;
            files.create_run(number).map_err(file_error)?;
            self.created.push(number);
            (self.file, self.end) = (number, UNIT);
        }
        let (file, at) = (self.file, self.end);
        crate::write_span!(Write, bytes.len(), files.write(file, at, bytes)).map_err(file_error)?;
        self.end = at + bytes.len() as u64;
        match self.touched.iter_mut().find(|(f, _)| *f == file) {
            Some((_, end)) => *end = self.end,
            None => self.touched.push((file, self.end)),
        }
        self.written[cause as usize] += bytes.len() as u64;
        Ok((file, at))
    }
}

/// A row the cutter has been given and the writer holds until its part is decided.
struct Row {
    key: Vec<u8>,
    value: Option<Vec<u8>>,
    hash: Option<u32>,
    charge: u64,
}

/// The marginal encoded bytes of a row in the part being written: its entry, and where it
/// begins a block, the block's checksum and its leaf entry.
#[derive(Default)]
struct Charge {
    used: usize,
}

impl Charge {
    fn of(&mut self, key: &[u8], value: Option<&[u8]>) -> u64 {
        let entry = ENTRY_HEADER + key.len() + value.map_or(0, <[u8]>::len);
        if self.used == 0 || self.used + entry + CHECKSUM > BLOCK_BYTES {
            self.used = entry;
            (entry + CHECKSUM + LEAF + key.len()) as u64
        } else {
            self.used += entry;
            entry as u64
        }
    }
}

/// A part being encoded as format 1's run image: header, blocks, index and footer, with
/// offsets from its own start.
pub(crate) struct Encoder {
    bytes: Vec<u8>,
    block: BlockBuilder,
    tree: Tree,
    wide: Rc<crate::format::Wide>,
    part: Part,
    max_key: usize,
    /// The deletes at the end so far, and whether a put has been seen.
    run: u64,
    put: bool,
}

impl Encoder {
    pub(crate) fn new(wide: Rc<crate::format::Wide>) -> Self {
        let mut tree = Tree::default();
        tree.wide = Some(wide.clone());
        Self {
            bytes: header(3),
            block: BlockBuilder::default(),
            tree,
            wide,
            part: Part::default(),
            max_key: 0,
            run: 0,
            put: false,
        }
    }

    fn end_block(&mut self) -> Result<(), Refusal> {
        if !self.block.bytes.is_empty() {
            let at = self.bytes.len() as u64;
            let block = std::mem::take(&mut self.block);
            let bytes = block.finish(at, &mut self.tree, Some(&self.wide))?;
            self.bytes.extend(bytes);
        }
        Ok(())
    }

    pub(crate) fn push(
        &mut self,
        key: &[u8],
        value: Option<&[u8]>,
        hash: Option<u32>,
    ) -> Result<(), Refusal> {
        if !self.block.fits(key, value) {
            self.end_block()?;
        }
        self.block.push(key, value, hash, Some(&self.wide));
        if self.part.rows == 0 {
            self.part.first = key.to_vec();
        }
        self.part.last.clear();
        self.part.last.extend_from_slice(key);
        self.part.rows += 1;
        self.max_key = self.max_key.max(key.len());
        if value.is_none() {
            self.part.deletes += 1;
            self.run += 1;
            self.part.stretch = self.part.stretch.max(self.run);
            if !self.put {
                self.part.leading_deletes = self.run;
            }
        } else {
            (self.run, self.put) = (0, true);
        }
        Ok(())
    }

    /// The part's bytes, and the part as a table lists it but for its place.
    pub(crate) fn finish(mut self, last: u64) -> Result<(Vec<u8>, Part), Refusal> {
        self.end_block()?;
        loop {
            let at = self.bytes.len() as u64;
            match self.tree.page(at) {
                Some(page) => self.bytes.extend(page),
                None => break,
            }
        }
        let shape = (self.part.rows, self.part.deletes);
        let at = self.bytes.len() as u64;
        let (footer, checksum) = self
            .tree
            .footer(at, shape, self.max_key, last)
            .ok_or(Refusal::Full)?;
        self.bytes.extend(footer);
        self.part.trailing_deletes = self.run;
        self.part.length = u32::try_from(self.bytes.len()).map_err(|_| Refusal::Full)?;
        self.part.checksum = checksum;
        Ok((self.bytes, self.part))
    }
}

impl Parts {
    /// Runs `job` whole and publishes its output in place of its inputs.
    pub(crate) fn run_job<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
        job: Job,
    ) -> Result<(), Refusal> {
        let files = s.files.get_mut();
        required_writer(
            files,
            s.state,
            #[cfg(test)]
            s.defect,
        )?;
        for at in 0..self.list.len() {
            self.load(files, at)?;
        }
        let lists: Vec<Rc<Vec<Part>>> = (0..self.list.len())
            .map(|at| self.list[at].held.borrow().clone().expect("a loaded run"))
            .collect();
        let frozen = job.frozen.then(|| Frozen::of(&s.frozen));
        let last = if job.frozen { self.frozen_last } else { None };
        let last = last.unwrap_or(0);
        #[cfg(any(test, feature = "observe"))]
        let kind = self.kind(job, &s.options);
        let open = self.open.and_then(|n| self.files.get(&n));
        #[cfg(any(test, feature = "observe"))]
        let open = open.filter(|_| self.seed != super::Seed::FreshFile);
        let (file, end) = match open {
            Some(f) => (f.number, self.start(f.end)),
            None => (0, 0),
        };
        let mut out = Appends {
            file,
            end,
            touched: Vec::new(),
            created: Vec::new(),
            ahead: s.ahead,
            written: [0; 2],
            seal: self.seal,
        };
        let output = self.write(files, &lists, job, frozen.as_ref(), last, &mut out)?;
        #[cfg(any(test, feature = "observe"))]
        {
            let floor = Limits::default().floor - 128;
            let mut seen = Vec::new();
            let mut counts = self.counts.get();
            for part in output.iter().filter(|p| u64::from(p.length) < floor) {
                let family = self.families.of(&part.first);
                match seen.contains(&family) {
                    true => counts.short += 1,
                    false => seen.push(family),
                }
            }
            self.counts.set(counts);
        }
        // The output's table, whole; pages appended after its parts.
        let root = {
            let io = PageIo {
                parts: self,
                files,
                out: Some(&mut out),
            };
            Table::new(io).rewrite(None, &[], &output)?
        };
        // The table's pages may begin a file too; the next file the host makes follows both.
        s.ahead = out.ahead;
        s.requests.needed = vec![s.ahead];
        for &number in &out.created {
            let file = RunFile {
                number,
                end: 16,
                referenced: 0,
            };
            self.files.insert(number, file);
        }
        let gone: Vec<(u32, u64)> = lists[job.from..job.to]
            .iter()
            .flat_map(|list| list.iter().map(|p| (p.file, p.offset)))
            .collect();
        let run = match root {
            Some(root) => {
                let io = PageIo {
                    parts: self,
                    files,
                    out: None,
                };
                let sums = Table::new(io).sums(root)?;
                Some(Run::new(root, sums, Some(output)))
            }
            None => None,
        };
        let inputs: Vec<Run> = self.list.splice(job.from..job.to, run).collect();
        drop(inputs);
        self.forget(&gone);
        if out.file != 0 {
            self.open = Some(out.file);
        }
        self.publish(s, &out, job)?;
        s.written.1 += out.written[0] + out.written[1];
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.written[kind] += out.written[0];
            counts.written[4] += out.written[1];
            counts.jobs[kind] += 1;
            counts.largest = counts.largest.max(out.written[0] + out.written[1]);
            self.counts.set(counts);
        }
        Ok(())
    }

    /// Flush, join, level merge or merge into the oldest run, as the counts index them.
    #[cfg(any(test, feature = "observe"))]
    fn kind(&self, job: Job, options: &crate::Options) -> usize {
        if job.frozen {
            0
        } else if job.to == self.list.len() {
            3
        } else if (self.list[job.from..job.to].iter()).all(|r| Self::level(r, options) == 0) {
            1
        } else {
            2
        }
    }

    /// Where the next append to a file begins: the next tear unit past its published end.
    fn start(&self, end: u64) -> u64 {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::AppendBelowEnd {
            return end / UNIT * UNIT;
        }
        end.next_multiple_of(UNIT)
    }

    /// The job's output parts, in key order: each component of the plan, rewritten through
    /// the cutter or moved.
    fn write<F: FileLayer + RunFiles>(
        &mut self,
        files: &mut F,
        lists: &[Rc<Vec<Part>>],
        job: Job,
        frozen: Option<&Frozen<'_>>,
        last: u64,
        out: &mut Appends,
    ) -> Result<Vec<Part>, Refusal> {
        let inputs: Vec<&[Part]> = lists[job.from..job.to].iter().map(|l| &l[..]).collect();
        let older: Vec<&[Part]> = lists[job.to..].iter().map(|l| &l[..]).collect();
        let families = self.families.clone();
        let log = frozen.map(|f| f as &dyn super::super::parts::Keys);
        let mut plan = Plan::new(log, &inputs, &families);
        #[cfg(any(test, feature = "observe"))]
        {
            plan.seed = match self.seed {
                super::Seed::RewriteAll => super::super::parts::Seed::RewriteAll,
                _ => super::super::parts::Seed::None,
            };
        }
        let mut cutter = Cutter::new(Limits::default(), &families, &older);
        #[cfg(any(test, feature = "observe"))]
        {
            cutter.seed = match self.seed {
                super::Seed::NoGapCut => super::super::parts::Seed::NoGapCut,
                _ => super::super::parts::Seed::None,
            };
        }
        let mut writer = Writer {
            held: VecDeque::new(),
            output: Vec::new(),
            charge: Charge::default(),
            family: usize::MAX,
            last,
        };
        loop {
            let remain = |part: &Part| overlaps(&older, part);
            let Some(step) = plan.next(remain) else { break };
            match step {
                Step::Move(input, index) => {
                    #[cfg(any(test, feature = "observe"))]
                    if self.seed == super::Seed::CopyMove {
                        let rows = self.rows(files, &[inputs[input][index].clone()])?;
                        for (key, value, hash) in rows {
                            writer.row(&mut cutter, &families, key, value, hash);
                        }
                        self.drain(files, &inputs, &mut cutter, &mut writer, out)?;
                        continue;
                    }
                    cutter.moved(input, index, &inputs[input][index]);
                }
                Step::Rewrite { log, parts } => {
                    let rows = self.merge(files, frozen, log, &inputs, &parts)?;
                    for (key, value, hash) in rows {
                        if value.is_none() && !self.may_hold(files, job.to, &key)? {
                            continue;
                        }
                        writer.row(&mut cutter, &families, key, value, hash);
                    }
                }
            }
            self.drain(files, &inputs, &mut cutter, &mut writer, out)?;
        }
        cutter.finish();
        self.drain(files, &inputs, &mut cutter, &mut writer, out)?;
        Ok(writer.output)
    }

    /// Writes the parts the cutter has decided.
    fn drain<F: FileLayer + RunFiles>(
        &mut self,
        files: &mut F,
        inputs: &[&[Part]],
        cutter: &mut Cutter<'_>,
        writer: &mut Writer,
        out: &mut Appends,
    ) -> Result<(), Refusal> {
        while let Some(decided) = cutter.take() {
            match decided {
                Out::Move(input, index) => {
                    writer.output.push(inputs[input][index].clone());
                    self.count_part(1);
                }
                Out::Write { from, split } => {
                    let mut members: Vec<Vec<Row>> = Vec::new();
                    for source in from {
                        members.push(match source {
                            Source::Rows(n) => writer.held.drain(..n).collect(),
                            Source::Part(input, index) => {
                                let part = inputs[input][index].clone();
                                let mut charge = Charge::default();
                                let rows = self.rows(files, &[part])?;
                                rows.into_iter()
                                    .map(|(key, value, hash)| Row {
                                        charge: charge.of(&key, value.as_deref()),
                                        key,
                                        value,
                                        hash,
                                    })
                                    .collect()
                            }
                        });
                    }
                    let mut cut = split;
                    let mut encoder = Encoder::new(self.wide.clone());
                    let (mut seen, mut charged) = (0, 0);
                    for member in members {
                        encoder.end_block()?;
                        for row in member {
                            if cut.is_some_and(|split| seen >= split) && encoder.part.rows > 0 {
                                cut = None;
                                let done = std::mem::replace(
                                    &mut encoder,
                                    Encoder::new(self.wide.clone()),
                                );
                                self.place(files, out, done, writer, charged)?;
                                charged = 0;
                            }
                            (seen, charged) = (seen + row.charge, charged + row.charge);
                            encoder.push(&row.key, row.value.as_deref(), row.hash)?;
                        }
                    }
                    if encoder.part.rows > 0 {
                        self.place(files, out, encoder, writer, charged)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn place<F: FileLayer + RunFiles>(
        &mut self,
        files: &mut F,
        out: &mut Appends,
        encoder: Encoder,
        writer: &mut Writer,
        _charged: u64,
    ) -> Result<(), Refusal> {
        let (bytes, mut part) = encoder.finish(writer.last)?;
        (part.file, part.offset) = out.append(files, &bytes, Cause::Part)?;
        writer.output.push(part);
        self.count_part(0);
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.slack = counts.slack.max(_charged as i64 - bytes.len() as i64);
            self.counts.set(counts);
        }
        Ok(())
    }

    #[inline]
    fn count_part(&self, _kind: usize) {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.parts[_kind] += 1;
            self.counts.set(counts);
        }
    }

    /// Every row of `parts`, which follow one another in key order.
    fn rows<F: FileLayer + RunFiles>(
        &self,
        files: &mut F,
        parts: &[Part],
    ) -> Result<Vec<(Vec<u8>, Option<Vec<u8>>, Option<u32>)>, Refusal> {
        let mut chain = Chain::whole(parts.to_vec(), 256 << 10);
        let unbounded = (std::ops::Bound::Unbounded, std::ops::Bound::Unbounded);
        let mut rows = Vec::new();
        loop {
            chain.fill(self, files, unbounded)?;
            let Some((key, value)) = chain.entry() else {
                break;
            };
            rows.push((key.to_vec(), value.map(<[u8]>::to_vec), chain.hash()));
            chain.advance();
        }
        Ok(rows)
    }

    /// The rows of a component, newest version of each key winning: the frozen log's keys
    /// `log`, then the parts of each input, newest input first.
    fn merge<F: FileLayer + RunFiles>(
        &self,
        files: &mut F,
        frozen: Option<&Frozen<'_>>,
        log: std::ops::Range<usize>,
        inputs: &[&[Part]],
        parts: &[(usize, usize)],
    ) -> Result<Vec<(Vec<u8>, Option<Vec<u8>>, Option<u32>)>, Refusal> {
        let mut sources: Vec<VecDeque<(Vec<u8>, Option<Vec<u8>>, Option<u32>)>> = Vec::new();
        if let Some(frozen) = frozen {
            let rows = frozen.0[log].iter();
            sources.push(
                rows.map(|(k, v)| (k.to_vec(), v.map(<[u8]>::to_vec), None))
                    .collect(),
            );
        }
        let mut at = 0;
        while at < parts.len() {
            let input = parts[at].0;
            let mut list = Vec::new();
            while at < parts.len() && parts[at].0 == input {
                list.push(inputs[input][parts[at].1].clone());
                at += 1;
            }
            sources.push(self.rows(files, &list)?.into());
        }
        let mut merged = Vec::new();
        loop {
            let least = sources
                .iter()
                .filter_map(|source| source.front().map(|row| &row.0))
                .min()
                .cloned();
            let Some(least) = least else { break };
            let mut winner = None;
            for source in &mut sources {
                if source.front().is_some_and(|row| row.0 == least) {
                    let row = source.pop_front().expect("a row");
                    winner.get_or_insert(row);
                }
            }
            merged.push(winner.expect("a winner"));
        }
        Ok(merged)
    }

    /// Syncs each run file the job appended to, then writes and syncs the root slot naming
    /// the list; then hands the host the files no root reaches.
    fn publish<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
        out: &Appends,
        job: Job,
    ) -> Result<(), Refusal> {
        let files = s.files.get_mut();
        #[cfg(any(test, feature = "observe"))]
        let early = self.seed == super::Seed::SlotBeforeSync;
        #[cfg(not(any(test, feature = "observe")))]
        let early = false;
        if !early {
            for &(file, _) in &out.touched {
                crate::write_span!(Sync, 0, files.flush(file)).map_err(file_error)?;
            }
        }
        for &(file, end) in &out.touched {
            if let Some(f) = self.files.get_mut(&file) {
                f.end = end;
            }
        }
        self.reference(files)?;
        let (state, retired) = if job.frozen {
            self.commit = self.frozen_last.take().unwrap_or(self.commit);
            let state = Manifest {
                frozen: None,
                ..advance(s.state, s.state.epoch, s.state.log)?
            };
            (state, s.state.frozen)
        } else {
            (advance(s.state, s.state.epoch, s.state.log)?, None)
        };
        let slot = 1 - s.slot;
        manifest::write(files, slot, state)?;
        // A file nothing reaches leaves the layout that retires it.
        let open = self.open;
        let dead: Vec<u32> = self
            .files
            .values()
            .filter(|f| f.referenced == 0 && Some(f.number) != open)
            .map(|f| f.number)
            .collect();
        let layout = Layout {
            tables: self.list.iter().map(|run| run.root).collect(),
            files: (self.files.values().copied())
                .filter(|f| !dead.contains(&f.number))
                .collect(),
            commit: self.commit,
        };
        files.publish_layout(&layout, slot).map_err(file_error)?;
        if early {
            for &(file, _) in &out.touched {
                files.flush(file).map_err(file_error)?;
            }
        }
        s.state = state;
        s.slot = slot;
        s.written.1 += PAGE as u64;
        if job.frozen {
            s.frozen = Default::default();
            (s.frozen_extent, s.frozen_records) = (0, 0);
        }
        for number in &dead {
            self.files.remove(number);
            self.pages
                .borrow_mut()
                .retain(|place, _| place.0 != *number);
        }
        s.requests.finished.extend(retired.into_iter().chain(dead));
        Ok(())
    }

    /// Each run file's referenced bytes: the parts and table pages the list reaches in it.
    fn reference<F: FileLayer + RunFiles>(&mut self, files: &mut F) -> Result<(), Refusal> {
        for f in self.files.values_mut() {
            f.referenced = 0;
        }
        let mut reached = Vec::new();
        for at in 0..self.list.len() {
            let parts = self.load(files, at)?;
            reached.extend(parts.iter().map(|p| (p.file, u64::from(p.length))));
            let io = PageIo {
                parts: self,
                files,
                out: None,
            };
            let pages = Table::new(io).pages(self.list[at].root)?;
            reached.extend(pages.iter().map(|r| (r.file, PAGE as u64)));
        }
        for (file, bytes) in reached {
            let f = self.files.get_mut(&file).ok_or_else(|| {
                crate::format::damage("a table names a run file the layout does not list")
            })?;
            f.referenced += bytes;
        }
        Ok(())
    }
}

/// Whether a part of a run older than the output lies within `part`'s interval, so its
/// deletes may hide a key there.
fn overlaps(older: &[&[Part]], part: &Part) -> bool {
    older.iter().any(|list| {
        let at = list.partition_point(|p| p.last < part.first);
        list.get(at).is_some_and(|p| p.first <= part.last)
    })
}

/// The rows given to the cutter and not yet written, and the parts written so far.
struct Writer {
    held: VecDeque<Row>,
    output: Vec<Part>,
    charge: Charge,
    family: usize,
    last: u64,
}

impl Writer {
    fn row(
        &mut self,
        cutter: &mut Cutter<'_>,
        families: &super::super::parts::Families,
        key: Vec<u8>,
        value: Option<Vec<u8>>,
        hash: Option<u32>,
    ) {
        let family = families.of(&key);
        if family != self.family {
            (self.family, self.charge) = (family, Charge::default());
        }
        let charge = self.charge.of(&key, value.as_deref());
        cutter.row(&key, charge);
        self.held.push_back(Row {
            key,
            value,
            hash,
            charge,
        });
    }
}
