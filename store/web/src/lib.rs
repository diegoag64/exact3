//! The log and memtable of LLP 1172.026.004 and LLP 1172.026.004.000.

#![deny(unsafe_code)]
#![cfg_attr(not(test), forbid(unsafe_code))]

mod format;
mod log;
mod maintenance;
mod manifest;
mod reads;
mod run;
mod space;

use exact_store_api::{
    validate_key, Batch, Durability, Epoch, Range, Refusal, Space, Store, StoreDirectory, Value,
};
use exact_store_files::{FileInventory, FileLayer, FileNumber, FileRequests};
use format::{boundary, damage, file_error};
use maintenance::{upcoming, Retired, Rewrite, Slice};
use manifest::Manifest;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::path::Path;
use std::rc::Rc;

pub trait Host {
    type Files: FileLayer + FileInventory;

    /// Acquires the directory's already-open file handles under host exclusion.
    /// The file layer sees handles opened later. Its inventory may be a snapshot at open.
    fn files(&self, dir: &Path) -> Result<Self::Files, Refusal>;
    /// Claims this epoch for the lifetime of the file handles, or returns Busy
    /// if another live handle to the directory already claims it.
    fn claim_writer(&self, files: &mut Self::Files, epoch: Epoch) -> Result<(), Refusal>;
    fn busy(&self, dir: &Path) -> bool;
    fn allowance(&self, files: &Self::Files) -> Option<u64>;
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub slice_bytes: usize,
    pub rewrite_floor: u64,
    pub rewrite_ratio: NonZeroU64,
    pub backpressure_bytes: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            slice_bytes: 32 * 1024,
            rewrite_floor: 256 * 1024,
            rewrite_ratio: NonZeroU64::new(8).unwrap(),
            backpressure_bytes: 64 * 1024 * 1024,
        }
    }
}

pub struct WebDirectory<H> {
    host: Rc<H>,
    options: Options,
    commit_slice_limit: usize,
    #[cfg(test)]
    defect: checks::Defect,
}

impl<H> WebDirectory<H> {
    pub fn new(host: H) -> Self {
        Self {
            host: Rc::new(host),
            options: Options::default(),
            commit_slice_limit: 1,
            #[cfg(test)]
            defect: checks::Defect::None,
        }
    }

    pub fn with_options(host: H, options: Options) -> Result<Self, Refusal> {
        if options.slice_bytes < manifest::MAX_BYTES {
            return Err(Refusal::HostFailure(
                "maintenance slice must be at least 132 bytes".into(),
            ));
        }
        if options.backpressure_bytes <= exact_store_api::MAX_BATCH_BYTES as u64 {
            return Err(Refusal::HostFailure(
                "backpressure must exceed the 4 MiB batch limit".into(),
            ));
        }
        Ok(Self {
            options,
            ..Self::new(host)
        })
    }
    /// Limits the maintenance slices one pressured commit may run. The default
    /// is one. Zero leaves all maintenance to the caller.
    pub fn with_commit_slice_limit(mut self, limit: usize) -> Self {
        self.commit_slice_limit = limit;
        self
    }
}

#[derive(Debug)]
pub struct OpenFailure {
    pub refusal: Refusal,
    pub during_repair: bool,
}

impl From<Refusal> for OpenFailure {
    fn from(refusal: Refusal) -> Self {
        Self {
            refusal,
            during_repair: false,
        }
    }
}

#[derive(Default)]
struct Rows {
    map: BTreeMap<Vec<u8>, Option<Value>>,
    put_bytes: u64,
    key_lengths: BTreeMap<u32, u64>,
}

impl Rows {
    fn max_key(&self) -> usize {
        self.key_lengths
            .last_key_value()
            .map_or(0, |(&length, _)| length as usize)
    }
}

pub struct WebStore<F> {
    files: RefCell<F>,
    state: Manifest,
    slot: FileNumber,
    log: log::Log,
    rows: Rows,
    run: Option<run::Run>,
    frozen: Rows,
    frozen_extent: u64,
    #[cfg(test)]
    prepared_cut: Option<u64>,
    rewrite: Option<Rewrite>,
    retired: Option<Retired>,
    options: Options,
    commit_slice_limit: usize,
    stopped: Option<Refusal>,
    requests: Requests,
    finished_cursor: usize,
    quota: space::Quota<F>,
    /// A commit was refused for room that maintenance can clear, so a rewrite is owed.
    pressed: bool,
    backpressure_count: u64,
    #[cfg(test)]
    defect: checks::Defect,
}

