//! A person's read and one-row edit beside a catch-up (LLP 1172.026.004 §5, W10). The
//! worker's queue is modelled as `session.mjs` serves it, over the real store and the
//! real debt: one turn of its loop is a call of the worker's own, a held reply posted,
//! or the request at the head served. A page sends the burst of §3, each batch posted
//! on the reply to the one before, and a person's actions go through the same queue.
//!
//! The law, in the worker's own calls. Workload: a store of R rows at rest, a burst of
//! B strict batches of 100 rows, and behind every fifth batch a window, a strict
//! one-row edit and a get of the edited row, posted with the batch or during the second
//! call that follows it. Counted: the calls between a request's arrival and its reply,
//! the call under way at its arrival among them. Bound: 1 for a read at any R and B, and
//! 1 for an edit that finds the logs under the share; every read sees the last commit
//! posted before it; and the burst's own calls between two replies are those of the
//! worker that made a commit wait at the head, one reply earlier.
use super::burst::{spread, Over};
use super::even::{filled, Burst, Reading};
use super::pace::{batch, Session, Shape};
use crate::debt::{Seed, SHARE};
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Refusal, Store};
use exact_store_web::{Options, Pace};
use std::collections::VecDeque;

/// How the worker serves its queue.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Worker {
    /// A commit at the head is applied, its reply is held while the module says that
    /// commit waits, and between two calls a request is served unless it is a commit
    /// that the module says waits too.
    Sound,
    /// A commit waits at the head for the calls and is answered as it is applied: the
    /// worker before this law.
    HeadWaits,
    /// That worker with a read served ahead of the commit that waits before it.
    ReadsAhead,
    /// Holds a reply and serves nothing until it is posted.
    ServesNothing,
    /// Asks the module of every commit as of a large one.
    NoneLight,
    /// Holds a reply while the module says any work is in flight.
    HoldsFlight,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// A strict batch of 100 rows from this row.
    Batch(u64),
    /// A strict commit of this one row.
    Edit(u64),
    /// A range of 50 rows from this row.
    Window(u64),
    /// A get of this row.
    Get(u64),
}

/// A request in the queue: the byte its rows carry or must show, a commit's request
/// bytes, the worker's calls when it was posted, and for a commit whether the logs
/// stood under the share when it reached the head.
#[derive(Clone, Copy, Debug)]
struct Posted {
    ask: Ask,
    salt: u8,
    bytes: usize,
    at: u64,
    under: Option<bool>,
}

/// What one burst counted.
#[derive(Clone, Debug, Default)]
struct Yielded {
    /// The calls between arrival and reply of each read, and of each edit with whether
    /// the logs stood under the share.
    reads: Vec<u64>,
    edits: Vec<(u64, bool)>,
    /// The reads that did not show the last commit posted before them.
    unseen: u64,
    /// The worker's calls between one batch's reply and the next, in order.
    gaps: Vec<u64>,
    refused: u64,
    /// The most the logs held of the bound nearest, in parts of `Pace::FULL`.
    peak: u64,
}

fn key(row: u64) -> Vec<u8> {
    format!("{row:040}").into_bytes()
}

/// Rows of the marks whose values are all `salt`, so a read tells which commit it saw.
fn salted(from: u64, rows: u64, salt: u8) -> Batch {
    let plain = batch(Shape::Marks, from, rows);
    let put = |(key, value): (&[u8], Option<&[u8]>)| {
        Operation::Put(key.to_vec(), vec![salt; value.map_or(0, <[u8]>::len)])
    };
    Batch::new(plain.entries().map(put)).unwrap()
}

/// The bytes of the request that carries a batch (`INTERFACE.md`).
fn request(batch: &Batch) -> usize {
    let edit = |(key, value): (&[u8], Option<&[u8]>)| 8 + key.len() + value.map_or(0, <[u8]>::len);
    4 + batch.entries().map(edit).sum::<usize>()
}

fn under(store: &Session) -> bool {
    SHARE.1 * store.store.written().held <= SHARE.0 * Pace::FULL
}

struct Queue<'a> {
    store: &'a mut Session,
    worker: Worker,
    waiting: VecDeque<Posted>,
    /// A commit whose reply is held, and whether it was accepted.
    held: Option<(Posted, bool)>,
    calls: u64,
    counted: Yielded,
}

