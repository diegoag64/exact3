//! One script on a disk that fills. At each write, truncate and flush in turn the host
//! refuses for space after the store thought there was room, and before each commit in turn
//! the host's allowance says there is none. Before each freeze and each merge between
//! levels in turn the allowance falls to nothing and the disk is full. The store's full-disk
//! check and the independent reader's comparison share it (LLP 1172.026.004 §7, check 6).
use super::crash_schedules::{cycle_key, cycle_put, serve, View};
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Refusal, Store};
use exact_store_faults::{Crash, Files, Image};
use exact_store_files::{
    FileInventory, FileLayer, FileNumber, FileRequests, Refusal as FileRefusal,
};
use std::{boxed::Box, cell::Cell, collections::BTreeSet, rc::Rc, vec, vec::Vec};

/// A first value this large makes a replacement run pass its 1 MiB flush before it is
/// whole. Its cuts are judged on two images: what was flushed, and all that was written.
pub const BIG: usize = 1_100_000;
/// With this first value every file stays small, and a cut is judged on every tear the
/// model allows.
pub const QUICK: usize = 6_000;
const ROOMY: u64 = 1 << 40;

pub const WENT_ON: &str = "a call went on after a refusal for space";
pub const NOT_FULL: &str = "a refusal for space was reported as another refusal";
pub const NO_ROOM: &str = "a call with room was refused";
pub const BEGAN: &str = "a commit began though the host reported no room";
pub const CHANGED: &str = "a commit refused as full changed a file";
pub const LEFT: &str = "a refusal for space left part of its batch readable";
pub const RESUMED: &str = "a handle stopped for space did not repeat its refusal";
pub const WROTE: &str = "a handle stopped for space wrote again";
pub const ASKED: &str = "a stopped handle asked for a file or reported one finished";
pub const RETRY: &str = "a commit refused as full was refused again with room";
pub const NO_OPEN: &str = "the next open with room failed";
pub const ROWS: &str = "the next open shows rows no acknowledgement allows";
pub const LOST: &str = "a commit acknowledged after recovery was lost";
pub const NO_HANDLE: &str = "the next open with no room gave no readable handle";
pub const NEVER: &str = "the scheduled fault never fired";
pub const UNSETTLED: &str = "maintenance did not settle";
pub const BEGAN_JOB: &str = "a freeze or a merge began though the host reported no room";
pub const NOT_BEGUN: &str = "a freeze did not begin once the host reported room";
/// The operations of a fall: the maintenance call that would have begun a freeze, or a
/// merge between levels, under an allowance that fell to nothing before it.
pub const FALLEN_FREEZE: &str = "freeze under a fallen allowance";
pub const FALLEN_MERGE: &str = "merge under a fallen allowance";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Call {
    Write,
    Truncate,
    Flush,
}

/// How a bench's file layer fills. `at` refuses that mutating call once, through the
/// faulting disk, so a refused write may leave any part of itself. `always` refuses every
/// call that needs room and changes nothing.
#[derive(Default)]
pub struct Fill {
    pub at: Cell<usize>,
    pub always: Cell<bool>,
    pub mutations: Cell<usize>,
    fired: Cell<Option<Call>>,
}

impl Fill {
    /// A file layer calls this before it passes a mutating call to the disk. `index` is the
    /// call's number on that disk, counting reads, and `bytes` a write's length or a
    /// truncate's target.
    pub fn before(
        &self,
        disk: &Files,
        index: usize,
        call: Call,
        file: FileNumber,
        bytes: usize,
    ) -> Result<(), FileRefusal> {
        self.mutations.set(self.mutations.get() + 1);
        if self.always.get() {
            let grows = call != Call::Truncate
                || disk
                    .clone()
                    .len(file)
                    .is_ok_and(|length| bytes as u64 > length);
            if grows {
                self.fired.set(Some(call));
                return Err(FileRefusal::NoSpace);
            }
        }
        if self.mutations.get() == self.at.get() {
            disk.fail_at(index, FileRefusal::NoSpace);
            self.fired.set(Some(call));
        }
        Ok(())
    }