/// File preparation and reclamation to serve between store calls.
#[derive(Default)]
pub struct Requests {
    needed: Vec<FileNumber>,
    finished: Vec<FileNumber>,
}

impl FileRequests for Requests {
    fn needed(&self) -> &[FileNumber] {
        &self.needed
    }

    fn finished(&self) -> &[FileNumber] {
        &self.finished
    }
}

impl<F> WebStore<F> {
    /// Number of commits this handle acknowledged after running maintenance for space.
    pub fn backpressure_count(&self) -> u64 {
        self.backpressure_count
    }
}

impl<F> FileRequests for WebStore<F> {
    fn needed(&self) -> &[FileNumber] {
        self.requests.needed()
    }

    fn finished(&self) -> &[FileNumber] {
        self.requests.finished()
    }
}

impl<H: Host> WebDirectory<H> {
    /// With both manifest handles open, returns the initial log to open ahead.
    pub fn bootstrap_file(&self, dir: &Path) -> Result<Option<FileNumber>, Refusal> {
        let mut files = self.host.files(dir)?;
        Ok(bootstrap(manifest::latest(&mut files)?))
    }

    /// Publishes the empty directory and returns the host's removal requests.
    pub fn destroy_checked(&self, dir: &Path) -> Result<Requests, Refusal> {
        if self.host.busy(dir) {
            return Err(Refusal::Busy);
        }
        let mut files = self.host.files(dir)?;
        let present = files.present();
        if !present.contains(&0) || !present.contains(&1) {
            return Err(Refusal::Busy.into());
        }
        let latest = manifest::latest(&mut files)?;
        let Some((slot, state)) = latest else {
            check_empty(&mut files, &present)?;
            return Ok(requests(&present, &[2], 2));
        };
        if state.destroyed() {
            return Ok(requests(&present, &[state.next - 1], state.next - 1));
        }
        let live = next_number(&present, state.next)?;
        let state = Manifest {
            first: 0,
            run: None,
            frozen: None,
            next: live.checked_add(1).ok_or(Refusal::Full)?,
            ..advance(state, 0, None)?
        };
        publish(
            &mut files,
            slot,
            state,
            #[cfg(test)]
            self.defect,
        )?;
        Ok(requests(&present, &[], live))
    }

