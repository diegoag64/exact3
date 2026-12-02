//! One job holds appends past published ends (LLP 1172.026.004.002.003 §9, C6).
//!
//! A job decides what it appends as it did when it published at once: a flush whole, and a
//! merge, a cleaning or a relocation in slices of 3 MiB, each stopping at a part's end, so
//! every publication writes what it wrote before and no more. What it decides up front it
//! decides in the call that begins it; its reading and building go on across calls (`walk`,
//! `relocate`), each call reading and building until the writes it holds reach its appends
//! or it has read three times them, and a part or value it copies is read by the call that
//! appends it. Each call appends at most 512 KiB of the held writes, ending at the end of a
//! part or page, a value cut where the call's bytes end, so its appends are those of the
//! job built whole. The call after the last append syncs the files the job appended to; the
//! next writes the root and hands back the files it retires. A pointer is so published only
//! once its value is whole.
//!
//! The layout the job makes is kept aside while it builds and until its root is written,
//! and every read, every admission and every other step meanwhile sees the newest root's.
//! No other job starts while one holds appends, and nothing is staged: a flush that falls
//! due waits for the holder's root. A freeze, which appends to no run file, still runs. A
//! call refused before its first visible write discards the holder: its layout and its
//! work are dropped, every file it appended to that a root names is sealed with its tail
//! dead at its physical length and synced before the next root names it, a staged spare it
//! first used goes back to the host for removal, and the next job begins from the newest
//! root. A session that ends while a job holds leaves the same tails.
use super::list::Tree;
use super::relocate::Relocating;
use super::slice::Merging;
use super::spare::Stream;
use super::{Layout, Parts, Run, RunFile, RunFiles};
use crate::format::{file_error, UNIT};
use crate::maintenance::Job;
use crate::{advance, manifest, required_writer, Manifest, WebStore};
use exact_store_api::Refusal;
use exact_store_files::{FileInventory, FileLayer};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

/// The most one call appends before it ends at a part's end; a value is cut here.
pub const SLICE: u64 = 512 << 10;

/// A write a job made that no call has appended yet: its file, offset and bytes, and
/// whether it is a value, which a call may cut; or bytes to copy, read by the call that
/// appends them.
pub(crate) struct Write {
    file: u32,
    at: u64,
    bytes: Vec<u8>,
    value: bool,
    copy: Option<Copy>,
}

/// Bytes a write copies from a run file the published root names: a part's, read as they
/// lie, or a value's by its pointer, its checksum compared.
#[derive(Clone, Copy)]
pub(crate) enum Copy {
    Part { file: u32, offset: u64, length: u64 },
    Value(super::values::Pointer),
}

impl Copy {
    fn file(self) -> u32 {
        match self {
            Self::Part { file, .. } => file,
            Self::Value(pointer) => pointer.file,
        }
    }
}

impl Write {
    fn len(&self) -> u64 {
        match &self.copy {
            Some(Copy::Part { length, .. }) => *length,
            Some(Copy::Value(pointer)) => u64::from(pointer.length),
            None => self.bytes.len() as u64,
        }
    }

    fn takes(&self, remaining: u64) -> u64 {
        let length = self.len();
        if self.value {
            length.min(remaining)
        } else {
            length
        }
    }
}

/// The writes jobs hold, in the order they made them; the bytes they append, copies
/// counted at their length; and the bytes they keep in memory, a copy's once it is read.
#[derive(Default)]
pub(crate) struct Queue {
    writes: VecDeque<Write>,
    bytes: u64,
    memory: u64,
    /// Every byte ever built to append, a copy's once it is read, as the counts read what a
    /// call built.
    #[cfg(any(test, feature = "observe"))]
    pushed: u64,
}

pub(crate) type Writes = Rc<RefCell<Queue>>;

impl Queue {
    pub(crate) fn is_empty(&self) -> bool {
        self.writes.is_empty()
    }