enum Turn {
    Call,
    /// A reply, and whether it is an accepted commit's or a read's that showed its bytes.
    Reply(Posted, bool),
    Idle,
}

impl Queue<'_> {
    fn post(&mut self, ask: Ask, salt: u8, into: u64) {
        let bytes = match ask {
            Ask::Batch(from) => request(&salted(from, 100, salt)),
            Ask::Edit(row) => request(&salted(row, 1, salt)),
            _ => 0,
        };
        self.waiting.push_back(Posted {
            ask,
            salt,
            bytes,
            at: self.calls - into,
            under: None,
        });
    }

    /// A person's actions, posted behind the batch `last`: a window over its first
    /// rows, an edit of one of its other rows and a get of that row. `into` is 1 where
    /// they are posted during a call, which is then counted with their wait.
    fn person(&mut self, (from, salt): (u64, u8), into: u64) {
        self.post(Ask::Window(from), salt, into);
        self.post(Ask::Edit(from + 60), salt + 100, into);
        self.post(Ask::Get(from + 60), salt + 100, into);
    }

    /// What the module says of a commit, as this worker asks: with its request bytes,
    /// and with none where no commit is asked of, as the worker's JavaScript passes.
    fn asks(&self, posted: Option<&Posted>) -> u32 {
        let sized = !matches!(
            self.worker,
            Worker::HeadWaits | Worker::ReadsAhead | Worker::NoneLight
        );
        let bytes = [usize::MAX, posted.map_or(0, |posted| posted.bytes)][usize::from(sized)];
        self.store.debt.state(bytes)
    }

    /// A read, and whether it showed the bytes of the last commit posted before it.
    fn read(&mut self, posted: &Posted) -> bool {
        let owed = self.store.store.written().owes;
        let salt = posted.salt;
        let salted = |value: &[u8]| value.len() == 300 && value.iter().all(|byte| *byte == salt);
        let seen = match posted.ask {
            Ask::Window(from) => {
                let (low, mut next, mut seen) = (key(from), from, true);
                let range = Range {
                    lo: Bound::Included(&low),
                    hi: Bound::Unbounded,
                    limit: 50,
                    reverse: false,
                };
                let ranged = self.store.store.range(range, &mut |found, value| {
                    seen &= found == key(next) && salted(value);
                    next += 1;
                    true
                });
                ranged == Ok(()) && seen && next == from + 50
            }
            Ask::Get(row) => {
                let found = self.store.store.get(&key(row)).unwrap();
                found.is_some_and(|value| salted(&value))
            }
            _ => unreachable!(),
        };
        self.store.debt.read(owed, self.store.store.written());
        seen
    }

    /// One turn of the worker's loop (`pump` and `own` in `session.mjs`).
    fn turn(&mut self) -> Turn {
        let old = matches!(self.worker, Worker::HeadWaits | Worker::ReadsAhead);
        let due = self.waiting.front().is_some_and(|head| head.bytes != 0);
        if let (true, Some(head)) = (due, self.waiting.front_mut()) {
            head.under.get_or_insert(under(self.store));
        }
        let (head, held) = (self.waiting.front().copied(), self.held.map(|held| held.0));
        // A commit at the head waits behind a held reply and nowhere else; the worker
        // before this law made it wait wherever the module said a commit does.
        let due = due && (old || held.is_some());
        let owed = self.asks(if due { head.as_ref() } else { held.as_ref() });
        let holds = held.is_some() && self.asks(held.as_ref()) == 1;
        // A held reply is posted as soon as the module says its commit waits no more.
        let flies = self.worker == Worker::HoldsFlight && owed != 0;
        if let (Some((held, good)), false) = (self.held, holds || flies) {
            self.held = None;
            return Turn::Reply(held, good);
        }
        let nothing = self.worker == Worker::ServesNothing && holds;
        if owed != 0 && (head.is_none() || (owed == 1 && due) || nothing) {
            let read = self.waiting.iter().position(|posted| posted.bytes == 0);
            if let (Worker::ReadsAhead, Some(place), true) = (self.worker, read, due) {
                let read = self.waiting.remove(place).unwrap();
                let seen = self.read(&read);
                return Turn::Reply(read, seen);
            }
            let _ = self.store.maintain();
            self.calls += 1;
            return Turn::Call;
        }
        let Some(head) = self.waiting.pop_front() else {
            return Turn::Idle;
        };
        let batch = match head.ask {
            Ask::Batch(from) => salted(from, 100, head.salt),
            Ask::Edit(row) => salted(row, 1, head.salt),
            _ => {
                let seen = self.read(&head);
                return Turn::Reply(head, seen);
            }
        };
        let result = self.store.commit(&batch, Durability::Strict);
        let peak = self.store.store.written().held;
        self.counted.peak = self.counted.peak.max(peak);
        let good = match result {
            Ok(()) => true,
            Err(Refusal::Busy) => false,
            Err(refusal) => panic!("a commit was refused: {refusal}"),
        };
        // Its reply, an acceptance or a refusal, is held while the module says it waits,
        // one reply at a time.
        if !old && self.held.is_none() && self.asks(Some(&head)) == 1 {
            self.held = Some((head, good));
            return self.turn();
        }
        Turn::Reply(head, good)
    }
}