    pub fn open_checked(&self, dir: &Path, epoch: Epoch) -> Result<WebStore<H::Files>, OpenFailure>
    where
        H: 'static,
    {
        let mut files = self.host.files(dir)?;
        let present = files.present();
        if !present.contains(&0) || !present.contains(&1) {
            return Err(Refusal::Busy.into());
        }
        let latest = manifest::latest(&mut files)?;
        let (mut slot, mut state) = match latest {
            Some((slot, state)) => (slot, state),
            None => {
                check_empty(&mut files, &present)?;
                (
                    1,
                    Manifest {
                        generation: 0,
                        epoch: 0,
                        next: 3,
                        log: None,
                        first: 1,
                        run: None,
                        frozen: None,
                    },
                )
            }
        };
        let live = state.log.unwrap_or(state.next - 1);
        self.check_epoch(epoch, state.epoch)?;
        let claim = true;
        #[cfg(test)]
        let claim = claim && self.defect != checks::Defect::DuplicateWriter;
        if claim {
            self.host.claim_writer(&mut files, epoch)?;
        }
        let next = next_number(&present, state.next)?;
        let finished: Vec<_> = present
            .iter()
            .copied()
            .filter(|&file| file > 1 && file != live && !state.names(file))
            .collect();
        let quota = space::Quota::open(&mut files, &self.host, &finished)?;
        #[cfg_attr(not(test), expect(unused_mut))]
        let mut run = state
            .run
            .map(|file| run::Run::open(&mut files, file, state.first - 1))
            .transpose()?;

        #[cfg(test)]
        if let Some(run) = run
            .as_mut()
            .filter(|_| self.defect == checks::Defect::WideIndex)
        {
            run.index.widen();
        }
        #[cfg(test)]
        if self.defect == checks::Defect::ExtraRunReadOnOpen {
            if let Some(run) = run.as_ref().filter(|run| run.index.len() != 0) {
                run.read_block(&mut files, 0, self.defect)?;
            }
        }
        #[cfg(test)]
        if self.defect == checks::Defect::ExtraOpenLength && latest.is_some() {
            files.len(live).map_err(file_error)?;
        }
        let mut frozen = Rows::default();
        let mut frozen_extent = 0;
        let mut first = state.first.max(1);
        if let Some(file) = state.frozen {
            let head =
                log::head(&mut files, file, false)?.ok_or_else(|| damage("missing frozen log"))?;
            self.check_epoch(epoch, head.epoch)?;
            if head.first != first {
                return Err(damage("frozen log starts at the wrong commit").into());
            }
            let (last, rows, keep) = log::validate(
                &mut files,
                file,
                &head,
                #[cfg(test)]
                self.defect,
            )?;
            if keep != head.extent {
                return Err(damage("frozen log has a rejected suffix").into());
            }
            first = last.number.checked_add(1).ok_or(Refusal::Full)?;
            frozen_extent = boundary(last.end)?;
            frozen = rows;
        }
        let head = log::head(&mut files, live, state.log.is_none())?;
        let (log, rows, stopped) = if let Some(head) = head {
            self.check_epoch(epoch, head.epoch)?;
            if head.first != first {
                return Err(damage("live log starts at the wrong commit").into());
            }
            if epoch != state.epoch || state.log.is_none() {
                advance(state, epoch, Some(live))?;
            }
            let (log, rows, keep) = log::validate(
                &mut files,
                live,
                &head,
                #[cfg(test)]
                self.defect,
            )?;
            match log::repair(
                &mut files,
                live,
                head.extent,
                keep,
                log,
                #[cfg(test)]
                self.defect,
            )? {
                Some(log) => (log, rows, None),
                None => (log, rows, Some(Refusal::Full)),
            }
        } else {
            let bootstrap_epoch = 0;
            #[cfg(test)]
            let bootstrap_epoch = if self.defect == checks::Defect::PrematureEpoch {
                epoch
            } else {
                bootstrap_epoch
            };
            if state.generation == 0 || state.destroyed() {
                let reservation = advance(state, bootstrap_epoch, None)?;
                advance(reservation, epoch, Some(live))?;
                slot = publish(
                    &mut files,
                    slot,
                    reservation,
                    #[cfg(test)]
                    self.defect,
                )?;
                state = reservation;
            } else {
                advance(state, epoch, Some(live))?;
            }
            (
                log::initialize(&mut files, live, bootstrap_epoch, 0)?,
                Rows::default(),
                None,
            )
        };
        if stopped.is_none() && (epoch != state.epoch || state.log.is_none()) {
            #[cfg(test)]
            let takeover = epoch > state.epoch && state.log.is_some();
            state = advance(state, epoch, Some(live))?;
            slot = publish(
                &mut files,
                slot,
                state,
                #[cfg(test)]
                self.defect,
            )?;
            #[cfg(test)]
            if takeover && self.defect == checks::Defect::ExtraTakeoverFlush {
                files.flush(slot).map_err(file_error)?;
            }
        }
        let rewrite = state.frozen.map(|_| Rewrite::new(next, first - 1));
        let requests = if stopped.is_none() {
            Requests {
                needed: upcoming(next, state.frozen.is_some()),
                finished,
            }
        } else {
            Requests::default()
        };
        Ok(WebStore {
            quota,
            pressed: false,
            backpressure_count: 0,
            files: RefCell::new(files),
            state,
            slot,
            log,
            rows,
            run,
            frozen,
            frozen_extent,
            #[cfg(test)]
            prepared_cut: None,
            finished_cursor: 0,
            options: self.options,
            commit_slice_limit: self.commit_slice_limit,
            rewrite,
            retired: None,
            stopped,
            requests,
            #[cfg(test)]
            defect: self.defect,
        })
    }

    fn check_epoch(&self, requested: Epoch, recorded: Epoch) -> Result<(), Refusal> {
        #[cfg(test)]
        if self.defect == checks::Defect::LowerEpoch {
            return Ok(());
        }
        fence(requested, recorded)
    }
}

fn publish(
    files: &mut impl FileLayer,
    prev: FileNumber,
    state: Manifest,
    #[cfg(test)] defect: checks::Defect,
) -> Result<FileNumber, Refusal> {
    let slot = 1 - prev;
    #[cfg(test)]
    let slot = if defect == checks::Defect::OverwriteManifest && state.generation > 2 {
        prev
    } else {
        slot
    };
    manifest::write(files, slot, state)?;
    #[cfg(test)]
    if state.destroyed() && defect == checks::Defect::UnflushedDestroy {
        return Ok(slot);
    }
    files.flush(slot).map_err(file_error)?;
    Ok(slot)
}