    /// Every byte ever built.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn pushed(&self) -> u64 {
        self.pushed
    }

    /// The bytes held and not yet appended.
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The bytes held in memory.
    pub(crate) fn memory(&self) -> u64 {
        self.memory
    }

    fn clear(&mut self) -> Vec<Write> {
        (self.bytes, self.memory) = (0, 0);
        self.writes.drain(..).collect()
    }

    fn push(&mut self, write: Write) {
        self.charge(write.len(), write.bytes.len() as u64);
        self.writes.push_back(write);
    }

    fn charge(&mut self, bytes: u64, memory: u64) {
        self.bytes += bytes;
        self.memory += memory;
        #[cfg(any(test, feature = "observe"))]
        {
            self.pushed += memory;
        }
    }

    /// Takes `take` bytes from the front write, the whole of it where that is its length.
    fn take_front(&mut self, take: u64) {
        let write = self.writes.front_mut().expect("a held write");
        self.bytes -= take;
        self.memory -= take;
        if take == write.bytes.len() as u64 {
            self.writes.pop_front();
        } else {
            write.at += take;
            write.bytes.drain(..take as usize);
        }
    }
}

/// Holds `bytes` at `at` of `file` for the calls that append them.
pub(crate) fn hold(writes: &Writes, file: u32, at: u64, bytes: &[u8], value: bool) {
    let mut queue = writes.borrow_mut();
    let length = bytes.len() as u64;
    // Both appends can be cut at the same byte boundary in a slice.
    if let Some(last) = queue.writes.back_mut().filter(|last| {
        value
            && last.value
            && last.copy.is_none()
            && last.file == file
            && last.at + last.len() == at
            && last.len() + length <= SLICE
    }) {
        let capacity = last.bytes.capacity();
        if capacity > SLICE as usize / 2 && capacity < last.bytes.len() + bytes.len() {
            last.bytes.reserve_exact(SLICE as usize - last.bytes.len());
        }
        last.bytes.extend_from_slice(bytes);
        queue.charge(length, length);
        return;
    }
    queue.push(Write {
        file,
        at,
        bytes: bytes.to_vec(),
        value,
        copy: None,
    });
}

/// Holds a copy of `length` bytes to `at` of `file`, read by the call that appends it.
pub(crate) fn hold_copy(writes: &Writes, file: u32, at: u64, copy: Copy, value: bool) {
    (writes.borrow_mut()).push(Write {
        file,
        at,
        bytes: Vec::new(),
        value,
        copy: Some(copy),
    });
}

/// A job's work that goes on across calls: a flush's or a merge's walk, or a relocation
/// between two parts it rewrites.
pub(crate) enum Building {
    Start(Work),
    Walk(Box<super::write::Walked>),
    Relocation(Box<super::relocate::Moving>),
}

/// Work chosen before the call that starts reading its inputs.
pub(crate) enum Work {
    Runs(Job),
    Cleaning,
    Relocation,
}

const MERGE_KIND: u64 = 2;

impl Work {
    fn kind(&self) -> u64 {
        match self {
            Self::Runs(job) if job.frozen => 1,
            Self::Runs(_) => MERGE_KIND,
            Self::Cleaning => 3,
            Self::Relocation => 4,
        }
    }
}

/// What a job's publication does once its appends are made: the files it syncs before its
/// root, those a seed syncs after it, the layout its root names, the run files it retires
/// and whether it ends a flush.
pub(crate) struct Publication {
    pub(crate) synced: Vec<u32>,
    pub(crate) late: Vec<u32>,
    pub(crate) layout: Layout,
    pub(crate) dead: Vec<u32>,
    pub(crate) job: Job,
    /// Seeded (`Seed::PartsOnly`): its tables name a page in the file cleaning empties that
    /// the file's referenced bytes leave out.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) left: bool,
}

/// The layout a publication changes, kept aside while a job holds appends.
#[derive(Default)]
pub(crate) struct State {
    list: Vec<Run>,
    files: BTreeMap<u32, RunFile>,
    lengths: BTreeMap<u32, u64>,
    streams: [Stream; 4],
    listed: Tree,
    list_bytes: BTreeMap<u32, u64>,
    cleaning: Option<(u32, u64)>,
    stalled: bool,
    relocating: Option<Relocating>,
    values_stalled: bool,
    marked: BTreeSet<u32>,
    commit: u64,
    merging: Option<Merging>,
}

/// The step a holder takes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "observe", derive(Ord, PartialOrd))]
pub enum Step {
    Append,
    Sync,
    Root,
}