/// A burst of `batches` batches over `burst`, each of the rows `over` says, counted on
/// from `next`, and each posted `lag` calls of the worker's own behind the reply to the
/// one before, or once the worker is idle. With a person of period `person`, a window,
/// an edit and a get of the edited row are posted behind each batch of that period with
/// it, and midway between two of those during the second call that follows a batch's
/// posting: every tenth batch and every tenth from the fifth at a period of 10.
fn run(
    burst: &mut Burst,
    worker: Worker,
    (rows, next): (u64, &mut u64),
    over: Over,
    (batches, lag): (u64, u64),
    person: u64,
) -> Yielded {
    let mut queue = Queue {
        store: &mut burst.store,
        worker,
        waiting: VecDeque::new(),
        held: None,
        calls: 0,
        counted: Yielded::default(),
    };
    // The batches posted, the last of them and the calls when it was posted, the calls
    // until the next is posted, and whether the person's actions are due in a call.
    let (mut sent, mut last, mut marked, mut posting, mut mid) = (0, (0, 0), 0, Some(0), false);
    let (mut replied, mut turns) = (0, 0u64);
    loop {
        if posting == Some(0) && sent < batches {
            last = (over.from(*next, rows), (sent % 100) as u8 + 1);
            queue.post(Ask::Batch(last.0), last.1, 0);
            (sent, *next, posting, marked) = (sent + 1, *next + 100, None, queue.calls);
            mid = person != 0 && (sent - 1) % person == person / 2;
            if person != 0 && (sent - 1) % person == 0 {
                queue.person(last, 0);
            }
        }
        turns += 1;
        assert!(turns < 1 << 26, "the queue did not empty");
        match queue.turn() {
            Turn::Call => {
                posting = posting.map(|left: u64| left.saturating_sub(1));
                if mid && queue.calls - marked == 2 {
                    queue.person(last, 1);
                    mid = false;
                }
            }
            Turn::Reply(posted, good) => match posted.ask {
                Ask::Batch(_) | Ask::Edit(_) if !good => {
                    queue.counted.refused += 1;
                    assert!(
                        queue.counted.refused < 1 << 12,
                        "a commit is refused for ever"
                    );
                    queue.waiting.push_back(posted);
                }
                Ask::Batch(_) => {
                    queue.counted.gaps.push(queue.calls - replied);
                    (replied, posting) = (queue.calls, Some(lag));
                }
                Ask::Edit(_) => {
                    let waited = (queue.calls - posted.at, posted.under.unwrap());
                    queue.counted.edits.push(waited);
                }
                _ => {
                    queue.counted.reads.push(queue.calls - posted.at);
                    queue.counted.unseen += u64::from(!good);
                }
            },
            Turn::Idle if posting.is_some() && sent < batches => posting = Some(0),
            Turn::Idle => break,
        }
    }
    queue.counted
}