    fn take(&self) -> Option<Call> {
        self.fired.take()
    }
}

/// A store over one faulting disk, as each crate builds it.
pub trait Bench {
    type Store: Store + FileRequests;
    /// Prepares the handles the host owes and opens. A rewrite is due after any record.
    fn open(&self, epoch: u64) -> Result<Self::Store, Refusal>;
    /// Destroys the closed store and serves its removal requests.
    fn destroy(&self) -> Result<(), Refusal>;
    /// What the host says it will allow from now on.
    fn report(&self, allowance: u64);
    /// "freeze", "rewrite", "publish" or "reclaim" where the bench can tell, else "maintain".
    /// A bench with levels answers `MERGE` while a merge between levels runs alone and
    /// `AHEAD` while a flush runs ahead of one.
    fn phase(&self, store: &Self::Store) -> &'static str;
    fn frozen(&self, store: &Self::Store) -> bool;
}

pub const MERGE: &str = "merge";
pub const AHEAD: &str = "flush ahead of a merge";

pub type Make<'a, B> = &'a dyn Fn(Files, Rc<Fill>) -> B;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Finding {
    pub rule: &'static str,
    pub op: &'static str,
    pub call: Option<Call>,
}

/// The disk at one refusal, and what a later open may show.
pub struct Cut {
    pub op: &'static str,
    /// The refused file call, or none where the allowance refused the commit.
    pub call: Option<Call>,
    pub epoch: u64,
    pub crash: Crash,
    live: Image,
    every_tear: bool,
    pub views: Vec<View>,
}

impl Cut {
    pub fn images(&self) -> Vec<Image> {
        if self.every_tear {
            return self.crash.states(17, 8, 2).images.into_keys().collect();
        }
        vec![self.crash.resolve("-").unwrap(), self.live.clone()]
    }
}

enum End {
    Found(Finding),
    Cut(Box<Cut>),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Fault {
    None,
    Refuse(usize),
    Reported(usize),
    /// The allowance falls before this maintenance call of the script, which begins a
    /// freeze where the flag says so and a merge between levels otherwise.
    Fallen(usize, bool),
}

pub fn view(store: &impl Store) -> Result<View, Refusal> {
    let all = Range {
        lo: Bound::Unbounded,
        hi: Bound::Unbounded,
        limit: usize::MAX,
        reverse: false,
    };
    let mut rows = View::new();
    store.range(all, &mut |key, value| {
        rows.insert(key.to_vec(), value.to_vec());
        true
    })?;
    Ok(rows)
}

/// The range and a point read of every key the script uses answer `want`.
fn reads(store: &impl Store, want: &View) -> bool {
    view(store).as_ref() == Ok(want)
        && (1..=12).all(|byte| {
            let key = cycle_key(byte);
            store.get(&key).as_ref().map(Option::as_ref) == Ok(want.get(&key))
        })
}

struct Run<'a, B: Bench> {
    bench: &'a B,
    disk: &'a Files,
    fill: &'a Fill,
    fault: Fault,
    store: Option<B::Store>,
    epoch: u64,
    acknowledged: View,
    views: Vec<View>,
    commits: usize,
    slices: Vec<(&'static str, usize)>,
    /// The maintenance calls so far that began a job, each with whether it froze: a
    /// freeze takes two file numbers, the next log's and its output's, and a merge one.
    begins: Vec<(usize, bool)>,
    first: usize,
}

/// The highest file number a store has asked for ahead, which a job's beginning raises.
fn ahead(store: &impl FileRequests) -> FileNumber {
    store.needed().iter().copied().max().unwrap_or(0)
}

impl<B: Bench> Run<'_, B> {
    /// The maintenance call that would begin a job, under an allowance that fell to
    /// nothing with the disk full. It changes no file and stops nothing: a freeze is
    /// answered full and a merge is not begun. The handle reads what it acknowledged, and
    /// with room back the next call begins the freeze and a commit is accepted.
    fn fallen(&self, mut store: B::Store, freeze: bool) -> End {
        let op = if freeze { FALLEN_FREEZE } else { FALLEN_MERGE };
        self.bench.report(0);
        self.fill.always.set(true);
        let before = (self.fill.mutations.get(), self.disk.crash(), ahead(&store));
        for _ in 0..2 {
            let answer = store.maintain();
            let after = (self.fill.mutations.get(), self.disk.crash(), ahead(&store));
            if self.fill.take().is_some() || after != before {
                return self.found(BEGAN_JOB, op, None);
            }
            let expected = match freeze {
                true => answer == Err(Refusal::Full),
                false => answer.is_ok(),
            };
            if !expected {
                return self.found(NOT_FULL, op, None);
            }
            if !reads(&store, &self.acknowledged) {
                return self.found(LEFT, op, None);
            }
        }
        let cut = self.cut(op, None);
        self.fill.always.set(false);
        self.bench.report(ROOMY);
        serve(self.disk, &store, true);
        if freeze && (store.maintain() != Ok(true) || ahead(&store) == before.2) {
            return self.found(NOT_BEGUN, op, None);
        }
        let put = Batch::new([cycle_put(12, 1)]).unwrap();
        if store.commit(&put, Durability::Strict) != Ok(()) {
            return self.found(RETRY, op, None);
        }
        cut
    }