/// The publication calls after appends: sync the output and publish its root.
pub const PUBLICATION_CALLS: u64 = Step::Root as u64 - Step::Append as u64;

/// The job that holds appends: the layout its root names, or while it builds the layout it
/// is making and the work it goes on with; what its publication does, once it is built;
/// its next step, its kind as the counts index calls, the end of what it appended to each
/// file, and the calls that appended.
pub(crate) struct Holder {
    state: State,
    building: Option<Building>,
    publication: Option<Publication>,
    step: Step,
    kind: u64,
    written: BTreeMap<u32, u64>,
    calls: u64,
}

impl Holder {
    pub(super) fn merge_calls(&self) -> u64 {
        if self.kind == MERGE_KIND {
            self.calls
        } else {
            0
        }
    }
}

impl Run {
    fn copy(&self) -> Self {
        Self {
            held: RefCell::new(self.held.borrow().clone()),
            root: self.root,
            sums: self.sums,
            adjacent: std::cell::Cell::new(self.adjacent.get()),
        }
    }
}

impl Parts {
    fn state(&self) -> State {
        State {
            list: self.list.iter().map(Run::copy).collect(),
            files: self.files.clone(),
            lengths: self.lengths.borrow().clone(),
            streams: self.streams,
            listed: self.listed.clone(),
            list_bytes: self.list_bytes.clone(),
            cleaning: self.cleaning,
            stalled: self.stalled,
            relocating: self.relocating,
            values_stalled: self.values_stalled,
            marked: self.marked.clone(),
            commit: self.commit,
            merging: self.merging.clone(),
        }
    }

    /// Puts `state` in place and answers the one it replaces.
    fn swap(&mut self, state: State) -> State {
        State {
            list: std::mem::replace(&mut self.list, state.list),
            files: std::mem::replace(&mut self.files, state.files),
            lengths: self.lengths.replace(state.lengths),
            streams: std::mem::replace(&mut self.streams, state.streams),
            listed: std::mem::replace(&mut self.listed, state.listed),
            list_bytes: std::mem::replace(&mut self.list_bytes, state.list_bytes),
            cleaning: std::mem::replace(&mut self.cleaning, state.cleaning),
            stalled: std::mem::replace(&mut self.stalled, state.stalled),
            relocating: std::mem::replace(&mut self.relocating, state.relocating),
            values_stalled: std::mem::replace(&mut self.values_stalled, state.values_stalled),
            marked: std::mem::replace(&mut self.marked, state.marked),
            commit: std::mem::replace(&mut self.commit, state.commit),
            merging: std::mem::replace(&mut self.merging, state.merging),
        }
    }