/// The files of a store of `rows` rows of the marks, filled and left at rest, and then
/// `ahead` batches of new rows left in its logs by a worker that closed at once.
fn files(rows: u64, ahead: u64) -> Vec<Vec<u8>> {
    let mut burst = filled(Seed::Sound, rows);
    for from in (rows..rows + 100 * ahead).step_by(100) {
        let batch = batch(Shape::Marks, from, 100);
        assert_eq!(burst.store.commit(&batch, Durability::Strict), Ok(()));
    }
    burst.store.left()
}

/// A new worker over those files with `seed` for its debt: its store at rest, or as it
/// opened where `logs` says an earlier worker left batches in them.
fn opened(seed: Seed, left: &[Vec<u8>], logs: bool) -> Burst {
    let mut store = Session::over_names(seed, Options::default(), left);
    if !logs {
        store.rested();
        assert_eq!(store.maintain(), Ok(false));
        assert!(store.debt.resting());
    }
    Burst {
        store,
        reading: Reading::default(),
        logical: 0,
    }
}

fn most(waits: impl Iterator<Item = u64>) -> u64 {
    waits.max().unwrap_or(0)
}

/// The edits that found the logs under the share, as the calls each waited for.
fn shared(counted: &Yielded) -> Vec<u64> {
    let under = counted.edits.iter().filter(|edit| edit.1);
    under.map(|edit| edit.0).collect()
}

/// (a) to (c): a read waits for one call at most, and so does an edit that finds the
/// logs under the share; every read shows the last commit posted before it; nothing is
/// refused; and at least `floor` edits and twice as many reads were counted. Every
/// failure is stated.
fn judge(counted: &Yielded, floor: usize) -> Result<(), String> {
    let (edits, mut failed) = (shared(counted), Vec::new());
    let (read, edit) = (
        most(counted.reads.iter().copied()),
        most(edits.iter().copied()),
    );
    if counted.reads.len() < 2 * floor || edits.len() < floor {
        failed.push(format!(
            "{} reads and {} edits under the share were counted, where the check needs {} and {floor}",
            counted.reads.len(),
            edits.len(),
            2 * floor
        ));
    }
    if read > 1 {
        failed.push(format!("a read waited for {read} calls"));
    }
    if edit > 1 {
        failed.push(format!("an edit under the share waited for {edit} calls"));
    }
    if counted.unseen != 0 {
        failed.push(format!(
            "{} reads of {} did not show the commit posted before them",
            counted.unseen,
            counted.reads.len()
        ));
    }
    if counted.refused != 0 {
        failed.push(format!("{} commits were refused", counted.refused));
    }
    match failed.is_empty() {
        true => Ok(()),
        false => Err(failed.join("; ")),
    }
}

/// (d) The burst alone: its calls between two replies are those of the worker that
/// made a commit wait at the head, each one reply earlier, and some of them are calls.
fn shifted(counted: &Yielded, before: &Yielded) -> Result<(), String> {
    let (now, was) = (&counted.gaps, &before.gaps);
    let moved = now
        .iter()
        .zip(was.iter().skip(1))
        .position(|(now, was)| now != was);
    match moved {
        _ if now.len() != was.len() || was.iter().skip(1).sum::<u64>() == 0 => Err(format!(
            "{} replies against {}, behind {} calls",
            now.len(),
            was.len(),
            was.iter().sum::<u64>()
        )),
        Some(at) => Err(format!(
            "the calls before reply {at} are {} where the worker that made a commit wait made {} behind that commit",
            now[at],
            was[at + 1]
        )),
        None => Ok(()),
    }
}

fn sorted(mut counts: Vec<u64>) -> Vec<u64> {
    counts.sort_unstable();
    counts
}

fn row(name: &str, counted: &Yielded) -> String {
    let all = sorted(counted.edits.iter().map(|edit| edit.0).collect());
    format!(
        "| {name} | reads {} of {} | edits under the share {} of {}, all edits {} of {} | unseen {} | burst {} | sum {} | refused {} | logs at most {} in 100 |",
        spread(&sorted(counted.reads.clone())),
        counted.reads.len(),
        spread(&sorted(shared(counted))),
        shared(counted).len(),
        spread(&all),
        all.len(),
        counted.unseen,
        spread(&sorted(counted.gaps.clone())),
        counted.gaps.iter().sum::<u64>(),
        counted.refused,
        counted.peak * 100 / Pace::FULL,
    )
}

