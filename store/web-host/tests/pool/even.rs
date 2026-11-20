//! Work done when no request waits (LLP 1172.026.004 §5, W10). The worker's calls
//! between two replies are counted as a distribution, over the real store, with the
//! worker's loop modelled as in `pace.rs`: after a reply, calls while the debt says a
//! commit waits for one, then one call at a time while it says work is in flight and
//! no commit is due, then the next commit.
use super::pace::{batch, Session, Shape};
use crate::debt::Seed;
use exact_store_api::{Durability, Refusal, Store};
use exact_store_web::{Options, Pace};

/// What one burst counted, through a mark.
#[derive(Clone, Debug, Default)]
pub(super) struct Reading {
    rows: u64,
    commits: u64,
    /// Commits answered busy, each sent again behind the worker's calls.
    refused: u64,
    /// The worker's calls between one reply and the next, in rising order.
    waits: Vec<u64>,
    /// Under arrivals on a schedule: the calls that ended after a commit was due and
    /// before its reply, in rising order, and the model's time from due to reply in µs.
    behind: Vec<u64>,
    late: Vec<u64>,
    sum: u64,
    /// Log and maintenance bytes written for a logical byte, in hundredths.
    written: u64,
    /// The most the logs held of the bound nearest, in parts of `Pace::FULL`.
    peak: u64,
    /// The calls of the store left alone after the last reply, until one owes nothing.
    settle: u64,
    /// The flushes published, one for each freeze: before the store was left alone, and
    /// with those of its rest.
    flushes: (u64, u64),
    /// Under arrivals: the model's time the worker spent in commits and calls, in µs.
    busy: u64,
    /// Under arrivals: the replies behind which the next commit waits for more than one
    /// call, since the debt says so.
    lumps: u64,
}

fn at(sorted: &[u64], part: usize) -> u64 {
    match sorted.len() {
        0 => 0,
        len => sorted[(len * part).div_ceil(100) - 1],
    }
}

impl Reading {
    /// The mean of the calls between two replies, in hundredths.
    fn mean(&self) -> u64 {
        self.sum * 100 / self.commits.max(1)
    }

    fn row(&self, name: &str) -> String {
        let spread = |sorted: &[u64]| {
            format!(
                "{} / {} / {} / {}",
                at(sorted, 50),
                at(sorted, 95),
                at(sorted, 99),
                at(sorted, 100)
            )
        };
        let mut row = format!(
            "| {name} | {} | {} | {} | {}.{:02} | {} | {}.{:02} | {} | {} in 100 | {} |",
            self.rows,
            self.commits,
            spread(&self.waits),
            self.mean() / 100,
            self.mean() % 100,
            self.sum,
            self.written / 100,
            self.written % 100,
            self.refused,
            self.peak * 100 / Pace::FULL,
            self.settle,
        );
        if !self.behind.is_empty() {
            let ms = |us: u64| format!("{}.{}", us / 1000, us % 1000 / 100);
            row += &format!(
                " {} calls ahead of a due commit, due to reply {} / {} / {} / {} ms, {} flushes and {} with the rest, busy {} ms |",
                spread(&self.behind),
                ms(at(&self.late, 50)),
                ms(at(&self.late, 95)),
                ms(at(&self.late, 99)),
                ms(at(&self.late, 100)),
                self.flushes.0,
                self.flushes.1,
                self.busy / 1000,
            );
        }
        row
    }
}

const HEAD: &str = "| debt | rows | commits | calls between two replies, median / 95th / 99th / most | mean | sum | written for a byte | refused | logs at most | calls at the rest |";

/// The row of the store's marks: a 40-byte key and a 300-byte value.
const LOGICAL: u64 = 340;

struct Burst {
    store: Session,
    reading: Reading,
    logical: u64,
}

impl Burst {
    fn new(seed: Seed) -> Self {
        Self {
            store: Session::open(seed, Options::default()),
            reading: Reading::default(),
            logical: 0,
        }
    }

    /// One commit and the worker's calls behind its reply. A commit answered busy is
    /// counted and sent again behind those calls, as its caller sends it.
    fn commit(&mut self, shape: Shape, from: u64, rows: u64, durability: Durability) -> u64 {
        let batch = batch(shape, from, rows);
        let mut calls = 0;
        for _ in 0..64 {
            let result = self.store.commit(&batch, durability);
            self.reading.peak = self.reading.peak.max(self.store.store.written().held);
            calls += self.store.own();
            match result {
                Ok(()) => {
                    self.logical += rows * LOGICAL;
                    self.reading.commits += 1;
                    self.reading.sum += calls;
                    self.reading.waits.push(calls);
                    return calls;
                }
                Err(Refusal::Busy) => self.reading.refused += 1,
                Err(refusal) => panic!("a commit was refused: {refusal}"),
            }
        }
        panic!("a commit at {from} rows was sent 64 times and not accepted");
    }

