//! The worker's orderly close: after its last unit the thread closes the store's handle, so
//! the next launch opens a clean store and recovers nothing; a worker dropped without a
//! close, or whose close the store refused, leaves the recovery a stopped process needs.
//! The native store writes a stopped session's closing floor with the next launch's first
//! append, in place or into a fresh log file; after a close that append is the commit alone.
//! So each drive's second launch commits one row, and the log bytes that launch changed are
//! the observable: more after a stop than after a close. The file `0` beside the logs
//! changes at every start and is not read. SQLite's close is its handle's drop; the same
//! drive passes on it whichever way the first launch ends.

use crate::session_tests::Session;
use crate::tests::*;
use crate::*;
use exact_collection_door::CollectionKind::{Open, Read};
use exact_engine_api::Verdict;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// How the first launch ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// [`Worker::close`], then the drop.
    Close,
    /// The drop alone: a stop without a close.
    Drop,
}

/// What a drive saw: the close's answer (none for a drop), the closes the store was asked,
/// and the log bytes the second launch and its one commit changed, a fresh file whole.
#[derive(Debug, PartialEq)]
struct Seen {
    closed: Option<Result<usize, Refused>>,
    closes: usize,
    wrote: usize,
}

/// The bytes of `after` that differ from `before`, from the first to the last in each log;
/// a log `before` does not name counts whole.
fn wrote(after: &Logs, before: &Logs) -> usize {
    let span = |(name, length, differ): (String, usize, Option<(usize, usize)>)| match (
        before.contains_key(&name),
        differ,
    ) {
        (false, _) => length,
        (true, Some((first, last))) => last - first + 1,
        (true, None) => 0,
    };
    lengths(after, before).into_iter().map(span).sum()
}

type Logs = BTreeMap<String, Vec<u8>>;

/// The native store's log files under `path` (`<incarnation>/l<n>`) and their bytes.
fn logs(path: &Path) -> Logs {
    let log = |(name, _): &(String, Vec<u8>)| {
        let leaf = name.rsplit('/').next().unwrap_or_default();
        leaf.strip_prefix('l')
            .is_some_and(|n| n.parse::<u32>().is_ok())
    };
    files(path).into_iter().filter(log).collect()
}

/// Each log's name and length, then the first and last byte that differ from `before`.
fn lengths(logs: &Logs, before: &Logs) -> Vec<(String, usize, Option<(usize, usize)>)> {
    let differ = |name: &String, bytes: &Vec<u8>| {
        let old = before.get(name)?;
        let at = |i: &usize| old.get(*i) != bytes.get(*i);
        let range = 0..old.len().max(bytes.len());
        Some((range.clone().find(at)?, range.rev().find(at)?))
    };
    let each =
        |(name, bytes): (&String, &Vec<u8>)| (name.clone(), bytes.len(), differ(name, bytes));
    logs.iter().map(each).collect()
}

/// Notes through the worker: two adds, the first launch ends as `end` says, then a second
/// launch shows both rows and adds a third. Beside what it saw: each log's name and length
/// before the second launch and after its commit, with the first and last byte it changed.
fn drive<B: Backing>(end: End, seed: Seed, fault: Fault) -> (Seen, String) {
    let (_root, path) = directory();
    let dir = Dir::<B>::default();
    let bytes = envelope(NOTES);
    let next = Rc::new(Cell::new(1));
    let launch = || {
        let mut session = Session::new(&dir, &path, &bytes, counting(next.clone()));
        let opened = [(Open, Verdict::Accepted), (Read, Verdict::Accepted)];
        assert_eq!(session.serve(), opened);
        session
    };
    let mut first = launch();
    for title in ["alpha", "beta"] {
        type_draft(&mut first.engine, title);
        assert_eq!(press(&mut first.engine, "add"), Verdict::Accepted);
    }
    let served = first.serve();
    assert!(
        served.iter().all(|(_, v)| *v != Verdict::AppRefused),
        "{served:?}"
    );
    let shown = window(&first.engine);
    assert_eq!(shown.len(), 2, "both adds are shown");
    // The thread waits for a post with no slice owed: the units are done.
    let answers = first.pumped.answers as usize;
    assert!(first.worker.parked_after(answers), "the thread parks");
    first.worker.seed(seed);
    dir.arm(fault);
    let before = dir.counts();
    let closed = (end == End::Close).then(|| first.worker.close());
    // A close runs no unit: no read, commit or slice beside the store's close.
    assert_eq!(dir.counts(), before, "the close ran a unit");
    drop(first);
    let closes = dir.meter.lock().unwrap().closes;
    let logs_before = logs(&path);
    let mut second = launch();
    assert_eq!(
        window(&second.engine),
        shown,
        "the second launch shows the rows"
    );
    type_draft(&mut second.engine, "gamma");
    assert_eq!(press(&mut second.engine, "add"), Verdict::Accepted);
    let served = second.serve();
    assert!(
        served.iter().all(|(_, v)| *v != Verdict::AppRefused),
        "{served:?}"
    );
    assert_eq!(window(&second.engine).len(), 3, "the third add is shown");
    let answers = second.pumped.answers as usize;
    assert!(second.worker.parked_after(answers), "the thread parks");
    let logs_after = logs(&path);
    assert!(
        !logs_before.is_empty() || !B::RECOVERS_AT_OPEN,
        "a native store has a log"
    );
    let (before, after) = (
        lengths(&logs_before, &Logs::new()),
        lengths(&logs_after, &logs_before),
    );
    let logs = format!("{end:?} {seed:?} {fault:?}: logs before {before:?}, after {after:?}");
    println!("{logs}");
    let seen = Seen {
        closed,
        closes,
        wrote: wrote(&logs_after, &logs_before),
    };
    (seen, logs)
}