/// The laws over a store of `rows` rows with `ahead` batches in its logs: `times`
/// bursts of `batches` in turn, each from a rest but the first where `ahead` is not 0,
/// with a person of period `person` and alone, the next batch posted with the reply
/// and behind each of `lags` calls. Each of `seeds` is refused for its own reason by
/// the first burst.
fn law(
    (rows, ahead): (u64, u64),
    over: Over,
    (times, batches): (u64, u64),
    (period, floor): (u64, usize),
    lags: &[u64],
    seeds: &[Worker],
) {
    let left = files(rows, ahead);
    let bursts = |worker: Worker, lag: u64, person: bool| {
        let mut burst = opened(Seed::Sound, &left, ahead != 0);
        let (person, mut next) = (period * u64::from(person), rows + 100 * ahead);
        let counted: Vec<_> = (0..times)
            .map(|_| {
                let plan = ((rows, &mut next), over, (batches, lag));
                let counted = run(&mut burst, worker, plan.0, plan.1, plan.2, person);
                // The rest between two bursts, where the store is also read whole.
                if times > 1 || (worker == Worker::Sound && person != 0) {
                    burst.rest([rows, next][usize::from(over == Over::New)]);
                }
                counted
            })
            .collect();
        for (turn, counted) in counted.iter().enumerate() {
            let who = ["alone", "with a person"][usize::from(person != 0)];
            let name = format!("{rows} rows, {worker:?}, {who}, lag {lag}, burst {turn}");
            println!("{}", row(&name, counted));
        }
        counted
    };
    for &lag in lags {
        let sound = bursts(Worker::Sound, lag, true);
        let before = bursts(Worker::HeadWaits, lag, true);
        for (sound, before) in sound.iter().zip(&before) {
            judge(sound, floor).unwrap();
            let refused = judge(before, floor).unwrap_err();
            println!("HeadWaits: {refused}");
            let both = refused.contains("a read waited") && refused.contains("an edit");
            assert!(both && !refused.contains("did not show"), "{refused}");
        }
    }
    let before = bursts(Worker::HeadWaits, 0, false);
    for (sound, before) in bursts(Worker::Sound, 0, false).iter().zip(&before) {
        shifted(sound, before).unwrap();
    }
    for &worker in seeds {
        let (reason, sound) = match worker {
            Worker::ReadsAhead => ("did not show", "a read waited"),
            Worker::ServesNothing => ("a read waited", "did not show"),
            Worker::NoneLight => ("an edit under the share waited", "did not show"),
            _ => ("the calls before reply", "did not show"),
        };
        let counted = &bursts(worker, 0, worker != Worker::HoldsFlight)[0];
        let refused = match worker {
            Worker::HoldsFlight => shifted(counted, &before[0]).unwrap_err(),
            _ => judge(counted, floor).unwrap_err(),
        };
        println!("{worker:?}: {refused}");
        assert!(
            refused.contains(reason) && !refused.contains(sound),
            "{refused}"
        );
    }
}

const SEEDS: [Worker; 4] = [
    Worker::ReadsAhead,
    Worker::NoneLight,
    Worker::ServesNothing,
    Worker::HoldsFlight,
];

#[test]
fn seeded_workers_are_refused_and_a_read_and_an_edit_beside_a_burst_wait_for_one_call() {
    law((1_000, 20), Over::New, (1, 22), (2, 10), &[0], &SEEDS[..2]);
}

#[test]
#[ignore = "hourly"]
fn hourly_a_read_and_an_edit_beside_a_burst_wait_for_one_call_at_64_000_rows() {
    law(
        (64_000, 0),
        Over::InOrder,
        (3, 300),
        (10, 30),
        &[0, 1],
        &SEEDS,
    );
}

#[test]
#[ignore = "hourly"]
fn hourly_a_read_and_an_edit_beside_a_burst_wait_for_one_call_at_512_000_rows() {
    law(
        (512_000, 0),
        Over::InOrder,
        // The fifth burst runs across the rewrite of the oldest run.
        (5, 300),
        (10, 30),
        &[0, 1],
        &SEEDS,
    );
}