fn advance(state: Manifest, epoch: Epoch, log: Option<FileNumber>) -> Result<Manifest, Refusal> {
    let generation = state.generation.checked_add(1).ok_or(Refusal::Full)?;
    Ok(Manifest {
        generation,
        epoch,
        log,
        first: state.first.max(1),
        ..state
    })
}

fn fence(requested: Epoch, recorded: Epoch) -> Result<(), Refusal> {
    if requested < recorded {
        return Err(Refusal::Superseded {
            requested,
            recorded,
        });
    }
    Ok(())
}

impl<H: Host + 'static> StoreDirectory for WebDirectory<H> {
    type Handle = WebStore<H::Files>;

    fn open(&self, dir: &Path, epoch: Epoch) -> Result<Self::Handle, Refusal> {
        self.open_checked(dir, epoch)
            .map_err(|failure| failure.refusal)
    }

    fn close(&self, _: Self::Handle) -> Result<(), Refusal> {
        Ok(())
    }

    fn destroy(&self, dir: &Path) -> Result<(), Refusal> {
        self.destroy_checked(dir).map(|_| ())
    }
}

fn bootstrap(latest: Option<(FileNumber, Manifest)>) -> Option<FileNumber> {
    match latest {
        Some((_, state)) => state.log.is_none().then_some(state.next - 1),
        None => Some(2),
    }
}

fn next_number(present: &[FileNumber], next: FileNumber) -> Result<FileNumber, Refusal> {
    let largest = present.iter().copied().max().unwrap_or(1);
    Ok(next.max(largest.checked_add(1).ok_or(Refusal::Full)?))
}

fn requests(present: &[FileNumber], live: &[FileNumber], needed: FileNumber) -> Requests {
    Requests {
        needed: vec![needed],
        finished: present
            .iter()
            .copied()
            .filter(|n| *n > 1 && !live.contains(n))
            .collect(),
    }
}

fn check_empty(files: &mut impl FileLayer, present: &[FileNumber]) -> Result<(), Refusal> {
    for &number in present.iter().filter(|&&number| number > 1) {
        if files.len(number).map_err(file_error)? != 0 {
            return Err(damage("neither manifest identifies the files"));
        }
    }
    Ok(())
}

impl Rows {
    fn apply(&mut self, key: &[u8], value: Option<&[u8]>) {
        let replacement = value.map(<[u8]>::to_vec);
        let prior = if let Some(entry) = self.map.get_mut(key) {
            std::mem::replace(entry, replacement)
        } else {
            self.map.insert(key.to_vec(), replacement);
            None
        };
        self.put_bytes -= space::put_bytes(key, prior.as_deref());
        self.put_bytes += space::put_bytes(key, value);
        let length = key.len() as u32;
        match (prior.is_some(), value.is_some()) {
            (false, true) => *self.key_lengths.entry(length).or_default() += 1,
            (true, false) => {
                let count = self.key_lengths.get_mut(&length).unwrap();
                *count -= 1;
                if *count == 0 {
                    self.key_lengths.remove(&length);
                }
            }
            _ => {}
        }
    }
}

fn required_writer(
    files: &mut impl FileLayer,
    state: Manifest,
    #[cfg(test)] defect: checks::Defect,
) -> Result<(), Refusal> {
    let (_, current) =
        manifest::latest(files)?.ok_or_else(|| damage("neither manifest is valid"))?;
    fence(state.epoch, current.epoch)?;
    #[cfg(test)]
    if defect == checks::Defect::UnnamedLog
        && state.frozen == current.log
        && state.epoch == current.epoch
    {
        return Ok(());
    }
    if current != state {
        return Err(damage("writer no longer matches the live manifest"));
    }
    Ok(())
}

const UNCERTAIN_SPACE: &str =
    "host ran out of space after a log write or flush began; reopen to recover";

fn append_error(error: exact_store_files::Refusal) -> Refusal {
    if error == exact_store_files::Refusal::NoSpace {
        return Refusal::HostFailure(UNCERTAIN_SPACE.into());
    }
    file_error(error)
}

impl<F: FileLayer + FileInventory> WebStore<F> {
    fn live(&self) -> FileNumber {
        self.state.log.unwrap_or(self.state.next - 1)
    }

    fn check_writer(&mut self) -> Result<(), Refusal> {
        #[cfg(test)]
        let live = self.live();
        let files = self.files.get_mut();
        required_writer(
            files,
            self.state,
            #[cfg(test)]
            self.defect,
        )?;
        #[cfg(test)]
        if self.defect == checks::Defect::ExtraRead {
            files.len(live).map_err(file_error)?;
        }
        Ok(())
    }