/// An orderly close's drive on `B`: one close asked and answered, nothing discarded.
fn closed<B: Backing>() -> Seen {
    let (seen, logs) = drive::<B>(End::Close, Seed::None, Fault::None);
    let asked = (seen.closed.clone(), seen.closes);
    assert_eq!(asked, (Some(Ok(0)), 1), "{logs}");
    seen
}

/// Check 1, with its control: on the native store, an orderly close leaves a store whose
/// next launch writes its commit alone; the same drive dropping the worker without a close
/// makes that launch write the stopped session's floor too.
#[test]
fn an_orderly_close_spares_the_next_native_launch_its_recovery() {
    let closed = closed::<Native>();
    let (dropped, logs) = drive::<Native>(End::Drop, Seed::None, Fault::None);
    assert_eq!(
        (dropped.closed.clone(), dropped.closes),
        (None, 0),
        "{logs}"
    );
    assert!(
        dropped.wrote > closed.wrote,
        "a stop without a close recovers: {} bytes after the close; {logs}",
        closed.wrote
    );
}

/// The seed of check 1: the thread drops the handle where it would close it and answers
/// the close as done. The next launch writes the floor a close would have spared it, which
/// refuses the seed.
#[test]
fn seeded_a_close_that_does_not_close_is_refused() {
    let closed = closed::<Native>();
    let (seeded, logs) = drive::<Native>(End::Close, Seed::NoClose, Fault::None);
    assert!(
        seeded.wrote > closed.wrote,
        "the seeded close was not refused: {} bytes after a close; {logs}",
        closed.wrote
    );
    println!("NoClose refused, the next launch wrote the floor: {seeded:?}; {logs}");
}

/// Check 2: on SQLite the close is the handle's drop, so the same drive passes whichever
/// way the first launch ends.
#[test]
fn an_orderly_close_on_sqlite_passes_as_a_drop_does() {
    let closed = closed::<Lite>();
    let (dropped, _) = drive::<Lite>(End::Drop, Seed::None, Fault::None);
    assert_eq!((dropped.closes, dropped.wrote), (0, closed.wrote));
}

/// Check 3: a close the store refuses is the close's answer; the handle is released, so the
/// next launch takes the directory, and on the native store recovers.
#[test]
fn a_refused_close_is_answered_and_the_next_launch_recovers() {
    let refused = Some(Err(Refused::Store(Refusal::HostFailure(
        "injected at a close".into(),
    ))));
    let native = drive::<Native>(End::Close, Seed::None, Fault::CloseFails).0;
    assert_eq!((native.closed, native.closes), (refused.clone(), 1));
    assert!(native.wrote > closed::<Native>().wrote, "{}", native.wrote);
    let lite = drive::<Lite>(End::Close, Seed::None, Fault::CloseFails).0;
    assert_eq!((lite.closed, lite.closes), (refused, 1));
    assert_eq!(lite.wrote, closed::<Lite>().wrote);
}

/// A fenced writer has no handle to close: its close answers as its units do, and a
/// second close of a worker finds its thread ended.
#[test]
fn a_fenced_writer_and_a_second_close_are_refused() {
    let (_root, path) = directory();
    let dir = Dir::<Lite>::default();
    let bytes = envelope(NOTES);
    let mut launch = Launch::new(&dir, &path, &bytes, counting(Rc::new(Cell::new(1))));
    assert_eq!(launch.serve(), [Verdict::Accepted, Verdict::Accepted]);
    dir.arm(Fault::FailAfterCommit);
    edit(&mut launch, Some("alpha"), "add");
    assert!(launch.writer.fenced(), "a host failure fenced the handle");
    let Launch { writer, .. } = launch;
    let recover = Refused::Origin(OriginRefusal::RecoveryRequired);
    assert_eq!(writer.close(), Err(recover));
    let session = Session::new(&dir, &path, &bytes, counting(Rc::new(Cell::new(9))));
    assert_eq!(session.worker.close(), Ok(0));
    assert_eq!(session.worker.close(), Err(Refused::Ended));
}

/// Where the edit is when the close is asked.
#[derive(Clone, Copy, Debug)]
enum Queued {
    /// Posted behind a read the thread is running: never taken.
    Posted,
    /// Running: held inside its commit.
    Running,
    /// Taken and refused busy once: waiting in the writer for its retry.
    Busy,
}

