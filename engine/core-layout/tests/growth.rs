//! The growth matrix: which call of the layout job interface has a longest run that
//! grows with which size of its input. It is the instrument of `1186/bounded-runs`
//! (LLP 1186 §3.3).
//!
//! The property bounds the longest run between two returns of the interface, of a call
//! offered one unit of budget, at every size a product can reach
//! (`envelopes::PRODUCT`). The suite beside it brackets every
//! call on fifteen trees, each of one size. This one asks the question along each size
//! by itself: every call a host makes on a job (`Call`), in every world
//! (`worlds::AXES`, one for each size an input has), at a size and at four times it. A cell is one call in one world. Its
//! reading is the longest run of that call, and beside it the longest run of the sweep
//! that leads to the call, by the suites' bracket, each bracket read at the middle of
//! three passes (`judged`). A cell grows when its
//! reading at the larger size is more than one and a half times that at the smaller.
//! Then it has a slope, in instructions a unit of the size, and the size at which the
//! line through the two readings passes 1,000,000: measured where that is between the
//! two sizes, and otherwise extrapolated along the line, which gives a size too large
//! for a run that grows faster than its input. Four envelopes are counted beside the
//! table (`envelopes`): the growing cells that cross inside a core session's limits
//! and inside a large page, the cells past the bound at the sizes the two apps reach,
//! which are read themselves, and the property's own, whose sites are listed
//! (`table::sites_of`): the property fails by each site that crosses inside it, and
//! holds when the record names none.
//!
//! One test reads every cell and prints the whole table, the growing cells first by
//! the size at which they cross; it stops at none of them and fixes nothing. The table
//! is recorded in `growth.tsv` and the test fails when what it reads differs from the
//! record: a cell that appears, goes or stops applying, or a reading that moves past
//! the tolerance (`table::differences`), and prints beside each differing cell the three
//! passes' readings of the brackets it was read at. `EXACT_LAYOUT_GROWTH_OUTPUT` names
//! a file the table read is written to.
//! The counter is the process's, so the table is read alone:
//! `cargo test --release -p exact-core-layout --test growth -- --ignored
//! --test-threads=1 --nocapture`. No unit runs it: it is run by hand against its
//! record until the judge holds under concurrent runs (LLP 1186 §3.3).
//!
//! The scripts make the same calls in every world (`scripts`), and one more drives the
//! core's layout driver over it (`driver`), whose calls are rows too: the cell says
//! which script held its longest run, and for a poll which frame it stepped. A call a
//! world's scripts cannot make is marked `n/a` with the reason the script found, never
//! left out.
//!
//! A call is read as its host makes it, and a host makes it in more ways than a unit a
//! poll to the end. Four of them are rows of their own, so that a call bounded only on
//! the way a script happens to make it reads as growing: a call offered a large
//! budget, which the property does not bound and whose crossings are no sites of it
//! (`Call::whole`); the call that ends a layout, a revalidation, a commit or a rollback, which
//! frees what the others built; a cancellation where it costs most, searched for
//! (`scripts::peaked`); and a rollback a unit a call, which every kept script makes.
//!
//! The readings are taken under the suites' allocator (`resident.rs`), so a block's
//! size costs its allocation nothing here: the platform allocator's own work on a large
//! block is the limit the property already states, and this table does not read it.
//! The shaper is the deterministic one, so a host's own shaper is not read either.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[allow(dead_code)]
#[path = "../../cost/src/counter.rs"]
mod counter;
#[path = "growth/defects.rs"]
mod defects;
#[path = "growth/driver.rs"]
mod driver;
#[path = "growth/envelopes.rs"]
mod envelopes;
#[path = "growth/fallback.rs"]
mod fallback;
#[path = "../../cost/src/resident.rs"]
mod resident;
#[path = "growth/scripts.rs"]
mod scripts;
#[path = "growth/sites.rs"]
mod sites;
#[path = "growth/table.rs"]
mod table;
#[path = "growth/worlds.rs"]
mod worlds;

use std::cell::Cell as Held;
use std::collections::BTreeMap;
use table::{Cell, Reading};
use worlds::{Axis, World};

/// LLP 1186 §3.3, "Longest run".
pub const BOUND: u64 = 1_000_000;
/// The passes of each world that are read, after one that is not: the unread pass
/// leaves the process holding the blocks a reading uses. A bracket is read at the
/// middle of the three (`judged`).
const PASSES: usize = 3;