    fn mark(&self, rows: u64) -> Reading {
        let pace = self.store.store.written();
        let mut reading = self.reading.clone();
        reading.rows = rows;
        reading.written = (pace.added + pace.maintained) * 100 / self.logical.max(1);
        for list in [&mut reading.waits, &mut reading.behind, &mut reading.late] {
            list.sort_unstable();
        }
        reading
    }

    /// The store left alone after the last reply: the worker's calls until one owes
    /// nothing more, after which a caller's maintenance request finds nothing owed.
    fn rest(&mut self, rows: u64) -> Reading {
        let flushes = self.store.flushes;
        let settle = self.store.left_alone(false);
        assert_eq!(
            self.store.maintain(),
            Ok(false),
            "{settle} calls at the rest left work owed"
        );
        let mut count = 0;
        let counted = self.store.store.range(super::ALL, &mut |_, _| {
            count += 1;
            true
        });
        assert_eq!((counted, count), (Ok(()), rows), "the rows the store holds");
        Reading {
            settle,
            flushes: (flushes, self.store.flushes),
            ..self.mark(rows)
        }
    }
}

/// Strict 100-row batches sent back to back into an empty store, counted through each
/// mark; the store is left alone after the last.
fn burst(seed: Seed, marks: &[u64]) -> Vec<Reading> {
    let mut burst = Burst::new(seed);
    let (rows, mut readings) = (*marks.last().unwrap(), Vec::new());
    for from in (0..rows).step_by(100) {
        burst.commit(Shape::Batches, from, 100, Durability::Strict);
        if marks[..marks.len() - 1].contains(&(from + 100)) {
            readings.push(burst.mark(from + 100));
        }
    }
    readings.push(burst.rest(rows));
    readings
}

/// The model's clock for arrivals on a schedule, in µs: one call of the worker's own,
/// a strict 100-row batch and a one-row commit. The first is the order of the slower
/// of the supported Android phones; the counts are the law and do not move with it,
/// except the calls a commit finds still to be made when it is due.
#[derive(Clone, Copy, Debug)]
struct Clock {
    call: u64,
    batch: u64,
    row: u64,
}

const CLOCK: Clock = Clock {
    call: 2_150,
    batch: 14_000,
    row: 1_000,
};

/// A clock twice as slow, so that the law is not one clock's accident: a commit's
/// charge no longer fits in the gap behind it.
const SLOW: Clock = Clock {
    call: 4_300,
    batch: 28_000,
    row: 2_000,
};

/// What arrives each second, evenly spaced.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mix {
    /// The sustained arrival of the marks: 20 relaxed one-row commits and 2 strict
    /// batches of 100 rows.
    Marks,
    /// 22 strict one-row commits, each a unit of extent.
    Rows,
    /// 22 strict batches of 100 rows.
    Batches,
}

/// When the worker makes a call with no request waiting.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Worker {
    /// One call at a time while the module says work is in flight.
    Sound,
    /// Never before its rest, which no gap of the arrival reaches: the worker before
    /// this law.
    WaitsForRest,
    /// In every pause, while a call says more is owed: it settles a store under two
    /// thirds of a bound, where the store's own freeze is owed at a third.
    Settles,
}

/// Sustained arrival over a store of `rows` rows left at rest: each second 20 relaxed
/// one-row commits and 2 strict 100-row batches, evenly spaced, each rewriting rows the
/// store holds. Behind each reply the worker makes the calls a commit waits for, and a
/// commit that falls due meanwhile waits for them. Then, until the next commit is due,
/// it makes one call at a time as `worker` says: a commit that falls due inside one
/// waits for that one.
fn arrivals(
    seed: Seed,
    worker: Worker,
    rows: u64,
    seconds: u64,
    clock: Clock,
    mix: Mix,
) -> Reading {
    let (call, strict, single) = (clock.call, clock.batch, clock.row);
    let mut burst = Burst::new(seed);
    for from in (0..rows).step_by(100) {
        burst.commit(Shape::Batches, from, 100, Durability::Strict);
    }
    burst.rest(rows);
    let pace = burst.store.store.written();
    let (before, flushed) = (pace.added + pace.maintained, burst.store.flushes);
    (burst.reading, burst.logical) = (Reading::default(), 0);
    // When the worker is next free: its last reply and the calls behind it.
    let (mut free, mut from, mut probe) = (0u64, 0u64, false);
    for arrival in 0..seconds * 22 {
        let due = arrival * 1_000_000 / 22;
        let (size, durability, cost) = match (mix, arrival % 11) {
            (Mix::Marks, 10) | (Mix::Batches, _) => (100, Durability::Strict, strict),
            (Mix::Marks, _) => (1, Durability::Relaxed, single),
            (Mix::Rows, _) => (1, Durability::Strict, single),
        };
        while free < due {
            let owed = match worker {
                Worker::Sound => burst.store.debt.state() == 2,
                Worker::WaitsForRest => false,
                Worker::Settles => probe,
            };
            if !owed {
                break;
            }
            probe = burst.store.maintain() == Ok(true);
            *burst.reading.waits.last_mut().unwrap() += 1;
            burst.reading.sum += 1;
            burst.reading.busy += call;
            free += call;
        }
        // The calls that end after this commit is due.
        let behind = free.saturating_sub(due).div_ceil(call);
        let reply = free.max(due) + cost;
        let calls = burst.commit(Shape::Batches, from % (rows - 100), size, durability);
        burst.reading.behind.push(behind);
        burst.reading.late.push(reply - due);
        burst.reading.busy += cost + calls * call;
        burst.reading.lumps += u64::from(calls > 1);
        (free, from, probe) = (reply + calls * call, from + size, true);
    }
    let pace = burst.store.store.written();
    let mut reading = burst.rest(rows);
    reading.written = (pace.added + pace.maintained - before) * 100 / burst.logical;
    reading.flushes = (reading.flushes.0 - flushed, reading.flushes.1 - flushed);
    reading
}