/// The close's answer, the capabilities answered, and the head's sequence at the next
/// launch: whether the edit landed.
type Ended = (Result<usize, Refused>, Vec<u32>, u64);

/// Open the origin, put the edit (capability 1) where `at` says, and close while the
/// thread is inside the held store call; the gate opens once the close has stopped the
/// worker. Each accepted item is answered or counted discarded, once.
fn queued<B: Backing>(at: Queued, seed: Seed) -> Ended {
    use crate::worker_tests::{edit, put, read, shape, Owner};
    let (_root, path) = directory();
    let dir = Dir::<B>::default();
    let mut owner = Owner::new(&dir, &path, seed).unwrap();
    let head = owner.opened().unwrap();
    let opened = owner.posts;
    let edited = edit(head, owner.epoch, 1, vec![put(shape(), "a", "title")]);
    if let Queued::Busy = at {
        dir.meter.lock().unwrap().busy = 1;
    }
    let gate = dir.hold(if let Queued::Posted = at { 'g' } else { 'c' });
    match at {
        Queued::Posted => owner.post(2, read(16)).unwrap(),
        Queued::Running | Queued::Busy => owner.post(1, edited.clone()).unwrap(),
    }
    assert!(gate.entered(), "the first unit did not start");
    if let Queued::Posted = at {
        owner.post(1, edited).unwrap();
    }
    let stopping = owner.worker.stopping();
    let closed = std::thread::scope(|scope| {
        scope.spawn(move || {
            assert!(stopping(), "the close did not stop the worker");
            drop(gate);
        });
        owner.worker.close()
    });
    let answered: Vec<u32> = owner.pump().into_iter().map(|(c, _)| c).collect();
    let discarded = closed.clone().unwrap_or_default();
    let accounted = answered.len() + discarded;
    assert_eq!(
        accounted as u64,
        owner.posts - opened,
        "{at:?}: {closed:?} {answered:?}"
    );
    drop(owner);
    let seq = Owner::new(&dir, &path, Seed::None)
        .unwrap()
        .opened()
        .unwrap()
        .seq;
    (closed, answered, seq)
}

/// Check 4: a close asked with an edit queued answers what happened to it. Posted and not
/// taken, or taken and refused busy, it is discarded unanswered, counted in the close's
/// answer, and not in the store; running, it finishes, is answered and lands, and the
/// close counts nothing.
#[test]
fn a_close_counts_the_queued_work_it_discards() {
    for (at, expected) in [
        (Queued::Posted, (Ok(1), vec![2], 0)),
        (Queued::Running, (Ok(0), vec![1], 1)),
        (Queued::Busy, (Ok(1), vec![], 0)),
    ] {
        assert_eq!(queued::<Native>(at, Seed::None), expected, "native {at:?}");
        assert_eq!(queued::<Lite>(at, Seed::None), expected, "sqlite {at:?}");
    }
}

/// The seed of check 4: the close does not count the edit it discarded before the thread
/// took it, so the posted work is neither answered nor counted.
#[test]
#[should_panic(expected = "Posted: Ok(0) [2]")]
fn seeded_a_close_that_does_not_count_what_it_discards() {
    let _ = queued::<Lite>(Queued::Posted, Seed::Uncounted);
}

#[test]
fn a_close_during_launch_keeps_admission_closed() {
    use crate::session_tests::{start, BOUND};
    use crate::worker_tests::open;
    use std::sync::mpsc;

    let (_root, path) = directory();
    let dir = Dir::<Lite>::default();
    let launching = dir.hold('n');
    let (closing, at_close) = mpsc::channel();
    let (resume, resumed) = mpsc::channel();
    let resumed = std::sync::Mutex::new(Some(resumed));
    let hook = dir.between.clone();
    let reply = move |report| {
        assert!(matches!(report, Report::Launched(Ok(_))));
        let resumed = resumed.lock().unwrap().take().unwrap();
        let closing = closing.clone();
        *hook.lock().unwrap() = Some(Box::new(move || {
            closing.send(()).unwrap();
            resumed.recv_timeout(BOUND).unwrap();
        }));
    };
    let launch = start(&dir, &path, &envelope(NOTES));
    let worker = Worker::start(launch, reply, || {}).unwrap();
    assert!(launching.entered(), "the launch did not start");
    let stopping = worker.stopping();
    std::thread::scope(|scope| {
        let closing = scope.spawn(|| worker.close());
        let stopped = stopping();
        drop(launching);
        assert!(stopped, "the close did not stop admission");
        at_close.recv_timeout(BOUND).unwrap();
        let work = Posted::Origin(CollectionWork {
            capability: 1,
            op: open(),
        });
        let posted = worker.post(work.clone());
        resume.send(()).unwrap();
        assert_eq!(
            posted,
            Err(NotPosted {
                why: Refused::Ended,
                work,
            })
        );
        assert_eq!(closing.join().unwrap(), Ok(0));
    });
}