/// A call a host makes on a job, its release owner or its arena: a row of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Call {
    Owner,
    Job,
    IntoJob,
    Start,
    Step,
    Reply,
    StepUnshaped,
    ReplyFailed,
    Write,
    Cancel,
    Release,
    Accessors,
    PaintOrder,
    Sticky,
    StateText,
    InternLines,
    Begin,
    Insert,
    InsertShared,
    SetStyle,
    SetSharedStyle,
    SetLeaf,
    SetText,
    Reparent,
    RemoveBegin,
    RemoveStep,
    MarkDirty,
    InternCalc,
    Revalidate,
    RevalidatePoll,
    RevalidateDrop,
    Commit,
    Rollback,
    Drop,
    Retire,
    OwnerStep,
    OwnerDrop,
    StepWhole,
    InternLinesWhole,
    RevalidatePollWhole,
    CommitWhole,
    RollbackWhole,
    OwnerStepWhole,
    CancelPeak,
    ReleasePeak,
    StepLast,
    RevalidateLast,
    CommitLast,
    RollbackLast,
    CoreBegin,
    CoreMount,
    CoreSetStyle,
    CoreSetText,
    CoreSetKind,
    CorePlace,
    CoreConstrain,
    CoreUnmount,
    CoreFlush,
    CoreFlushPoll,
    CoreFlushDrop,
    CoreCommit,
    CoreRollback,
    CoreRetire,
    CoreFlushPollWhole,
    CoreCommitWhole,
    CoreRollbackWhole,
    CoreFlushLast,
    CoreCommitLast,
    CoreRollbackLast,
}
impl Call {
    /// What a host reads of an accepted layout.
    pub const READS: [Call; 5] = [
        Call::Accessors,
        Call::PaintOrder,
        Call::Sticky,
        Call::StateText,
        Call::InternLines,
    ];
    /// The calls a core session makes on its layout driver.
    pub const CORE: [Call; 20] = [
        Call::CoreBegin,
        Call::CoreMount,
        Call::CoreSetStyle,
        Call::CoreSetText,
        Call::CoreSetKind,
        Call::CorePlace,
        Call::CoreConstrain,
        Call::CoreUnmount,
        Call::CoreFlush,
        Call::CoreFlushPoll,
        Call::CoreFlushDrop,
        Call::CoreCommit,
        Call::CoreRollback,
        Call::CoreRetire,
        Call::CoreFlushPollWhole,
        Call::CoreCommitWhole,
        Call::CoreRollbackWhole,
        Call::CoreFlushLast,
        Call::CoreCommitLast,
        Call::CoreRollbackLast,
    ];
    pub const ALL: [Call; 69] = [
        Call::Owner,
        Call::Job,
        Call::IntoJob,
        Call::Start,
        Call::Step,
        Call::Reply,
        Call::StepUnshaped,
        Call::ReplyFailed,
        Call::Write,
        Call::Cancel,
        Call::Release,
        Call::Accessors,
        Call::PaintOrder,
        Call::Sticky,
        Call::StateText,
        Call::InternLines,
        Call::Begin,
        Call::Insert,
        Call::InsertShared,
        Call::SetStyle,
        Call::SetSharedStyle,
        Call::SetLeaf,
        Call::SetText,
        Call::Reparent,
        Call::RemoveBegin,
        Call::RemoveStep,
        Call::MarkDirty,
        Call::InternCalc,
        Call::Revalidate,
        Call::RevalidatePoll,
        Call::RevalidateDrop,
        Call::Commit,
        Call::Rollback,
        Call::Drop,
        Call::Retire,
        Call::OwnerStep,
        Call::OwnerDrop,
        Call::StepWhole,
        Call::InternLinesWhole,
        Call::RevalidatePollWhole,
        Call::CommitWhole,
        Call::RollbackWhole,
        Call::OwnerStepWhole,
        Call::CancelPeak,
        Call::ReleasePeak,
        Call::StepLast,
        Call::RevalidateLast,
        Call::CommitLast,
        Call::RollbackLast,
        Call::CoreBegin,
        Call::CoreMount,
        Call::CoreSetStyle,
        Call::CoreSetText,
        Call::CoreSetKind,
        Call::CorePlace,
        Call::CoreConstrain,
        Call::CoreUnmount,
        Call::CoreFlush,
        Call::CoreFlushPoll,
        Call::CoreFlushDrop,
        Call::CoreCommit,
        Call::CoreRollback,
        Call::CoreRetire,
        Call::CoreFlushPollWhole,
        Call::CoreCommitWhole,
        Call::CoreRollbackWhole,
        Call::CoreFlushLast,
        Call::CoreCommitLast,
        Call::CoreRollbackLast,
    ];
    /// The call this one is another way of making, where its runs are that call's and
    /// at that call's sites: a poll that takes one charge whatever it is offered, the
    /// call that ends what a unit a call led to, and a cancellation where it costs
    /// most. A call that takes every charge it is offered has a site of its own.
    pub fn like(self) -> Option<Call> {
        Some(match self {
            Call::InternLinesWhole => Call::InternLines,
            Call::RevalidatePollWhole | Call::RevalidateLast => Call::RevalidatePoll,
            Call::StepLast => Call::Step,
            Call::CommitLast => Call::Commit,
            Call::RollbackLast => Call::Rollback,
            Call::CancelPeak => Call::Cancel,
            Call::ReleasePeak => Call::Release,
            Call::CoreFlushPollWhole | Call::CoreFlushLast => Call::CoreFlushPoll,
            Call::CoreCommitLast => Call::CoreCommit,
            Call::CoreRollbackLast => Call::CoreRollback,
            _ => return None,
        })
    }
    /// Whether the call is one offered every unit a budget holds. The property is of a
    /// call offered one unit; these rows read what a caller that offers more gets.
    pub fn whole(self) -> bool {
        matches!(
            self,
            Call::StepWhole
                | Call::InternLinesWhole
                | Call::RevalidatePollWhole
                | Call::CommitWhole
                | Call::RollbackWhole
                | Call::OwnerStepWhole
                | Call::CoreFlushPollWhole
                | Call::CoreCommitWhole
                | Call::CoreRollbackWhole
        )
    }
    pub fn name(self) -> &'static str {
        match self {
            Call::Owner => "LayoutReleases::default",
            Call::Job => "LayoutReleases::job",
            Call::IntoJob => "LayoutReleases::into_job",
            Call::Start => "start",
            Call::Step => "step",
            Call::Reply => "deliver_shaping",
            Call::StepUnshaped => "step after a failed reply",
            Call::ReplyFailed => "deliver_shaping of a failure",
            Call::Write => "write",
            Call::Cancel => "cancel",
            Call::Release => "drain_releases",
            // `arena`, `tree`, `accepted_root`, `consecutive_cancellations`,
            // `queued_writes`, `releases`, `accepted_fragment` and
            // `accepted_child_layout`, a bracket each: the row is the longest.
            Call::Accessors => "accessors",
            Call::PaintOrder => "paint_order",
            Call::Sticky => "sticky_constraints",
            Call::StateText => "state_text",
            // A lookup of lines made and each of its polls, a bracket each.
            Call::InternLines => "FragmentArena::poll_lines",
            Call::Begin => "begin_txn",
            Call::Insert => "txn_insert",
            Call::InsertShared => "txn_insert_shared",
            Call::SetStyle => "txn_set_style",
            Call::SetSharedStyle => "txn_set_shared_style",
            Call::SetLeaf => "txn_set_leaf",
            Call::SetText => "txn_set_text",
            Call::Reparent => "txn_reparent",
            Call::RemoveBegin => "txn_remove_begin",
            Call::RemoveStep => "txn_remove_step",
            Call::MarkDirty => "mark_dirty",
            Call::InternCalc => "intern_calc",
            Call::Revalidate => "txn_revalidate_roots",
            Call::RevalidatePoll => "LayoutCheckpoints::poll",
            Call::RevalidateDrop => "drop of a revalidation",
            Call::Commit => "commit_txn",
            Call::Rollback => "rollback_txn",
            Call::Drop => "drop of a job",
            Call::Retire => "retire",
            Call::OwnerStep => "LayoutReleases::step",
            Call::OwnerDrop => "drop of a drained owner",
            // A call offered every unit a budget holds.
            Call::StepWhole => "step with a large budget",
            Call::InternLinesWhole => "FragmentArena::poll_lines with a large budget",
            Call::RevalidatePollWhole => "LayoutCheckpoints::poll with a large budget",
            Call::CommitWhole => "commit_txn with a large budget",
            Call::RollbackWhole => "rollback_txn with a large budget",
            Call::OwnerStepWhole => "LayoutReleases::step with a large budget",
            // A layout cancelled where that costs most, and each release after it.
            Call::CancelPeak => "cancel at the peak of a layout",
            Call::ReleasePeak => "drain_releases after a cancel at the peak",
            // The call that answers, of those a unit each that lead to it.
            Call::StepLast => "the step that ends a layout",
            Call::RevalidateLast => "the poll that ends a revalidation",
            Call::CommitLast => "the call that ends a commit",
            Call::RollbackLast => "the call that ends a rollback",
            Call::CoreBegin => "core driver: begin",
            Call::CoreMount => "core driver: mount",
            Call::CoreSetStyle => "core driver: set_style",
            Call::CoreSetText => "core driver: set_text",
            Call::CoreSetKind => "core driver: set_kind",
            Call::CorePlace => "core driver: place_before",
            Call::CoreConstrain => "core driver: constrain_root",
            Call::CoreUnmount => "core driver: unmount",
            Call::CoreFlush => "core driver: flush_at",
            Call::CoreFlushPoll => "core driver: poll of a flush",
            Call::CoreFlushDrop => "core driver: drop of a flush",
            Call::CoreCommit => "core driver: commit_step",
            Call::CoreRollback => "core driver: rollback_step",
            Call::CoreRetire => "core driver: retire",
            Call::CoreFlushPollWhole => "core driver: poll of a flush with a large budget",
            Call::CoreCommitWhole => "core driver: commit_step with a large budget",
            Call::CoreRollbackWhole => "core driver: rollback_step with a large budget",
            Call::CoreFlushLast => "core driver: the poll that ends a flush",
            Call::CoreCommitLast => "core driver: the step that ends a commit",
            Call::CoreRollbackLast => "core driver: the step that ends a rollback",
        }
    }
}