    fn append(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        let live = self.live();
        let files = self.files.get_mut();
        let number = self.log.number.checked_add(1).ok_or(Refusal::Full)?;
        let (bytes, crc, record_bytes) = log::encode(batch, &self.log, number);
        let end = self
            .log
            .end
            .checked_add(bytes.len() as u64)
            .ok_or(Refusal::Full)?;
        let strict = durability == Durability::Strict;
        let (next, through) = if strict {
            (boundary(end)?, number)
        } else {
            (end, self.log.through)
        };
        #[cfg(test)]
        if self.defect == checks::Defect::ApplyBeforeWrite {
            for (key, value) in batch.entries() {
                self.rows.apply(key, value);
            }
        }
        files
            .write(live, self.log.end, &bytes)
            .map_err(append_error)?;
        let flush = strict;
        #[cfg(test)]
        let flush = flush && self.defect != checks::Defect::EarlyAck;
        if flush {
            files.flush(live).map_err(append_error)?;
        }
        self.log = log::Log {
            end: next,
            record_bytes: self.log.record_bytes + record_bytes,
            number,
            through,
            previous: crc,
        };
        for (key, value) in batch.entries() {
            self.rows.apply(key, value);
        }
        Ok(())
    }
}

impl<F: FileLayer + FileInventory> Store for WebStore<F> {
    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        validate_key(key)?;
        self.get_row(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        self.get_rows(keys)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        self.scan(range, visit)
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        if let Some(refusal) = &self.stopped {
            #[cfg(test)]
            if self.defect == checks::Defect::ForgetRefusal {
                return Err(Refusal::HostFailure(
                    "open the store again after a refused commit".into(),
                ));
            }
            return Err(refusal.clone());
        }
        if let Err(error) = self.check_writer() {
            self.stopped = Some(error.clone());
            return Err(error);
        }
        let mut waited = false;
        #[cfg(test)]
        if self.defect == checks::Defect::BelowBoundMaintenance && self.owes_work() {
            self.maintenance_step(false)?;
        }
        let flush_only = durability == Durability::Strict && batch.entries().next().is_none();
        #[cfg(test)]
        let flush_only = flush_only && self.defect != checks::Defect::BlockFlushOnly;
        let already_flushed = self.log.through == self.log.number;
        #[cfg(test)]
        let already_flushed = already_flushed && self.defect != checks::Defect::RepeatPressureFlush;
        if flush_only && already_flushed && self.uncompacted() > self.options.backpressure_bytes {
            return Ok(());
        }
        let reservation = self.reservation(batch, durability);
        #[cfg(test)]
        if self.defect == checks::Defect::HalfOnFull && self.reserve(reservation).is_err() {
            if let Some((key, value)) = batch.entries().next() {
                self.rows.apply(key, value);
            }
        }
        self.reserve(reservation)?;
        if !flush_only {
            let limit = self.commit_slice_limit;
            #[cfg(test)]
            let limit = if self.defect == checks::Defect::UnboundedCommit {
                usize::MAX
            } else {
                limit
            };
            for _ in 0..limit {
                if self.uncompacted() <= self.options.backpressure_bytes {
                    break;
                }
                match self.maintenance_step(true) {
                    Ok(Slice::Waiting) => return Err(Refusal::Busy),
                    Ok(Slice::Full) => return Err(Refusal::Full),
                    Ok(Slice::More | Slice::Idle) => waited = true,
                    Err(Refusal::Full) => {
                        let refusal = Refusal::HostFailure(
                            "space ran out during maintenance; reopen before retrying the commit"
                                .into(),
                        );
                        self.stopped = Some(refusal.clone());
                        return Err(refusal);
                    }
                    Err(error) => return Err(error),
                }
                self.reserve(reservation)?;
            }
            if self.uncompacted() > self.options.backpressure_bytes {
                return Err(Refusal::Busy);
            }
        }
        let result = self.append(batch, durability);
        #[cfg(test)]
        if self.defect == checks::Defect::Retry {
            return result;
        }
        self.stopped = result.as_ref().err().cloned();
        if result.is_ok() && waited {
            self.backpressure_count = self.backpressure_count.saturating_add(1);
        }
        result
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        match self.maintenance_step(false)? {
            Slice::Full => Err(Refusal::Full),
            step => Ok(step != Slice::Idle),
        }
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.file_space()
    }
}

#[cfg(test)]
#[allow(unsafe_code)]
#[path = "../tests/measure/mod.rs"]
mod measure;

#[cfg(test)]
#[path = "../tests/checks/mod.rs"]
mod checks;