    fn found(&self, rule: &'static str, op: &'static str, call: Option<Call>) -> End {
        End::Found(Finding { rule, op, call })
    }

    fn cut(&self, op: &'static str, call: Option<Call>) -> End {
        let mut disk = self.disk.clone();
        let mut live = Image::new();
        for file in disk.present() {
            let mut bytes = vec![0; disk.len(file).unwrap() as usize];
            disk.read(file, 0, &mut bytes).unwrap();
            live.insert(file, Rc::new(bytes));
        }
        End::Cut(Box::new(Cut {
            op,
            call,
            epoch: self.epoch,
            crash: self.disk.crash(),
            live,
            every_tear: self.first == QUICK,
            views: self.views.clone(),
        }))
    }

    /// A handle that stopped for space reads what was acknowledged, repeats its refusal
    /// and issues no further write, truncate or flush.
    fn stopped(
        &self,
        store: &mut B::Store,
        refusal: &Refusal,
        op: &'static str,
        call: Call,
    ) -> Result<(), End> {
        if !reads(store, &self.acknowledged) {
            return Err(self.found(LEFT, op, Some(call)));
        }
        let before = self.fill.mutations.get();
        let put = Batch::new([cycle_put(12, 1)]).unwrap();
        let repeated = store.commit(&put, Durability::Strict).as_ref() == Err(refusal)
            && store.commit(&Batch::default(), Durability::Strict).as_ref() == Err(refusal)
            && store.commit(&put, Durability::Relaxed).as_ref() == Err(refusal)
            && store.maintain().as_ref() == Err(refusal);
        if !repeated {
            return Err(self.found(RESUMED, op, Some(call)));
        }
        if self.fill.mutations.get() != before {
            return Err(self.found(WROTE, op, Some(call)));
        }
        if !reads(store, &self.acknowledged) {
            return Err(self.found(LEFT, op, Some(call)));
        }
        Ok(())
    }

    fn open(&mut self, epoch: u64) -> Result<(), End> {
        self.epoch = epoch;
        let result = self.bench.open(epoch);
        let Some(call) = self.fill.take() else {
            self.store = Some(result.map_err(|_| self.found(NO_ROOM, "open", None))?);
            return Ok(());
        };
        match result {
            Ok(mut store) => {
                self.stopped(&mut store, &Refusal::Full, "open", call)?;
                if !store.needed().is_empty() || !store.finished().is_empty() {
                    return Err(self.found(ASKED, "open", Some(call)));
                }
            }
            Err(Refusal::Full) => {}
            Err(_) => return Err(self.found(NOT_FULL, "open", Some(call))),
        }
        Err(self.cut("open", Some(call)))
    }