/// One call: its instructions, and for a poll the frame it stepped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bracket {
    call: Call,
    instructions: u64,
    detail: &'static str,
}

/// The calls of one script in one world, in order.
#[derive(Default)]
pub struct Trace {
    runs: Vec<Bracket>,
    /// Whether the calls are made and not kept: the turns that lead to those read.
    unread: bool,
    /// Calls the script could not make in this world, each with why.
    skipped: Vec<(Call, &'static str)>,
    /// The writes a plain job held queued once it had queued the world's.
    pub queued: usize,
}
impl Trace {
    /// One bracket of the counter around `f`, which is one call.
    pub fn read<T>(&mut self, call: Call, f: impl FnOnce() -> T) -> T {
        if self.unread {
            return f();
        }
        let (value, cost) = counter::measured(f);
        self.runs.push(Bracket {
            call,
            instructions: cost.instructions,
            detail: "",
        });
        value
    }
    /// Reads the call just read as `call` too: the one that ends what the calls of its
    /// kind before it went on with, kept apart from them.
    pub fn also(&mut self, call: Call) {
        if let Some(&read) = self.runs.last().filter(|_| !self.unread) {
            self.runs.push(Bracket { call, ..read });
        }
    }
    /// The longest run read.
    pub fn dearest(&self) -> u64 {
        let runs = self.runs.iter().map(|run| run.instructions);
        runs.max().unwrap_or(0)
    }
    /// A trace of calls that are made and not kept.
    pub fn unread() -> Self {
        Trace {
            unread: true,
            ..Default::default()
        }
    }
    /// Says what the call just read did: for a poll, the frame it stepped.
    pub fn detail(&mut self, detail: &'static str) {
        if let Some(read) = self.runs.last_mut().filter(|_| !self.unread) {
            read.detail = detail;
        }
    }
    /// Says why the script does not make `calls` in this world: once for each call.
    pub fn skip(&mut self, calls: &[Call], why: &'static str) {
        for &call in calls {
            if !self.skipped.iter().any(|skipped| skipped.0 == call) {
                self.skipped.push((call, why));
            }
        }
    }
}

/// One script's run in one world: its name, its calls, and the panic that ended it.
struct Run {
    script: &'static str,
    trace: Trace,
    fault: Option<String>,
}

type Script<'a> = &'a dyn Fn(World, &mut Trace);

fn run(axis: &Axis, size: usize, script: &'static str, list: Vec<Bracket>, play: Script) -> Run {
    let mut trace = Trace {
        runs: list,
        ..Default::default()
    };
    let played = std::panic::AssertUnwindSafe(|| play((axis.build)(size), &mut trace));
    let fault = std::panic::catch_unwind(played).err().map(|panic| {
        let text = panic.downcast_ref::<String>().map(String::as_str);
        text.or(panic.downcast_ref::<&str>().copied())
            .unwrap_or("a panic")
            .to_string()
    });
    Run {
        script,
        trace,
        fault,
    }
}

/// Every script in one world at one size: one pass. Each script writes its calls to
/// the next of `lists`, or to a list of its own where there is none. `peak` is where
/// a cancellation costs most in this world at this size, once a pass has found it.
fn pass(
    axis: &Axis,
    size: usize,
    lists: Vec<Vec<Bracket>>,
    peak: &Held<Option<usize>>,
) -> Vec<Run> {
    let mut lists = lists.into_iter();
    let mut play = |script, play: Script| {
        let list = lists.next().unwrap_or_default();
        run(axis, size, script, list, play)
    };
    let mut runs = vec![play("plain", &scripts::plain)];
    if runs[0].trace.runs.iter().any(|r| r.call == Call::Reply) {
        runs.push(play("failed-shaping", &scripts::failed));
    }
    runs.push(play("reads", &scripts::read));
    for (kind, name, _) in scripts::Kind::ALL {
        let kept = move |world: World, t: &mut Trace| scripts::kept(world, kind, t);
        runs.push(play(name, &kept));
    }
    runs.push(play("core-driver", &driver::driven));
    runs.push(play("whole", &scripts::whole));
    for (kind, _, name) in scripts::Kind::ALL {
        let kept = move |world: World, t: &mut Trace| scripts::kept_whole(world, kind, t);
        runs.push(play(name, &kept));
    }
    runs.push(play("whole:core-driver", &driver::driven_whole));
    let again = || (axis.build)(size);
    let peaked = |world: World, t: &mut Trace| scripts::peaked(world, &again, peak, t);
    runs.push(play("peak", &peaked));
    runs
}

/// Each bracket of one script judged over its three passes: the middle of the three
/// passes' readings, and nothing else. The noise only adds: the kernel's instructions
/// on a bracket it interrupts are counted with the call's and nothing is taken away
/// (4,112 to 36,266 of them on 562 of 300,000 brackets of a fixed loop on a loaded
/// machine), so a pass reads the call's own count or more and never less. The middle
/// of three is therefore the call's own count unless two passes are interrupted at one
/// bracket, which one interrupted pass cannot bring about, and unlike the least of
/// three it still reads a cost the call bears on two passes. Passes that made
/// different calls are no readings of one call: `None`.
fn judged(passes: [&Trace; PASSES]) -> Option<Vec<Judged>> {
    let first = &passes[0].runs;
    if passes.iter().any(|p| p.runs.len() != first.len()) {
        return None;
    }
    let mut judged = Vec::with_capacity(first.len());
    for (i, bracket) in first.iter().enumerate() {
        if passes.iter().any(|p| p.runs[i].call != bracket.call) {
            return None;
        }
        let raw = passes.map(|p| p.runs[i].instructions);
        let mut sorted = raw;
        sorted.sort_unstable();
        judged.push((bracket.call, sorted[1], bracket.detail, raw));
    }
    Some(judged)
}

/// A call, the middle of its three passes' readings, for a poll the frame it stepped,
/// and the three readings in the passes' order.
type Judged = (Call, u64, &'static str, [u64; PASSES]);

/// What one world at one size reads of each call, and why it reads nothing of a call.
#[derive(Default)]
struct Reads {
    calls: BTreeMap<Call, Reading>,
    why_not: BTreeMap<Call, String>,
    /// Scripts whose passes made different calls: read a pass at a time, raw.
    unaligned: Vec<&'static str>,
    queued: usize,
}

/// Folds one script's judged calls into what the world reads of each call: the call's
/// own longest run, and the longest run of the script up to and including it, each
/// with the three passes' readings of the bracket it is.
fn fold(calls: &mut BTreeMap<Call, Reading>, script: &'static str, judged: &[Judged]) {
    let Some(&(mut at, _, _, mut passes)) = judged.first() else {
        return;
    };
    let mut most = 0;
    for &(call, instructions, detail, raw) in judged {
        if instructions > most {
            (most, at, passes) = (instructions, call, raw);
        }
        let reading = calls.entry(call).or_insert(Reading {
            own: 0,
            script,
            detail,
            sweep: 0,
            dearest: call,
            raw: [[0; PASSES]; 2],
        });
        if instructions > reading.own {
            (reading.own, reading.script, reading.detail) = (instructions, script, detail);
            reading.raw[0] = raw;
        }
        if most > reading.sweep {
            (reading.sweep, reading.dearest, reading.raw[1]) = (most, at, passes);
        }
    }
}

/// One script's calls in each of the passes read.
fn traces(passes: &[Vec<Run>; PASSES], script: usize) -> [&Trace; PASSES] {
    std::array::from_fn(|pass| &passes[pass][script].trace)
}

/// One world at one size: an unread pass, then the three read.
fn read(axis: &Axis, size: usize) -> Reads {
    // The unread pass leaves the process holding the blocks a reading uses, and says
    // how many calls each script makes. Every list the readings write is taken before
    // the first of them: one taken between two passes takes a block a job freed, and
    // the job then asks the platform for another inside a bracket.
    let peak = Held::new(None);
    let calls: Vec<usize> = pass(axis, size, vec![], &peak)
        .iter()
        .map(|run| run.trace.runs.len())
        .collect();
    let lists = || {
        calls
            .iter()
            .map(|&calls| Vec::with_capacity(calls))
            .collect()
    };
    let lists: [Vec<Vec<Bracket>>; PASSES] = std::array::from_fn(|_| lists());
    let passes: [Vec<Run>; PASSES] = lists.map(|lists| pass(axis, size, lists, &peak));
    let mut reads = Reads::default();
    for (i, first) in passes[0].iter().enumerate() {
        let traces = traces(&passes, i);
        match judged(traces) {
            Some(judged) => fold(&mut reads.calls, first.script, &judged),
            None => {
                reads.unaligned.push(first.script);
                for trace in traces {
                    // One pass's reading stands for all three.
                    let raw = trace.runs.iter();
                    let raw = raw.map(|r| (r.call, r.instructions, r.detail, [r.instructions; 3]));
                    fold(&mut reads.calls, first.script, &raw.collect::<Vec<_>>());
                }
            }
        }
        for run in passes.iter().map(|pass| &pass[i]) {
            for &(call, why) in &run.trace.skipped {
                reads.why_not.entry(call).or_insert(why.to_string());
            }
            if let Some(fault) = &run.fault {
                println!("FAULT {} {size} {}: {fault}", axis.name, run.script);
                for call in Call::ALL {
                    let why = format!("the script {} panicked: {fault}", run.script);
                    reads.why_not.entry(call).or_insert(why);
                }
            }
            reads.queued = reads.queued.max(run.trace.queued);
        }
    }
    reads
}

/// Why no script made `call` where none said why.
fn unmade(call: Call) -> &'static str {
    match call {
        Call::Reply | Call::StepUnshaped | Call::ReplyFailed => "the world posts no shaping batch",
        _ => "no script makes the call in this world",
    }
}

/// Every cell of one world: each call at the axis's size and at four times it, and at
/// the size the apps reach.
fn cells(axis: &Axis) -> Vec<Cell> {
    let (small, large) = (read(axis, axis.n), read(axis, 4 * axis.n));
    for (size, reads) in [(axis.n, &small), (4 * axis.n, &large)] {
        if !reads.unaligned.is_empty() {
            println!("UNALIGNED {} {size} {:?}", axis.name, reads.unaligned);
        }
        if axis.name == "queued-writes" {
            assert_eq!(
                reads.queued, size,
                "the world's writes were not held queued"
            );
        }
    }
    // The apps' size along this axis is read too, where it is under the two above.
    let apps = envelopes::limit(axis.name, envelopes::APPS);
    let apps = apps.filter(|&size| (size as usize) < axis.n);
    let apps = apps.map(|size| (size, read(axis, size as usize)));
    let cell = |call: Call| {
        let readings = small.calls.get(&call).zip(large.calls.get(&call));
        let why = small.why_not.get(&call).or(large.why_not.get(&call));
        let why = why.map_or(unmade(call), String::as_str);
        let mut cell = Cell::new(call, axis, readings.ok_or(why.to_string()));
        let at_apps = |(size, reads): &(u64, Reads)| {
            let read = reads.calls.get(&call)?;
            Some(((*size, read.own), read.raw[0]))
        };
        (cell.apps, cell.apps_raw) = apps.as_ref().and_then(at_apps).unzip();
        cell
    };
    Call::ALL.into_iter().map(cell).collect()
}

/// The whole table, read in one run: every call in every world. It prints every cell,
/// the growing ones first by the size at which they cross the bound, then the three
/// envelopes, and then fails if the table differs from the one recorded.
#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn every_call_at_every_size() {
    assert!(
        !cfg!(debug_assertions),
        "the bound is stated for a release build: cargo test --release"
    );
    resident::WIRED.store(true, std::sync::atomic::Ordering::Relaxed);
    let started = std::time::Instant::now();
    let silent = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut all = vec![];
    for axis in worlds::AXES {
        let at = std::time::Instant::now();
        all.extend(cells(axis));
        eprintln!("READ {} in {:?}", axis.name, at.elapsed());
    }
    std::panic::set_hook(silent);
    let text = table::write(&mut all);
    print!("{text}");
    println!("MATRIX read in {:?}", started.elapsed());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/growth.tsv");
    if let Some(out) = std::env::var_os("EXACT_LAYOUT_GROWTH_OUTPUT") {
        let out = std::path::PathBuf::from(out);
        assert_ne!(
            out.canonicalize().ok(),
            path.canonicalize().ok(),
            "write the candidate to a separate file"
        );
        std::fs::write(out, &text).unwrap();
    }
    let recorded = std::fs::read_to_string(&path).unwrap();
    let differences = table::differences(&text, &recorded);
    for difference in &differences {
        println!("DIFFERS {difference}");
    }
    // Each differing cell's readings as the three passes gave them.
    for cell in &all {
        let key = format!("{} in {}: ", cell.call.name(), cell.axis);
        if differences.iter().any(|d| d.starts_with(&key)) {
            println!("RAW {key}{}", cell.raw());
        }
    }
    assert!(
        differences.is_empty(),
        "{} cells differ from growth.tsv; inspect EXACT_LAYOUT_GROWTH_OUTPUT before \
         recording it",
        differences.len()
    );
}