/// What a loop of light commits counted: the commits answered busy and the first of
/// them, the most calls one reply was held behind and their sum, the replies held, the
/// calls made between a reply and the next commit, and the most the logs held.
#[derive(Debug, Default)]
struct Looped {
    refused: u64,
    first: Option<u64>,
    most: u64,
    sum: u64,
    held: u64,
    between: u64,
    peak: u64,
}

/// (e) `rows` strict one-row commits of the marks into an empty store, each posted
/// with the reply to the one before, behind `lag` calls of the worker's own where the
/// module says work is in flight. A reply, an acceptance or a refusal, is held while
/// the module says its commit waits, and a commit answered busy is sent again: the
/// sound debt accepts it within 64 sendings, and a seed is left as many as a flush has calls.
fn looped(seed: Seed, rows: u64, lag: u64) -> Looped {
    let (mut store, mut counted) = (Session::open(seed, Options::default()), Looped::default());
    let sendings = if matches!(seed, Seed::Sound) {
        64
    } else {
        1 << 16
    };
    for row in 0..rows {
        let batch = batch(Shape::Marks, row, 1);
        let (bytes, mut calls) = (request(&batch), 0);
        for sent in 0.. {
            assert!(
                sent < sendings,
                "the commit of row {row} was sent {sent} times and not accepted"
            );
            let result = store.commit(&batch, Durability::Strict);
            counted.peak = counted.peak.max(store.store.written().held);
            while store.debt.state(bytes) == 1 {
                let _ = store.maintain();
                calls += 1;
            }
            match result {
                Ok(()) => break,
                Err(Refusal::Busy) => counted.first.get_or_insert(row),
                Err(refusal) => panic!("a commit was refused: {refusal}"),
            };
            counted.refused += 1;
            // A refusal that was not held travels while the worker makes a call.
            if calls == 0 {
                let _ = store.maintain();
                counted.between += 1;
            }
        }
        for _ in 0..lag * u64::from(store.debt.state(bytes) != 0) {
            let _ = store.maintain();
            counted.between += 1;
        }
        (counted.most, counted.sum) = (counted.most.max(calls), counted.sum + calls);
        counted.held += u64::from(calls != 0);
    }
    store.rested();
    let mut entries = 0;
    let ranged = store
        .store
        .range(super::ALL, &mut |_, _| (entries += 1, true).1);
    assert_eq!(
        (ranged, entries),
        (Ok(()), 5 * rows),
        "the entries the store holds"
    );
    counted
}

/// The law of a loop of light commits (W10). Workload: N strict one-row commits with
/// no gap into an empty store. Counted: the commits answered busy, and the calls a
/// reply is held behind. Bound: none is answered busy at any N, with no call between a
/// reply and the next commit and with one; the logs pass the share by one commit at
/// most; and a commit past the share is paced, so some replies are held. A debt with
/// no share is answered busy.
fn paced(rows: u64, lags: &[u64], seeded: bool) {
    for &lag in lags {
        let counted = looped(Seed::Sound, rows, lag);
        println!("{rows} one-row commits, lag {lag}: {counted:?}");
        let over = counted.peak * SHARE.1 > Pace::FULL * (SHARE.0 + 1);
        assert!(counted.refused == 0 && !over, "{counted:?}");
        assert!(lag != 0 || counted.held != 0, "{counted:?}");
    }
    if seeded {
        let counted = looped(Seed::Unshared, rows, 0);
        println!("{rows} one-row commits, no share: {counted:?}");
        assert!(
            counted.refused != 0,
            "a debt with no share was not refused: {counted:?}"
        );
    }
}

#[test]
fn seeded_debt_with_no_share_is_refused_and_a_loop_of_one_row_commits_is_paced() {
    paced(2_100, &[0], true);
}

#[test]
#[ignore = "hourly"]
fn hourly_a_loop_of_one_row_commits_is_paced_and_not_refused_through_64_000_rows() {
    paced(64_000, &[0, 1], true);
}

#[test]
#[ignore = "hourly"]
fn hourly_a_loop_of_one_row_commits_is_paced_and_not_refused_through_1_000_000_rows() {
    paced(1_000_000, &[0, 1], false);
}