    fn acknowledge(&mut self, mode: Durability, next: View) {
        if mode == Durability::Strict {
            self.views.clear();
        }
        self.views.push(next.clone());
        self.acknowledged = next;
    }

    fn commit(&mut self, mode: Durability, edits: Vec<Operation>) -> Result<(), End> {
        let op = if mode == Durability::Strict {
            "strict commit"
        } else {
            "relaxed commit"
        };
        self.commits += 1;
        let mut next = self.acknowledged.clone();
        for edit in &edits {
            match edit {
                Operation::Put(key, value) => drop(next.insert(key.clone(), value.clone())),
                Operation::Delete(key) => drop(next.remove(key)),
            }
        }
        let batch = Batch::new(edits).unwrap();
        let mut store = self.store.take().unwrap();
        if self.fault == Fault::Reported(self.commits) {
            // The store reads the allowance at open, so the host reports none left there.
            drop(store);
            self.bench.report(0);
            let reopened = self.bench.open(self.epoch);
            store = reopened.map_err(|_| self.found(NO_ROOM, op, None))?;
            let before = (self.fill.mutations.get(), self.disk.crash());
            match store.commit(&batch, mode) {
                Err(Refusal::Full) => {}
                Ok(()) => return Err(self.found(BEGAN, op, None)),
                Err(_) => return Err(self.found(NOT_FULL, op, None)),
            }
            if (self.fill.mutations.get(), self.disk.crash()) != before {
                return Err(self.found(CHANGED, op, None));
            }
            if !reads(&store, &self.acknowledged) {
                return Err(self.found(LEFT, op, None));
            }
            self.bench.report(ROOMY);
            if store.commit(&batch, mode) != Ok(()) {
                return Err(self.found(RETRY, op, None));
            }
            self.acknowledge(mode, next);
            if !reads(&store, &self.acknowledged) {
                return Err(self.found(LEFT, op, None));
            }
            return Err(self.cut(op, None));
        }
        let result = store.commit(&batch, mode);
        let Some(call) = self.fill.take() else {
            result.map_err(|_| self.found(NO_ROOM, op, None))?;
            self.acknowledge(mode, next);
            self.store = Some(store);
            return Ok(());
        };
        // The host refused after the write began, so the batch may be present whole.
        let refusal = match result {
            Ok(()) => return Err(self.found(WENT_ON, op, Some(call))),
            Err(refusal @ Refusal::HostFailure(_)) => refusal,
            Err(_) => return Err(self.found(NOT_FULL, op, Some(call))),
        };
        self.stopped(&mut store, &refusal, op, call)?;
        self.views.push(next);
        Err(self.cut(op, Some(call)))
    }

    /// Runs maintenance until it owes nothing. A strict and then a relaxed commit land
    /// between the slices that follow the first freeze, so a second rewrite follows the first.
    fn settle(&mut self) -> Result<(), End> {
        let mut interleaved = 0;
        for _ in 0..256 {
            let mut store = self.store.take().unwrap();
            serve(self.disk, &store, true);
            let phase = self.bench.phase(&store);
            let before = self.fill.mutations.get();
            let (call, asked) = (self.slices.len(), ahead(&store));
            if let Fault::Fallen(at, freeze) = self.fault {
                if at == call {
                    return Err(self.fallen(store, freeze));
                }
            }
            let result = store.maintain();
            if let Some(call) = self.fill.take() {
                match result {
                    Ok(_) => return Err(self.found(WENT_ON, phase, Some(call))),
                    Err(Refusal::Full) => {}
                    Err(_) => return Err(self.found(NOT_FULL, phase, Some(call))),
                }
                self.stopped(&mut store, &Refusal::Full, phase, call)?;
                return Err(self.cut(phase, Some(call)));
            }
            let more = result.map_err(|_| self.found(NO_ROOM, phase, None))?;
            self.slices
                .push((phase, self.fill.mutations.get() - before));
            let frozen = self.bench.frozen(&store);
            if ahead(&store) != asked {
                self.begins.push((call, ahead(&store) >= asked + 2));
            }
            self.store = Some(store);
            if !more {
                serve(self.disk, self.store.as_ref().unwrap(), true);
                return Ok(());
            }
            if frozen && interleaved < 2 {
                if interleaved == 0 {
                    let edits = vec![Operation::Delete(cycle_key(2)), cycle_put(8, 600)];
                    self.commit(Durability::Strict, edits)?;
                } else {
                    self.commit(Durability::Relaxed, vec![cycle_put(9, 20)])?;
                }
                interleaved += 1;
            } else if interleaved == 2 && self.bench.phase(self.store.as_ref().unwrap()) == MERGE {
                // A commit lands while a merge between levels runs, where a bench has
                // levels: its flush goes ahead of that merge.
                self.commit(Durability::Strict, vec![cycle_put(12, 20)])?;
                interleaved += 1;
            }
        }
        Err(self.found(UNSETTLED, "maintain", None))
    }