/// One script read as a world's are: a pass that is not read, which leaves the process
/// holding the blocks a reading uses, then three, each bracket judged by the middle of
/// them. The lists the readings are written to are taken before the first.
fn thrice(mut script: impl FnMut(&mut Trace)) -> Vec<Judged> {
    let mut pass = |list: Vec<Bracket>| {
        let mut trace = Trace {
            runs: list,
            ..Default::default()
        };
        script(&mut trace);
        trace
    };
    let calls = pass(vec![]).runs.len();
    let lists: [Vec<Bracket>; PASSES] = std::array::from_fn(|_| Vec::with_capacity(calls));
    let passes = lists.map(pass);
    judged(passes.each_ref()).expect("the passes make the same calls")
}

/// A core turn in which every boundary holds, at a quarter of the size the property's
/// envelope gives it and at that size, 65,536 boundaries: every call of the turn is
/// under the bound. The matrix reads the same world along its size, where the turn
/// that mounts the rows is the dearest of the script and hides this one; here that
/// turn is not read. The readings are under the suites' allocator, as the table's
/// are, so this reads the same alone and after the table: under the platform's
/// allocator a list that takes its room once is mapped by the kernel in the poll that
/// asks for it, 3,085,990 to 8,691,097 instructions at 110,000 boundaries, which a
/// reading sheds only where another pass happened to be handed a block it had freed.
#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn each_call_of_a_turn_of_held_boundaries_is_under_the_bound() {
    assert!(!cfg!(debug_assertions));
    resident::WIRED.store(true, std::sync::atomic::Ordering::Relaxed);
    let axis = worlds::AXES.iter().find(|a| a.name == "held-boundaries");
    let axis = axis.expect("the world of held boundaries");
    let cap = envelopes::limit(axis.name, envelopes::PRODUCT).unwrap() as usize;
    for size in [cap / 4, cap] {
        let judged = thrice(|trace| driver::held((axis.build)(size), trace));
        let calls = judged.len();
        let dearest = judged.iter().max_by_key(|call| call.1).unwrap();
        println!(
            "HELD {size} boundaries: {} in {}, {calls} calls, read {:?}",
            dearest.1,
            dearest.0.name(),
            dearest.3
        );
        assert!(dearest.1 <= BOUND, "{size} boundaries: {dearest:?}");
    }
}