/// The law of work done when no request waits (W10), at one size and on one clock.
/// Workload: a store of `rows` rows at rest, then 90 s of the sustained arrival of the
/// marks, 1,980 commits. Counted: the replies behind which the next commit waits for
/// more than one call. Bound: one for each freeze, where the arrival leaves at least
/// twice the time its commits and calls take: the commit that leaves a store at rest
/// past two thirds of a bound is charged with nothing written ahead, and every other
/// charge is met from what the calls in the gaps wrote. Beside it, on the clock: 99 in
/// 100 commits fall due with one call ahead of them at most. The work is the same work:
/// the calls and the bytes written for a logical byte are within a fiftieth of those of
/// a worker that waits for its rest, `waits`, and no freeze is added to that worker's,
/// through the rest that ends each. Nothing is refused.
fn steady(
    waits: &Reading,
    seed: Seed,
    worker: Worker,
    clock: Clock,
    mix: Mix,
) -> Result<(), String> {
    let rows = waits.rows;
    let reading = arrivals(seed, worker, rows, 90, clock, mix);
    println!("{}", reading.row(&format!("{seed:?}, {worker:?}")));
    if reading.busy * 2 > 90_000_000 {
        return Err(format!(
            "the arrival leaves no room: {} ms of 90,000 are commits and calls",
            reading.busy / 1000
        ));
    }
    if reading.flushes.1 > waits.flushes.1 || reading.flushes.0 > waits.flushes.0 {
        return Err(format!(
            "{rows} rows: {:?} freezes where a worker that waits for its rest makes {:?}",
            reading.flushes, waits.flushes
        ));
    }
    if reading.lumps > reading.flushes.1 || at(&reading.behind, 99) > 1 {
        return Err(format!(
            "{rows} rows: a commit waits for more than one call behind {} replies, and 99 in 100 fall due with {} ahead, where the law allows {} replies, one for each freeze, and 1 call, and a worker that waits for its rest has {} and {}",
            reading.lumps,
            at(&reading.behind, 99),
            reading.flushes.1,
            waits.lumps,
            at(&waits.behind, 99),
        ));
    }
    if reading.refused != 0 {
        return Err(format!(
            "{rows} rows: {} commits were refused",
            reading.refused
        ));
    }
    if reading.sum * 50 > waits.sum * 51 || reading.written * 50 > waits.written * 51 {
        return Err(format!(
            "{rows} rows: {} calls and {} hundredths of a byte written for a byte, against {} and {}",
            reading.sum, reading.written, waits.sum, waits.written
        ));
    }
    Ok(())
}

/// The worker that waits for its rest, counted first: the worker and the debt before
/// this law.
fn waits(rows: u64, clock: Clock, mix: Mix) -> Reading {
    let waits = arrivals(
        Seed::AheadUnpaid,
        Worker::WaitsForRest,
        rows,
        90,
        clock,
        mix,
    );
    println!("{rows} rows, {mix:?}, {} µs a call", clock.call);
    println!("{HEAD}");
    println!("{}", waits.row("waits for its rest"));
    waits
}