    /// Begins the job `work` of `kind`, which reads and builds this call's share; where it
    /// publishes, it becomes the holder and the layout returns to the newest root's, and
    /// its first appends are made in this call.
    pub(crate) fn begin<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
        work: Work,
    ) -> Result<(), Refusal> {
        let kind = work.kind();
        #[cfg(feature = "observe")]
        {
            self.maintenance = super::Maintenance::Prepare(super::Job::from_kind(kind));
        }
        let before = self.state();
        self.start_reading();
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.begun[kind as usize - 1] += 1;
            self.counts.set(counts);
        }
        if let Err(error) = self.start_job(s, work) {
            self.job_pages.get_mut().clear();
            self.discard_summaries();
            self.swap(before);
            self.writes.borrow_mut().clear();
            (self.prepared, self.building) = (None, None);
            return Err(error);
        }
        if self.prepared.is_none() && self.building.is_none() {
            self.job_pages.get_mut().clear();
            self.publish_summaries();
            debug_assert!(
                self.writes.borrow().is_empty(),
                "a job appended and did not publish"
            );
            return Ok(());
        }
        let state = self.swap(before);
        self.holder = Some(Holder {
            state,
            building: self.building.take(),
            publication: self.prepared.take(),
            step: Step::Append,
            kind,
            written: BTreeMap::new(),
            calls: 0,
        });
        self.count_holder(kind, 1);
        // Seeded: the job appends, syncs and publishes in this call.
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::WholeCall
            || (self.seed == super::Seed::RelocationInOneCall && kind == 4)
        {
            while self.holder.is_some() {
                self.start_reading();
                self.stepped(s)?;
            }
            return Ok(());
        }
        self.stepped(s)
    }

    /// The build yields when the append queue reaches its share or the next read must
    /// wait for a fresh allowance. Seeded, one call builds the whole job.
    pub(crate) fn paused(&self) -> bool {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::BuiltWhole || self.whole {
            return false;
        }
        let slice = self.slice_bytes();
        self.writes.borrow().bytes() >= slice || self.read_stalled.get()
    }

    fn start_job<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
        work: Work,
    ) -> Result<(), Refusal> {
        let files = s.files.get_mut();
        required_writer(
            files,
            s.state,
            #[cfg(test)]
            s.defect,
        )?;
        self.read
            .set(self.read.get() + super::budget::WRITER_READ_BYTES);
        if !self.prepare_tables(files)? {
            self.building = Some(Building::Start(work));
            return Ok(());
        }
        match work {
            Work::Runs(job) => self.run_job(s, job),
            Work::Cleaning => self.clean(s),
            Work::Relocation => self.clean_values(s),
        }
    }

    /// Goes on with the holder's work for this call's share, in the layout it is making;
    /// once the work ends, its publication is prepared.
    fn build<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
    ) -> Result<(), Refusal> {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.builds += 1;
            self.counts.set(counts);
        }
        let holder = self.holder.as_mut().expect("a holder");
        let (state, building) = (std::mem::take(&mut holder.state), holder.building.take());
        let published = self.swap(state);
        let built = match building.expect("work to go on with") {
            Building::Start(work) => self.start_job(s, work),
            Building::Walk(walked) => self.walk_job(s, walked),
            Building::Relocation(moving) => self.move_values(s, moving),
        };
        let state = self.swap(published);
        let holder = self.holder.as_mut().expect("a holder");
        holder.state = state;
        holder.building = self.building.take();
        holder.publication = holder.publication.take().or(self.prepared.take());
        built
    }

    /// The holder's next step: this call's share of its work while it builds, and up to
    /// 512 KiB of its appends; then the syncs of the files it appended to; then its root. A
    /// step with nothing to do gives way to the next.
    pub(crate) fn step<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
    ) -> Result<(), Refusal> {
        self.start_reading();
        self.stepped(s)
    }

    /// The holder's next step in a call whose reading began at `call_from`.
    fn stepped<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
    ) -> Result<(), Refusal> {
        let result = self.advance(s);
        if result.is_err() && self.holder.is_some() {
            #[cfg(any(test, feature = "observe"))]
            if self.seed == super::Seed::KeptAfterFull {
                return result;
            }
            let unnamed = self.discard();
            s.requests.finished.extend(unnamed);
        }
        result
    }

    fn advance<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
    ) -> Result<(), Refusal> {
        let holder = self.holder.as_ref().expect("a holder");
        if holder.step == Step::Append && holder.building.is_some() && !self.paused() {
            self.build(s)?;
        }
        let holder = self.holder.as_ref().expect("a holder");
        if holder.building.is_none() && holder.publication.is_none() {
            let holder = self.holder.take().expect("a holder");
            self.swap(holder.state);
            self.job_pages.get_mut().clear();
            self.publish_summaries();
            self.count_holder(holder.kind, 0);
            return Ok(());
        }
        let files = s.files.get_mut();
        let step = self.holder.as_ref().expect("a holder").step;
        if step == Step::Append {
            #[cfg(feature = "observe")]
            self.observe_step(Step::Append);
            let wrote = self.append(files)?;
            if wrote != 0 {
                self.read_stalled.set(false);
            }
            s.written.1 += wrote;
            self.holder.as_mut().expect("a holder").calls += 1;
            self.count_step(0);
            // Appended bytes past a published end are dead until the root names them.
            #[cfg(any(test, feature = "observe"))]
            self.count_files();
            let building = self.holder.as_ref().is_some_and(|h| h.building.is_some());
            if !self.writes.borrow().is_empty() || building {
                return Ok(());
            }
            self.holder.as_mut().expect("a holder").step = Step::Sync;
            if wrote > 0 {
                return Ok(());
            }
        }
        #[cfg(feature = "observe")]
        self.observe_step(Step::Sync);
        let holder = self.holder.as_mut().expect("a holder");
        if holder.step == Step::Sync {
            holder.step = Step::Root;
            let publication = holder.publication.as_ref().expect("a built publication");
            for &file in &publication.synced {
                crate::write_span!(Sync, 0, files.flush(file)).map_err(file_error)?;
            }
            if !publication.synced.is_empty() {
                self.count_step(1);
                return Ok(());
            }
        }
        #[cfg(feature = "observe")]
        self.observe_step(Step::Root);
        let holder = self.holder.take().expect("a holder");
        self.swap(holder.state);
        self.job_pages.get_mut().clear();
        self.count_holder(holder.kind, 0);
        self.count_step(2);
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            let span = &mut counts.spans[holder.kind as usize - 1];
            *span = (*span).max(holder.calls);
            self.counts.set(counts);
        }
        let result = self.root(s, holder.publication.expect("a built publication"));
        if result.is_ok() {
            self.publish_summaries();
        } else {
            self.discard_summaries();
        }
        result
    }

    #[cfg(feature = "observe")]
    fn observe_step(&mut self, step: Step) {
        let kind = self.holder.as_ref().expect("a holder").kind;
        self.maintenance = super::Maintenance::Job(super::Job::from_kind(kind), step);
    }

    /// Appends the held writes in order until 512 KiB are appended, ending at a write's
    /// end; a value is cut where the bytes end. Answers the bytes appended.
    fn append(&mut self, files: &mut (impl FileLayer + RunFiles)) -> Result<u64, Refusal> {
        let slice = self.slice_bytes();
        let mut ends = Vec::<(u32, u64)>::new();
        let mut planned = 0;
        let mut read_room = self.read_room();
        let mut sources = BTreeSet::new();
        let mut pending_read = false;
        for write in &self.writes.borrow().writes {
            if planned >= slice {
                break;
            }
            if let Some(copy) = write.copy {
                let file = copy.file();
                let header = if sources.insert(file) {
                    self.header_read(file)
                } else {
                    0
                };
                let remaining = write.len() - write.bytes.len() as u64 + header;
                let Some(room) = read_room.checked_sub(remaining) else {
                    pending_read = true;
                    break;
                };
                read_room = room;
            }
            let take = write.takes(slice - planned);
            let end = write.at + take;
            if let Some((_, previous)) = ends.iter_mut().find(|(file, _)| *file == write.file) {
                *previous = (*previous).max(end);
            } else {
                ends.push((write.file, end));
            }
            planned += take;
        }
        let reserved = files.reserve_runs(&ends);
        for (file, end) in ends {
            let allocated = if reserved.is_ok() {
                end.next_multiple_of(UNIT)
            } else if let Ok((written, allocated)) = files.run_extent(file) {
                written.max(allocated)
            } else {
                continue;
            };
            let known = self.allocations.get_mut().entry(file).or_default();
            *known = (*known).max(allocated);
        }
        reserved.map_err(file_error)?;
        let mut wrote = 0;
        while wrote < planned {
            if !self.read_copy(files)? {
                break;
            }
            let mut writes = self.writes.borrow_mut();
            let Some(write) = writes.writes.front() else {
                break;
            };
            #[cfg(any(test, feature = "observe"))]
            let length = write.bytes.len() as u64;
            let take = write.takes(slice - wrote);
            let bytes = &write.bytes[..take as usize];
            crate::write_span!(Write, take, files.write(write.file, write.at, bytes))
                .map_err(file_error)?;
            let (file, end) = (write.file, write.at + take);
            // Seeded: a value cut at a call's end is published without its rest.
            #[cfg(any(test, feature = "observe"))]
            let take = match self.seed == super::Seed::PublishBeforeWhole && take < length {
                true => length,
                false => take,
            };
            writes.take_front(take);
            drop(writes);
            wrote += take;
            let holder = self.holder.as_mut().expect("a holder");
            let known = holder.written.entry(file).or_default();
            *known = (*known).max(end);
            let mut lengths = self.lengths.borrow_mut();
            let length = lengths.entry(file).or_default();
            *length = (*length).max(end);
        }
        if pending_read {
            // A large copy can use the remaining read allowance without reserving
            // its destination before it is ready to append.
            self.read_copy(files)?;
        }
        Ok(wrote)
    }

    /// Reads the front copy within the remaining allowance. It becomes appendable
    /// once the source is complete and a value's checksum has been checked.
    fn read_copy(&self, files: &mut (impl FileLayer + RunFiles)) -> Result<bool, Refusal> {
        let Some(copy) = self.writes.borrow().writes.front().and_then(|w| w.copy) else {
            return Ok(true);
        };
        let (range, checksum) = match copy {
            Copy::Part {
                file,
                offset,
                length,
            } => ((file, offset, length), None),
            Copy::Value(p) => {
                self.check_value_range(p)?;
                ((p.file, p.offset, p.length.into()), Some(p.checksum))
            }
        };
        let mut writes = self.writes.borrow_mut();
        let write = writes.writes.front_mut().expect("a held copy");
        let have = write.bytes.len();
        let complete = self.read_chunk(files, range, &mut write.bytes, checksum.is_some())?;
        let gained = (write.bytes.len() - have) as u64;
        if complete {
            if let Some(checksum) = checksum {
                self.check_value(&write.bytes, checksum)?;
            }
            write.copy = None;
        }
        writes.memory += gained;
        #[cfg(any(test, feature = "observe"))]
        {
            writes.pushed += gained;
        }
        Ok(complete)
    }

    /// Drops the holder: its layout and the writes not yet appended. Every file it
    /// appended to is sealed, its tail past its published end dead at its physical length.
    fn discard(&mut self) -> Vec<u32> {
        let Some(holder) = self.holder.take() else {
            return Vec::new();
        };
        self.writes.borrow_mut().clear();
        self.job_pages.get_mut().clear();
        self.discard_summaries();
        let mut unnamed = Vec::new();
        for &file in holder.written.keys() {
            // A staged spare it first used leaves its stream and goes back to the host as a
            // file no root names: a failed sync may have dropped its header with its appends,
            // and no later write would put the header back.
            let staged = |s: &Stream| s.spares().contains(&Some(file));
            let staged = self.streams.iter().any(staged);
            // Seeded: the spare stays staged for the next job.
            #[cfg(any(test, feature = "observe"))]
            if staged && self.seed == super::Seed::SpareKeptAtDiscard {
                continue;
            }
            if staged {
                for stream in &mut self.streams {
                    let _ = stream.take(file);
                }
                self.lengths.get_mut().remove(&file);
                self.allocations.get_mut().remove(&file);
                unnamed.push(file);
                continue;
            }
            self.unsynced.insert(file);
            for stream in &mut self.streams {
                if stream.open == Some(file) {
                    stream.open = None;
                }
            }
        }
        self.count_holder(holder.kind, 0);
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.discarded += 1;
            counts.returned += unnamed.len() as u64;
            self.counts.set(counts);
        }
        #[cfg(any(test, feature = "observe"))]
        self.count_files();
        unnamed
    }

    /// Appends and syncs every held write, then the root: a publication in the call that
    /// made it, as a spare's is.
    pub(crate) fn publish_now<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
    ) -> Result<(), Refusal> {
        let publication = self.prepared.take().expect("a publication");
        let files = s.files.get_mut();
        while !self.writes.borrow().is_empty() {
            if !self.read_copy(files)? {
                break;
            }
            let mut writes = self.writes.borrow_mut();
            let w = writes.writes.front().expect("a held write");
            crate::write_span!(Write, w.bytes.len(), files.write(w.file, w.at, &w.bytes))
                .map_err(file_error)?;
            let length = w.bytes.len() as u64;
            writes.take_front(length);
        }
        for &file in &publication.synced {
            crate::write_span!(Sync, 0, files.flush(file)).map_err(file_error)?;
        }
        self.root(s, publication)
    }

    /// Writes the root naming `p`'s layout over the manifest last written, and hands back
    /// the files it retires, the frozen log among them where it ends a flush.
    fn root<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
        p: Publication,
    ) -> Result<(), Refusal> {
        let files = s.files.get_mut();
        // A discarded holder's files hold unsynced tails; a root names them synced.
        // Seeded: they are named unsynced.
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::UnsyncedTails {
            self.unsynced.clear();
        }
        for &file in &self.unsynced {
            crate::write_span!(Sync, 0, files.flush(file)).map_err(file_error)?;
        }
        self.unsynced.clear();
        let (state, retired) = if p.job.frozen {
            self.frozen_last = None;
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
        files.publish_layout(&p.layout, slot).map_err(file_error)?;
        #[cfg(any(test, feature = "observe"))]
        if p.left {
            let mut counts = self.counts.get();
            counts.left_publications += 1;
            self.counts.set(counts);
        }
        for &file in &p.late {
            files.flush(file).map_err(file_error)?;
        }
        s.state = state;
        s.slot = slot;
        s.written.1 += super::super::parts::table::PAGE as u64;
        if p.job.frozen {
            s.frozen = Default::default();
            (s.frozen_extent, s.frozen_records) = (0, 0);
        }
        // A read between the job's preparation and here may have read the dead files'
        // blocks again: the publication that retires them drops them.
        for &file in &p.dead {
            self.blocks.borrow_mut().retire(file);
            self.allocations.get_mut().remove(&file);
        }
        // A retired file frees space a refused staging may now find.
        self.unstaged &= retired.is_none() && p.dead.is_empty();
        s.requests
            .finished
            .extend(retired.into_iter().chain(p.dead));
        #[cfg(any(test, feature = "observe"))]
        self.count_files();
        Ok(())
    }

    /// Whether a held write covers `out.len()` bytes at `at` of `file`, and if so its
    /// bytes: a job reads back a table page it wrote that the page cache let go.
    pub(crate) fn read_held(&self, file: u32, at: u64, out: &mut [u8]) -> bool {
        let writes = self.writes.borrow();
        let end = at + out.len() as u64;
        let covering = (writes.writes.iter()).find(|w| {
            w.copy.is_none() && w.file == file && w.at <= at && end <= w.at + w.bytes.len() as u64
        });
        if let Some(w) = covering {
            let from = (at - w.at) as usize;
            out.copy_from_slice(&w.bytes[from..from + out.len()]);
        }
        covering.is_some()
    }

    /// The most one call appends: 512 KiB, or a check's own size.
    fn slice_bytes(&self) -> u64 {
        #[cfg(any(test, feature = "observe"))]
        if self.call != 0 {
            return self.call;
        }
        SLICE
    }

    /// Whether the layout a holder keeps aside lists run file `n`.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn held_file(&self, n: u32) -> bool {
        let held = self.holder.as_ref();
        held.is_some_and(|h| h.state.files.contains_key(&n))
    }

    /// Whether a job holds appends.
    pub(crate) fn holding(&self) -> bool {
        self.holder.is_some()
    }

    #[inline]
    fn count_holder(&self, _kind: u64, _holders: u64) {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.holding = _kind;
            counts.holders = counts.holders.max(_holders);
            counts.holds = _holders;
            self.counts.set(counts);
        }
    }

    #[inline]
    fn count_step(&self, _step: usize) {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.steps[_step] += 1;
            self.counts.set(counts);
        }
    }

    /// Seeded: a flush begins while another job holds appends, and publishes in its call.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn second_holder<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
        job: Job,
    ) -> Result<(), Refusal> {
        let mut counts = self.counts.get();
        counts.holders = counts.holders.max(2);
        self.counts.set(counts);
        let pending = self.writes.borrow_mut().clear();
        self.whole = true;
        let ran = self.start_job(s, Work::Runs(job));
        self.whole = false;
        ran?;
        let result = self.publish_now(s);
        let mut queue = self.writes.borrow_mut();
        for write in pending {
            queue.push(write);
        }
        result
    }
}