/// The judge, seeded: a bracket is read at the middle of its three passes' readings.
/// A pass with one bracket made dear is not read, whichever pass it is; two passes with
/// the same bracket made dear are read, at the cheaper of the two; and a reading of 0
/// comes only from three passes of which two read 0. Passes that made different calls
/// give no reading.
#[test]
fn a_call_is_judged_by_the_middle_of_its_three_passes() {
    let trace = |runs: &[(Call, u64)]| Trace {
        runs: runs
            .iter()
            .map(|&(call, instructions)| Bracket {
                call,
                instructions,
                detail: "",
            })
            .collect(),
        ..Default::default()
    };
    let middles = |passes: [&Trace; 3]| {
        let calls = judged(passes)?;
        Some(calls.iter().map(|call| call.1).collect::<Vec<_>>())
    };
    let quiet = trace(&[(Call::Start, 5_000), (Call::Step, 7_000)]);
    let dear = trace(&[(Call::Start, 5_000), (Call::Step, 40_000)]);
    for passes in [
        [&dear, &quiet, &quiet],
        [&quiet, &dear, &quiet],
        [&quiet, &quiet, &dear],
    ] {
        assert_eq!(middles(passes), Some(vec![5_000, 7_000]));
    }
    // The same bracket dear on two passes is the call's, at the cheaper of the two;
    // and each bracket is judged by itself.
    let again = trace(&[(Call::Start, 5_100), (Call::Step, 39_000)]);
    for passes in [
        [&quiet, &dear, &again],
        [&again, &quiet, &dear],
        [&dear, &again, &quiet],
    ] {
        assert_eq!(middles(passes), Some(vec![5_000, 39_000]));
    }
    // A reading of 0 is two passes' reading of 0, and one pass's is not read.
    let none = trace(&[(Call::Start, 0), (Call::Step, 0)]);
    let one = trace(&[(Call::Start, 0), (Call::Step, 9_321)]);
    assert_eq!(middles([&none, &one, &none]), Some(vec![0, 0]));
    assert_eq!(middles([&one, &none, &dear]), Some(vec![0, 9_321]));
    assert_eq!(middles([&none, &quiet, &dear]), Some(vec![5_000, 7_000]));
    // The three readings are kept in the passes' order beside the middle.
    let kept = judged([&quiet, &dear, &again]).unwrap();
    assert_eq!(kept[1], (Call::Step, 39_000, "", [7_000, 40_000, 39_000]));
    let other = trace(&[(Call::Start, 5_000), (Call::Cancel, 7_000)]);
    assert_eq!(middles([&quiet, &quiet, &other]), None);
    assert_eq!(middles([&quiet, &trace(&[(Call::Start, 1)]), &quiet]), None);
}