    fn destroy(&mut self) -> Result<(), End> {
        self.store = None;
        self.epoch += 1;
        self.views.push(View::new());
        let result = self.bench.destroy();
        let Some(call) = self.fill.take() else {
            result.map_err(|_| self.found(NO_ROOM, "destroy", None))?;
            self.acknowledge(Durability::Strict, View::new());
            return Ok(());
        };
        match result {
            Ok(()) => Err(self.found(WENT_ON, "destroy", Some(call))),
            Err(Refusal::Full) => Err(self.cut("destroy", Some(call))),
            Err(_) => Err(self.found(NOT_FULL, "destroy", Some(call))),
        }
    }

    /// A first open, strict and relaxed commits, a rewrite from the log alone that crosses
    /// its 1 MiB flush with commits between its slices, a rewrite over that run with a
    /// delete of a key it holds, an empty strict commit, a destroy and the next writer.
    fn script(&mut self) -> Result<(), End> {
        self.open(1)?;
        let mut first = vec![cycle_put(1, self.first)];
        first.extend((2..=6).map(|byte| cycle_put(byte, 1_500)));
        self.commit(Durability::Strict, first)?;
        self.commit(Durability::Relaxed, vec![cycle_put(7, 20)])?;
        self.settle()?;
        self.commit(Durability::Relaxed, vec![cycle_put(10, 20)])?;
        self.commit(Durability::Strict, vec![])?;
        self.destroy()?;
        self.open(self.epoch)?;
        self.commit(Durability::Strict, vec![cycle_put(11, 20)])
    }
}