impl Parts {
    /// Whether the holder's work goes on in a later call.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn holder_builds(&self) -> bool {
        self.holder.as_ref().is_some_and(|h| h.building.is_some())
    }

    /// The bytes of keys and values the holder's work keeps between calls.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn walk_held(&self) -> u64 {
        match self.holder.as_ref().and_then(|h| h.building.as_ref()) {
            Some(Building::Walk(walked)) => walked.held(),
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjoining_held_values_keep_their_order_and_charge() {
        let writes = Writes::default();
        let first = SLICE as usize / 2 + 1;
        hold(&writes, 7, 11, &vec![1; first], true);
        hold(
            &writes,
            7,
            11 + first as u64,
            &vec![2; SLICE as usize - first],
            true,
        );
        let mut queue = writes.borrow_mut();
        assert_eq!(
            (queue.bytes(), queue.memory(), queue.pushed()),
            (SLICE, SLICE, SLICE)
        );
        assert_eq!(queue.writes.len(), 1);
        let write = &queue.writes[0];
        assert_eq!((write.file, write.at, write.len()), (7, 11, SLICE));
        assert!(write.bytes.capacity() <= SLICE as usize);
        assert!(write.bytes[..first].iter().all(|&b| b == 1));
        assert!(write.bytes[first..].iter().all(|&b| b == 2));
        queue.take_front(first as u64);
        assert_eq!(queue.writes[0].at, 11 + first as u64);
        assert_eq!(queue.bytes(), SLICE - first as u64);
        assert_eq!(queue.memory(), queue.bytes());
        assert_eq!(queue.pushed(), SLICE);
        queue.take_front(SLICE - first as u64 - 1);
        assert_eq!(queue.writes[0].bytes.capacity(), SLICE as usize);
        assert_eq!((queue.bytes(), queue.memory()), (1, 1));
    }

    #[test]
    fn joined_value_capacity_grows_only_when_needed_and_at_most_by_doubling() {
        let limit = SLICE as usize;
        for size in [1_025, 1_500, 3_000, 4_097] {
            let writes = Writes::default();
            let value = vec![1; size];
            hold(&writes, 7, 0, &value, true);
            let mut capacity = writes.borrow().writes[0].bytes.capacity();
            let mut changes = 0;
            let mut length = size;
            while length + size <= limit {
                hold(&writes, 7, length as u64, &value, true);
                length += size;
                let queue = writes.borrow();
                assert_eq!(queue.writes.len(), 1);
                let next = queue.writes[0].bytes.capacity();
                if length <= capacity {
                    assert_eq!(next, capacity, "{size}-byte values already fit");
                }
                assert!(next - length < limit / 2, "{size}-byte values");
                changes += usize::from(next != capacity);
                capacity = next;
            }
            let doublings = limit.div_ceil(size).next_power_of_two().ilog2() as usize;
            println!("{size}-byte values: {changes} capacity changes, bound {doublings}");
            assert!(
                changes <= doublings,
                "{size}-byte values: {changes} > {doublings}"
            );
        }
    }

    #[test]
    fn an_append_starts_a_new_write_at_each_join_boundary() {
        for (old_value, value, file, at, length) in [
            (true, false, 1, 16, 1),
            (false, true, 1, 16, 1),
            (true, true, 2, 16, 1),
            (true, true, 1, 15, 1),
            (true, true, 1, 17, 1),
            (true, true, 1, 16, SLICE as usize - 15),
        ] {
            let writes = Writes::default();
            hold(&writes, 1, 0, &[1; 16], old_value);
            hold(&writes, file, at, &vec![2; length], value);
            assert_eq!(
                writes.borrow().writes.len(),
                2,
                "{:?}",
                (old_value, value, file, at, length)
            );
        }

        let copy = super::super::values::Pointer {
            file: 3,
            offset: 0,
            length: 16,
            checksum: 0,
        };
        for read in [0, 8] {
            let writes = Writes::default();
            writes.borrow_mut().push(Write {
                file: 1,
                at: 0,
                bytes: vec![1; read],
                value: true,
                copy: Some(Copy::Value(copy)),
            });
            hold(&writes, 1, 16, &[2], true);
            let queue = writes.borrow();
            assert_eq!(queue.writes.len(), 2, "copy with {read} bytes read");
            let held = read as u64 + 1;
            assert_eq!(
                (queue.bytes(), queue.memory(), queue.pushed()),
                (17, held, held)
            );
        }
    }

    #[test]
    fn held_values_preserve_order_across_an_intervening_write() {
        let writes = Writes::default();
        hold(&writes, 1, 0, &[1; 16], true);
        hold(&writes, 2, 0, &[2; 16], true);
        hold(&writes, 1, 16, &[3], true);
        let queue = writes.borrow();
        let order: Vec<_> = queue
            .writes
            .iter()
            .map(|w| (w.file, w.at, w.len()))
            .collect();
        assert_eq!(order, [(1, 0, 16), (2, 0, 16), (1, 16, 1)]);
    }
}