/// A call's own run is its longest bracket, with the frame that bracket stepped, and
/// its sweep is the longest bracket of the script up to it, named by the call that
/// holds it.
#[test]
fn a_sweep_is_the_longest_run_that_leads_to_a_call() {
    let mut calls = BTreeMap::new();
    let script = [
        (Call::Start, 900, "", [900, 901, 899]),
        (Call::Step, 40_000, "block.layout", [40_000, 39_000, 41_000]),
        (Call::Step, 300, "no frame", [300; 3]),
        (Call::Cancel, 500, "", [500, 9_000, 400]),
    ];
    fold(&mut calls, "plain", &script);
    let late = [(Call::Start, 2_000, "", [2_000; 3])];
    fold(&mut calls, "failed-shaping", &late);
    let read = |call| {
        let r: &Reading = &calls[&call];
        (r.own, r.script, r.detail, r.sweep, r.dearest)
    };
    let start = (2_000, "failed-shaping", "", 2_000, Call::Start);
    assert_eq!(read(Call::Start), start);
    let step = (40_000, "plain", "block.layout", 40_000, Call::Step);
    assert_eq!(read(Call::Step), step);
    assert_eq!(read(Call::Cancel), (500, "plain", "", 40_000, Call::Step));
    // A reading keeps the three passes' readings of the bracket it is, its own run's
    // and its sweep's.
    let dearest = [40_000, 39_000, 41_000];
    assert_eq!(calls[&Call::Step].raw, [dearest, dearest]);
    assert_eq!(calls[&Call::Cancel].raw, [[500, 9_000, 400], dearest]);
    assert_eq!(calls[&Call::Start].raw, [[2_000; 3]; 2]);
}