/// The law at one size on both clocks, and each seed refused for its own reason on
/// `seeds`, a clock that shows it at that size.
fn law(rows: u64, seeds: Option<Clock>) {
    for clock in [CLOCK, SLOW] {
        let waits = waits(rows, clock, Mix::Marks);
        steady(&waits, Seed::Sound, Worker::Sound, clock, Mix::Marks).unwrap();
    }
    let Some(clock) = seeds else { return };
    let waits = waits(rows, clock, Mix::Marks);
    for (seed, worker, reason) in [
        (Seed::Sound, Worker::WaitsForRest, "behind"),
        (Seed::Sound, Worker::Settles, "freezes where"),
        (Seed::FliesAtRest, Worker::Sound, "freezes where"),
        (Seed::AheadUnpaid, Worker::Sound, "behind"),
    ] {
        let refused = steady(&waits, seed, worker, clock, Mix::Marks).unwrap_err();
        println!("{seed:?}, {worker:?}: {refused}");
        assert!(refused.contains(reason), "{refused}");
    }
}

#[test]
fn seeded_workers_and_debts_are_refused_and_a_commit_under_a_steady_arrival_waits_for_one_call() {
    law(8_000, Some(SLOW));
}

#[test]
#[ignore = "hourly"]
fn hourly_seeded_workers_and_debts_are_refused_and_a_commit_under_a_steady_arrival_waits_for_one_call(
) {
    law(64_000, Some(CLOCK));
    law(512_000, None);
}

/// The law on other arrivals: strict one-row commits alone, on both clocks; and strict
/// batches alone, which leave the worker less than half its time and are outside it.
#[test]
#[ignore = "hourly"]
fn hourly_the_law_holds_for_one_row_commits_and_stops_where_an_arrival_leaves_no_room() {
    for clock in [CLOCK, SLOW] {
        let waits = waits(64_000, clock, Mix::Rows);
        steady(&waits, Seed::Sound, Worker::Sound, clock, Mix::Rows).unwrap();
    }
    let waits = waits(64_000, CLOCK, Mix::Batches);
    let outside = steady(&waits, Seed::Sound, Worker::Sound, CLOCK, Mix::Batches).unwrap_err();
    println!("22 strict batches a second: {outside}");
    assert!(outside.contains("leaves no room"), "{outside}");
}

/// A burst has no gap, so it counts as it did, call for call: the debt that counts no
/// work ahead is the debt before this law.
fn same_burst(marks: &[u64]) {
    println!("{HEAD}");
    let (sound, before) = (burst(Seed::Sound, marks), burst(Seed::AheadUnpaid, marks));
    for (sound, before) in sound.iter().zip(&before) {
        println!("{}", sound.row("sound"));
        assert_eq!(
            (&sound.waits, sound.written, sound.refused, sound.settle),
            (&before.waits, before.written, before.refused, before.settle),
            "{} rows",
            sound.rows
        );
    }
}

#[test]
fn a_burst_counts_as_it_did_call_for_call() {
    same_burst(&[8_000]);
}

#[test]
#[ignore = "hourly"]
fn hourly_a_burst_counts_as_it_did_call_for_call() {
    same_burst(&[64_000, 512_000, 1_000_000]);
}

/// Where a fill of 4,000 values of 64 KiB, `size` to a commit, is first refused, with
/// `pause` calls at most in the pause behind each reply, made while the module says
/// work is in flight: none is a burst sent back to back.
fn first_refusal(seed: Seed, size: u64, pause: u64) -> Option<u64> {
    let mut burst = Burst::new(seed);
    for from in (0..4_000).step_by(size as usize) {
        burst.commit(Shape::Large, from, size, Durability::Relaxed);
        if burst.reading.refused != 0 {
            return Some(from);
        }
        for _ in 0..pause {
            if burst.store.debt.state() != 2 {
                break;
            }
            let _ = burst.store.maintain();
        }
    }
    None
}

/// Values of 64 KiB are refused no earlier. Sent back to back, the fill's first refusal
/// is at the same value under the debt before this law; with one call or five in each
/// pause it is no earlier than that. A seeded debt that counts the whole of what a call
/// wrote ahead is refused sooner, at one value to a commit and five calls in a pause.
#[test]
#[ignore = "hourly"]
fn hourly_large_values_are_refused_no_earlier_and_a_seeded_debt_that_counts_all_work_ahead_is() {
    let later = |first: Option<u64>| first.unwrap_or(u64::MAX);
    for size in [4, 1] {
        let before = first_refusal(Seed::AheadUnpaid, size, 0);
        assert_eq!(first_refusal(Seed::Sound, size, 0), before);
        for pause in [1, 5] {
            let paused = first_refusal(Seed::Sound, size, pause);
            println!("values of 64 KiB, {size} to a commit: first refused at {before:?} sent back to back and at {paused:?} with {pause} calls in a pause");
            assert!(later(paused) >= later(before));
        }
        if size == 1 {
            let whole = first_refusal(Seed::AheadWhole, size, 5);
            println!("the whole of the work ahead counted: first refused at {whole:?}");
            assert!(later(whole) < later(before));
        }
    }
}