type Slices = Vec<(&'static str, usize)>;
type Begins = Vec<(usize, bool)>;

fn run<B: Bench>(
    make: Make<B>,
    first: usize,
    fault: Fault,
) -> (Result<(), End>, usize, usize, Slices, Begins) {
    let disk = Files::default();
    let fill = Rc::new(Fill::default());
    if let Fault::Refuse(at) = fault {
        fill.at.set(at);
    }
    let bench = make(disk.clone(), fill.clone());
    bench.report(ROOMY);
    let mut run = Run {
        bench: &bench,
        disk: &disk,
        fill: &fill,
        fault,
        store: None,
        epoch: 0,
        acknowledged: View::new(),
        views: vec![View::new()],
        commits: 0,
        slices: Vec::new(),
        begins: Vec::new(),
        first,
    };
    let result = run.script();
    let mutations = fill.mutations.get();
    (result, mutations, run.commits, run.slices, run.begins)
}

#[derive(Debug, Default)]
pub struct Report {
    /// Each refusal: the operation, the refused call and the images judged there.
    pub points: Vec<(&'static str, Option<Call>, usize)>,
    /// Each maintenance slice of the run with room: its phase and its mutating calls.
    pub slices: Vec<(&'static str, usize)>,
    pub distinct: usize,
}

/// `first` is the size of the script's first value, `BIG` or `QUICK`.
/// Runs the script with room, then once for each commit with no room reported before it,
/// then once for each mutating call with that call refused for space, then once for each
/// freeze and each merge between levels with the allowance fallen before the call that
/// begins it. `judge` sees each distinct image of each cut.
pub fn full_disk<B: Bench>(
    make: Make<B>,
    first: usize,
    judge: &mut dyn FnMut(&Cut, &Image) -> Result<(), Finding>,
) -> Result<Report, Finding> {
    let (result, mutations, commits, slices, begins) = run(make, first, Fault::None);
    if let Err(End::Found(finding)) = result {
        return Err(finding);
    }
    assert!(result.is_ok(), "a fault fired in the run with room");
    let mut report = Report {
        slices,
        ..Report::default()
    };
    let mut seen = BTreeSet::new();
    let faults = (1..=commits)
        .map(Fault::Reported)
        .chain((1..=mutations).map(Fault::Refuse))
        .chain(
            begins
                .iter()
                .map(|&(call, freeze)| Fault::Fallen(call, freeze)),
        );
    // The script freezes twice at least, once for each of its rewrites.
    assert!(
        begins.iter().filter(|begin| begin.1).count() >= 2,
        "{begins:?}"
    );
    for fault in faults {
        let cut = match run(make, first, fault).0 {
            Err(End::Cut(cut)) => cut,
            Err(End::Found(finding)) => return Err(finding),
            Ok(()) => {
                return Err(Finding {
                    rule: NEVER,
                    op: "script",
                    call: None,
                })
            }
        };
        let images = cut.images();
        for image in &images {
            if seen.insert((image.clone(), cut.views.clone(), cut.epoch)) {
                judge(&cut, image)?;
            }
        }
        report.points.push((cut.op, cut.call, images.len()));
    }
    report.distinct = seen.len();
    Ok(report)
}

/// The next open of one image, with room and then with none.
pub fn reopen<B: Bench>(make: Make<B>, cut: &Cut, image: &Image) -> Result<(), Finding> {
    let finding = |rule| Finding {
        rule,
        op: cut.op,
        call: cut.call,
    };
    let disk = Files::from_image(image.clone());
    let bench = make(disk.clone(), Rc::default());
    bench.report(ROOMY);
    let first = bench.open(cut.epoch).map_err(|_| finding(NO_OPEN))?;
    let found = view(&first).map_err(|_| finding(NO_OPEN))?;
    if !cut.views.contains(&found) {
        return Err(finding(ROWS));
    }
    let mut first = first;
    let fresh = Batch::new([cycle_put(200, 3)]).unwrap();
    if first.commit(&fresh, Durability::Strict) != Ok(()) {
        return Err(finding(NO_ROOM));
    }
    drop(first);
    let flushed = Files::from_image(disk.crash().resolve("-").unwrap());
    let bench = make(flushed, Rc::default());
    bench.report(ROOMY);
    let second = bench.open(cut.epoch).map_err(|_| finding(NO_OPEN))?;
    let mut expected = found.clone();
    expected.insert(cycle_key(200), vec![200; 3]);
    if view(&second) != Ok(expected) {
        return Err(finding(LOST));
    }

    let fill = Rc::new(Fill::default());
    fill.always.set(true);
    let bench = make(Files::from_image(image.clone()), fill.clone());
    bench.report(0);
    match bench.open(cut.epoch) {
        Ok(mut store) => {
            if view(&store).as_ref() != Ok(&found) {
                return Err(finding(NO_HANDLE));
            }
            let before = fill.mutations.get();
            let full = Err(Refusal::Full);
            if store.commit(&fresh, Durability::Strict) != full
                || store.commit(&Batch::default(), Durability::Strict) != full
                || store.maintain() != Err(Refusal::Full)
            {
                return Err(finding(RESUMED));
            }
            if fill.mutations.get() != before {
                return Err(finding(WROTE));
            }
            if !store.needed().is_empty() || !store.finished().is_empty() {
                return Err(finding(ASKED));
            }
        }
        // Nothing is published yet, so there is no prefix to read.
        Err(Refusal::Full) if found.is_empty() => {}
        Err(_) => return Err(finding(NO_HANDLE)),
    }
    Ok(())
}