/// The instrument read on a call made for it: a host's call whose work is its input's
/// size reads as growing, at the slope the call has, and one whose work is fixed reads
/// flat. Without the first the table could pass while reading nothing. The counter is
/// the process's, so this is read alone, as the table is.
#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn a_seeded_call_that_grows_is_read_growing_and_a_fixed_one_flat() {
    fn work(units: usize) -> u64 {
        (0..units as u64 * 64).fold(0, |n, i| std::hint::black_box(n ^ i))
    }
    let axis = Axis {
        name: "seeded",
        unit: "units",
        n: 1_000,
        build: |_| unreachable!(),
    };
    let reads = |size: usize| {
        let traces: [Trace; PASSES] = std::array::from_fn(|_| {
            let mut t = Trace::default();
            t.read(Call::Start, || work(size));
            t.read(Call::Cancel, || work(50));
            t
        });
        let mut calls = BTreeMap::new();
        fold(&mut calls, "seeded", &judged(traces.each_ref()).unwrap());
        calls
    };
    let (small, large) = (reads(axis.n), reads(4 * axis.n));
    let cell = |call| Cell::new(call, &axis, Ok((&small[&call], &large[&call])));
    let grows = cell(Call::Start);
    assert_eq!(grows.verdict(), "GROWS", "{grows:?}");
    let growth = grows.growth.unwrap();
    assert!(growth.slope > 64., "64 iterations a unit: {growth:?}");
    // The fixed call follows the growing one, so its sweep grows and its own run does
    // not: it is read as led to by the growing call, not as growing.
    let fixed = cell(Call::Cancel);
    assert_eq!(fixed.verdict(), "lead", "{fixed:?}");
    assert_eq!(fixed.readings.unwrap().1.dearest, Call::Start);
}
