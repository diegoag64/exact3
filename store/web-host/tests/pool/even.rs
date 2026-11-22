//! Work done when no request waits (LLP 1172.026.004 §5, W10). The worker's calls
//! between two replies are counted as a distribution, over the real store, with the
//! worker's loop modelled as in `pace.rs`: after a reply, calls while the debt says a
//! commit waits for one, then one call at a time while it says work is in flight and
//! no commit is due, then the next commit.
use super::pace::{batch, Call, Session, Shape, ROW};
use crate::debt::Seed;
use exact_store_api::{Durability, Refusal, Store};
use exact_store_web::{Options, Pace};

/// What one burst counted, through a mark.
#[derive(Clone, Debug, Default)]
pub(super) struct Reading {
    pub(super) rows: u64,
    pub(super) commits: u64,
    /// Commits answered busy, each sent again behind the worker's calls.
    pub(super) refused: u64,
    /// The worker's calls between one reply and the next, in rising order.
    pub(super) waits: Vec<u64>,
    /// Under arrivals on a schedule: the calls that ended after a commit was due and
    /// before its reply, in rising order, and the model's time from due to reply in µs.
    pub(super) behind: Vec<u64>,
    pub(super) late: Vec<u64>,
    pub(super) sum: u64,
    /// Log and maintenance bytes written for a logical byte, in hundredths.
    pub(super) written: u64,
    /// The most the logs held of the bound nearest, in parts of `Pace::FULL`.
    pub(super) peak: u64,
    /// The calls of the store left alone after the last reply, until one owes nothing.
    pub(super) settle: u64,
    /// The flushes published, one for each freeze: before the store was left alone, and
    /// with those of its rest.
    pub(super) flushes: (u64, u64),
    /// Under arrivals: the model's time the worker spent in commits and calls, in µs.
    pub(super) busy: u64,
    /// Under arrivals: the replies behind which the next commit waits for more than one
    /// call, since the debt says so.
    pub(super) lumps: u64,
    /// The second each of those commits was due in, and the calls behind its reply.
    pub(super) lumped: Vec<(u64, u64)>,
    /// The calls between one reply and the next, in the order of the commits.
    pub(super) order: Vec<u64>,
    /// Where a trace is kept: each call of the worker's own, the count of them before
    /// each commit and before the rest, and the file flushes inside each commit, its
    /// log's and its pool step's.
    pub(super) trace: Vec<Call>,
    pub(super) cuts: Vec<usize>,
    pub(super) inside: Vec<u64>,
}

pub(super) fn at(sorted: &[u64], part: usize) -> u64 {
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

pub(super) struct Burst {
    pub(super) store: Session,
    pub(super) reading: Reading,
    pub(super) logical: u64,
}

impl Burst {
    pub(super) fn new(seed: Seed) -> Self {
        Self {
            store: Session::open(seed, Options::default()),
            reading: Reading::default(),
            logical: 0,
        }
    }

    /// One commit and the worker's calls behind its reply. A commit answered busy is
    /// counted and sent again behind those calls, as its caller sends it.
    pub(super) fn commit(
        &mut self,
        shape: Shape,
        from: u64,
        rows: u64,
        durability: Durability,
    ) -> u64 {
        let batch = batch(shape, from, rows);
        let mut calls = 0;
        if let Some(trace) = &self.store.trace {
            self.reading.cuts.push(trace.len());
        }
        for _ in 0..64 {
            let flushed = self.store.flushed();
            let result = self.store.commit(&batch, durability);
            let inside = self.store.flushed();
            let inside = inside[0] + inside[1] - flushed[0] - flushed[1];
            self.reading.peak = self.reading.peak.max(self.store.store.written().held);
            calls += self.store.own();
            match result {
                Ok(()) => {
                    self.logical += rows * ROW;
                    self.reading.commits += 1;
                    self.reading.sum += calls;
                    self.reading.waits.push(calls);
                    self.reading.inside.push(inside);
                    return calls;
                }
                Err(Refusal::Busy) => self.reading.refused += 1,
                Err(refusal) => panic!("a commit was refused: {refusal}"),
            }
        }
        panic!("a commit at {from} rows was sent 64 times and not accepted");
    }

    pub(super) fn mark(&self, rows: u64) -> Reading {
        let pace = self.store.store.written();
        let mut reading = self.reading.clone();
        reading.rows = rows;
        reading.order = reading.waits.clone();
        reading.trace = self.store.trace.clone().unwrap_or_default();
        reading.written = (pace.added + pace.maintained) * 100 / self.logical.max(1);
        for list in [&mut reading.waits, &mut reading.behind, &mut reading.late] {
            list.sort_unstable();
        }
        reading
    }

    /// The store left alone after the last reply: the worker's calls until one owes
    /// nothing more, after which a caller's maintenance request finds nothing owed.
    pub(super) fn rest(&mut self, rows: u64) -> Reading {
        let flushes = self.store.flushes;
        if let Some(trace) = &self.store.trace {
            self.reading.cuts.push(trace.len());
        }
        let settle = self.store.rested();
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
        let entries = 5 * rows;
        assert_eq!(
            (counted, count),
            (Ok(()), entries),
            "the entries the store holds"
        );
        Reading {
            settle,
            flushes: (flushes, self.store.flushes),
            ..self.mark(rows)
        }
    }
}

/// Strict batches of 100 rows of the marks sent back to back into an empty store,
/// counted through each mark; the store is left alone after the last.
fn burst(seed: Seed, marks: &[u64]) -> Vec<Reading> {
    let mut burst = Burst::new(seed);
    let (rows, mut readings) = (*marks.last().unwrap(), Vec::new());
    for from in (0..rows).step_by(100) {
        burst.commit(Shape::Marks, from, 100, Durability::Strict);
        if marks[..marks.len() - 1].contains(&(from + 100)) {
            readings.push(burst.mark(from + 100));
        }
    }
    readings.push(burst.rest(rows));
    readings
}

/// A store of `rows` rows of the marks, filled by strict batches of 100 under the sound
/// debt and left at rest, with `seed` for what follows.
pub(super) fn filled(seed: Seed, rows: u64) -> Burst {
    let mut burst = Burst::new(Seed::Sound);
    for from in (0..rows).step_by(100) {
        burst.commit(Shape::Marks, from, 100, Durability::Strict);
    }
    burst.rest(rows);
    burst.store.debt.seed = seed;
    burst.store.trace = Some(Vec::new());
    (burst.reading, burst.logical) = (Reading::default(), 0);
    burst
}

/// What a phone reads as a burst: over a store of `rows` rows at rest, `batches` strict
/// batches of 100 sent back to back, each rewriting rows the store holds, and the store
/// left alone; `times` over.
fn after(seed: Seed, rows: u64, batches: u64, times: u64) -> Vec<Reading> {
    let mut burst = filled(seed, rows);
    let mut from = 0;
    (0..times)
        .map(|_| {
            let pace = burst.store.store.written();
            let before = pace.added + pace.maintained;
            (burst.reading, burst.logical) = (Reading::default(), 0);
            for _ in 0..batches {
                burst.commit(Shape::Marks, from % (rows - 200), 100, Durability::Strict);
                from += 100;
            }
            let pace = burst.store.store.written();
            let written = (pace.added + pace.maintained - before) * 100 / burst.logical;
            Reading {
                written,
                ..burst.rest(rows)
            }
        })
        .collect()
}

/// The model's clock for arrivals on a schedule, in µs: one call of the worker's own,
/// a strict 100-row batch and a one-row commit. The first is the order of the slower
/// of the supported Android phones; the counts are the law and do not move with it,
/// except the calls a commit finds still to be made when it is due.
#[derive(Clone, Copy, Debug)]
pub(super) struct Clock {
    pub(super) call: u64,
    pub(super) batch: u64,
    pub(super) row: u64,
}

pub(super) const CLOCK: Clock = Clock {
    call: 2_150,
    batch: 14_000,
    row: 1_000,
};

/// A clock twice as slow, so that the law is not one clock's accident: a commit's
/// charge no longer fits in the gap behind it.
pub(super) const SLOW: Clock = Clock {
    call: 4_300,
    batch: 28_000,
    row: 2_000,
};

/// What arrives each second, evenly spaced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mix {
    /// The sustained arrival of the marks: 20 relaxed one-row commits and 2 strict
    /// batches of 100 rows.
    Marks,
    /// 22 strict one-row commits, each a unit of extent.
    Rows,
    /// 22 strict batches of 100 rows.
    Batches,
    /// The marks with batches of 120 rows, 600 entries, each more of the bounds than
    /// may float.
    Wide,
}

/// When the worker makes a call with no request waiting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Worker {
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
pub(super) fn arrivals(
    seed: Seed,
    worker: Worker,
    rows: u64,
    seconds: u64,
    clock: Clock,
    mix: Mix,
) -> Reading {
    let (call, strict, single) = (clock.call, clock.batch, clock.row);
    // Every debt is counted over the store the sound one filled and left at rest, so
    // that each begins from one list of runs.
    let mut burst = filled(seed, rows);
    let pace = burst.store.store.written();
    let (before, flushed) = (pace.added + pace.maintained, burst.store.flushes);
    // When the worker is next free: its last reply and the calls behind it.
    let (mut free, mut from, mut probe) = (0u64, 0u64, false);
    for arrival in 0..seconds * 22 {
        let due = arrival * 1_000_000 / 22;
        let (size, durability, cost) = match (mix, arrival % 11) {
            (Mix::Marks, 10) | (Mix::Batches, _) => (100, Durability::Strict, strict),
            (Mix::Wide, 10) => (120, Durability::Strict, 2 * strict),
            (Mix::Marks | Mix::Wide, _) => (1, Durability::Relaxed, single),
            (Mix::Rows, _) => (1, Durability::Strict, single),
        };
        while free < due {
            let owed = match worker {
                Worker::Sound => burst.store.debt.state(usize::MAX) == 2,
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
        let calls = burst.commit(Shape::Marks, from % (rows - 200), size, durability);
        burst.reading.behind.push(behind);
        burst.reading.late.push(reply - due);
        burst.reading.busy += cost + calls * call;
        burst.reading.lumps += u64::from(calls > 1);
        if calls > 1 {
            burst.reading.lumped.push((due / 1_000_000, calls));
        }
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
/// more than one call. Bound: `lumps`, where the arrival leaves at least twice the time
/// its commits and calls take. It is none where the arrival's commits float: the charge
/// of the commit that leaves a store at rest past two thirds of a bound is paid in the
/// gaps behind it, as every later one is or is met from what the calls in the gaps
/// wrote. It is one for each freeze where a batch takes more of the bounds than may
/// float. Beside it, on the clock: 99 in 100 commits fall due with one call ahead of
/// them at most. The work is the same work: the calls and the bytes written for a
/// logical byte are within a fiftieth of those of the debt with no float, `bare`, and no
/// freeze is added to its freezes, through the rest that ends each. Nothing is refused.
fn judge(bare: &Reading, reading: &Reading, lumps: u64) -> Result<(), String> {
    let rows = bare.rows;
    if reading.busy * 2 > 90_000_000 {
        return Err(format!(
            "the arrival leaves no room: {} ms of 90,000 are commits and calls",
            reading.busy / 1000
        ));
    }
    if reading.lumps > lumps || at(&reading.behind, 99) > 1 {
        return Err(format!(
            "{rows} rows: a commit waits for more than one call behind {} replies, and 99 in 100 fall due with {} ahead, where the law allows {lumps} replies and 1 call, and the debt with no float has {} and {}",
            reading.lumps,
            at(&reading.behind, 99),
            bare.lumps,
            at(&bare.behind, 99),
        ));
    }
    if reading.flushes.1 > bare.flushes.1 || reading.flushes.0 > bare.flushes.0 {
        return Err(format!(
            "{rows} rows: {:?} freezes where the debt with no float makes {:?}",
            reading.flushes, bare.flushes
        ));
    }
    if reading.refused != 0 {
        return Err(format!(
            "{rows} rows: {} commits were refused",
            reading.refused
        ));
    }
    if reading.sum * 50 > bare.sum * 51 || reading.written * 50 > bare.written * 51 {
        return Err(format!(
            "{rows} rows: {} calls and {} hundredths of a byte written for a byte, against {} and {}",
            reading.sum, reading.written, bare.sum, bare.written
        ));
    }
    Ok(())
}

fn steady(
    bare: &Reading,
    seed: Seed,
    worker: Worker,
    clock: Clock,
    mix: Mix,
    lumps: u64,
) -> Result<Reading, String> {
    let reading = arrivals(seed, worker, bare.rows, 90, clock, mix);
    println!("{}", reading.row(&format!("{seed:?}, {worker:?}")));
    judge(bare, &reading, lumps).map(|()| reading)
}

/// The debt with no float, counted first: the debt before this law, under the worker
/// that makes a call when no request waits.
fn bare(rows: u64, clock: Clock, mix: Mix) -> Reading {
    let bare = arrivals(Seed::Unfloated, Worker::Sound, rows, 90, clock, mix);
    println!("{rows} rows, {mix:?}, {} µs a call", clock.call);
    println!("{HEAD}");
    println!("{}", bare.row("no float"));
    bare
}

/// The law at one size on both clocks, and each seed refused for its own reason on
/// `seeds`, a clock that shows it at that size. On each clock the debt with no float is
/// refused by the law: a commit waits behind one reply for each freeze. Under the sound
/// debt no commit is due behind more than one call, and none waits longer for its reply
/// than under that one.
fn law(rows: u64, clocks: &[Clock], seeds: Option<Clock>, lump: std::ops::RangeInclusive<u64>) {
    let mut bares = Vec::new();
    for &clock in clocks {
        let bare = bare(rows, clock, Mix::Marks);
        let refused = judge(&bare, &bare, 0).unwrap_err();
        println!(
            "no float: {refused}; behind the replies of the seconds {:?}",
            bare.lumped
        );
        // The debt with no float: one lump for each time the logs pass two thirds of a
        // bound, about every 15 s, of the calls of a batch's charge at the size the
        // files hold at the rest before it: 25 to 27 at 64,000 rows and 50 to 64 at
        // 512,000. On the slower clock the batches behind that one wait too, at
        // 512,000 rows.
        let runs = bare.lumped.chunk_by(|a, b| b.0 - a.0 < 5);
        let most: Vec<_> = runs
            .map(|run| run.iter().map(|lump| lump.1).max().unwrap())
            .collect();
        let whole = most.iter().filter(|calls| lump.contains(calls)).count();
        // One of the six may be less: a batch that passes two thirds by a few entries.
        assert!(
            most.len() == 6 && whole >= 5 && most.iter().all(|calls| calls <= lump.end()),
            "{most:?}"
        );
        let sound = steady(&bare, Seed::Sound, Worker::Sound, clock, Mix::Marks, 0).unwrap();
        let most = |reading: &Reading| (at(&reading.behind, 100), at(&reading.late, 100));
        println!(
            "{rows} rows: most ahead of a due commit and longest due to reply in µs {:?}, and with no float {:?}",
            most(&sound),
            most(&bare)
        );
        assert!(most(&sound).0 <= 1 && most(&sound).1 <= most(&bare).1);
        bares.push((clock.call, bare));
    }
    let Some(clock) = seeds else { return };
    let place = bares.iter().position(|bare| bare.0 == clock.call);
    let marks = bares
        .remove(place.expect("the seeds' clock is one the law ran on"))
        .1;
    for (seed, worker, reason) in [
        (Seed::Sound, Worker::WaitsForRest, "behind"),
        (Seed::Sound, Worker::Settles, "freezes where"),
        (Seed::FliesAtRest, Worker::Sound, "freezes where"),
    ] {
        let refused = steady(&marks, seed, worker, clock, Mix::Marks, 0).unwrap_err();
        println!("{seed:?}, {worker:?}: {refused}");
        assert!(refused.contains(reason), "{refused}");
    }
}

/// Batches of 120 rows take more of the bounds than may float. A commit then waits for
/// more than one call once for each freeze, as before the float, and what the calls in
/// the gaps wrote is met against the charges behind them: a seeded debt that counts
/// nothing ahead is refused.
fn wide(rows: u64) {
    let wide = bare(rows, CLOCK, Mix::Wide);
    let freezes = wide.flushes.1;
    steady(&wide, Seed::Sound, Worker::Sound, CLOCK, Mix::Wide, freezes).unwrap();
    let refused = steady(
        &wide,
        Seed::AheadUnpaid,
        Worker::Sound,
        CLOCK,
        Mix::Wide,
        freezes,
    );
    let refused = refused.unwrap_err();
    println!("AheadUnpaid: {refused}");
    assert!(refused.contains("behind"), "{refused}");
}

#[test]
fn seeded_workers_and_debts_are_refused_and_a_commit_under_a_steady_arrival_waits_for_one_call() {
    law(8_000, &[SLOW], Some(SLOW), 21..=38);
}

#[test]
#[ignore = "hourly: the law of a steady arrival at 8,000 rows on both clocks"]
fn hourly_a_commit_under_a_steady_arrival_of_8_000_rows_waits_for_one_call_on_both_clocks() {
    law(8_000, &[CLOCK, SLOW], Some(SLOW), 21..=38);
}

#[test]
#[ignore = "hourly"]
fn hourly_seeded_workers_and_debts_are_refused_and_a_commit_under_a_steady_arrival_waits_for_one_call(
) {
    law(64_000, &[CLOCK, SLOW], Some(CLOCK), 25..=27);
    law(512_000, &[CLOCK, SLOW], None, 50..=64);
    wide(64_000);
}

/// The law on other arrivals: strict one-row commits alone, on both clocks; and strict
/// batches alone, which leave the worker less than half its time and are outside it.
#[test]
#[ignore = "hourly"]
fn hourly_the_law_holds_for_one_row_commits_and_stops_where_an_arrival_leaves_no_room() {
    for clock in [CLOCK, SLOW] {
        let bare = bare(64_000, clock, Mix::Rows);
        steady(&bare, Seed::Sound, Worker::Sound, clock, Mix::Rows, 0).unwrap();
    }
    let bare = bare(64_000, CLOCK, Mix::Batches);
    let outside = steady(&bare, Seed::Sound, Worker::Sound, CLOCK, Mix::Batches, 0).unwrap_err();
    println!("22 strict batches a second: {outside}");
    assert!(outside.contains("leaves no room"), "{outside}");
}

/// A burst has no gap, so each batch's charge is waited for one commit later and no
/// work is done ahead: the debt that counts no work ahead counts the same, call for
/// call. Against the debt with no float nothing is refused, the logs stay under their
/// bounds, the calls between two replies are the same at the median, within a twelfth
/// and one call at the 95th percentile and within a quarter and two calls at the 99th
/// and at the most, and their sum and the bytes written are within a twelfth: through
/// 512,000 rows the float costs 53 calls at the 95th percentile against 49, and 7 in
/// 100 more calls and bytes. A seeded float that is taken once is refused: one commit
/// of each flight waits for two charges.
///
/// `stated` is what the text states of the fill at each mark (`INTERFACE.md`, "The
/// float"): the most calls between two replies, and those at the 95th percentile, each
/// asserted by itself. The debt with no float is over the first and under the second
/// from 512,000 rows, and the float taken once is over the first.
fn same_burst(marks: &[u64], stated: &[(u64, u64)]) {
    println!("{HEAD}");
    let (sound, before) = (burst(Seed::Sound, marks), burst(Seed::AheadUnpaid, marks));
    let bare = burst(Seed::Unfloated, marks);
    let tail = |reading: &Reading, bare: &Reading| {
        [99, 100].map(|part| at(&reading.waits, part) <= at(&bare.waits, part) * 5 / 4 + 2)
    };
    let within = |reading: &Reading, (most, p95): (u64, u64)| {
        [
            at(&reading.waits, 100) <= most,
            at(&reading.waits, 95) <= p95,
        ]
    };
    let once = &burst(Seed::FloatsOnce, &marks[..1])[0];
    println!("{}", once.row("a float taken once"));
    assert_eq!(tail(once, &bare[0]), [false, false], "a float taken once");
    assert!(!within(once, stated[0])[0], "a float taken once");
    for (bare, stated) in bare.iter().zip(stated).skip(1) {
        assert_eq!(
            within(bare, *stated),
            [false, true],
            "no float, {} rows",
            bare.rows
        );
    }
    for (((sound, before), bare), stated) in sound.iter().zip(&before).zip(&bare).zip(stated) {
        println!("{}", sound.row("sound"));
        println!("{}", bare.row("no float"));
        println!(
            "{} rows: the logs reach {} and {} parts in 65,536 of a bound",
            sound.rows, sound.peak, bare.peak
        );
        assert_eq!(within(sound, *stated), [true, true], "{} rows", sound.rows);
        assert_eq!(
            (&sound.waits, sound.written, sound.refused, sound.settle),
            (&before.waits, before.written, before.refused, before.settle),
            "{} rows",
            sound.rows
        );
        assert_eq!((sound.refused, bare.refused), (0, 0), "{} rows", sound.rows);
        assert!(sound.peak < Pace::FULL && sound.peak <= bare.peak + Pace::FULL / 36);
        for part in [50, 95] {
            let (sound, bare) = (at(&sound.waits, part), at(&bare.waits, part));
            assert!(
                sound <= bare + bare / 12 + 1,
                "{sound} calls against {bare}"
            );
        }
        assert_eq!(tail(sound, bare), [true, true], "{} rows", sound.rows);
        assert!(sound.sum * 12 <= bare.sum * 13 && sound.written * 12 <= bare.written * 13);
    }
}

#[test]
fn a_burst_counts_as_it_did_call_for_call() {
    same_burst(&[8_000], &[(22, 21)]);
}

#[test]
#[ignore = "hourly"]
fn hourly_a_burst_counts_as_it_did_call_for_call() {
    same_burst(
        &[64_000, 512_000, 1_000_000],
        &[(30, 24), (63, 53), (99, 79)],
    );
}

/// Where a fill of `values` values of 64 KiB, `size` to a commit, is first refused, with
/// `pause` calls at most in the pause behind each reply, made while the module says
/// work is in flight: none is a burst sent back to back.
fn first_refusal(seed: Seed, size: u64, pause: u64, values: u64) -> Option<u64> {
    let mut burst = Burst::new(seed);
    for from in (0..values).step_by(size as usize) {
        burst.commit(Shape::Large, from, size, Durability::Relaxed);
        if burst.reading.refused != 0 {
            return Some(from);
        }
        for _ in 0..pause {
            if burst.store.debt.state(usize::MAX) != 2 {
                break;
            }
            let _ = burst.store.maintain();
        }
    }
    None
}

/// Values of 64 KiB are refused no earlier. Through 4,000 of them, four to a commit and
/// one, sent back to back and with one call or five in each pause, the fill is refused
/// under no debt but a float with no bound: the sound debt, the debt with no float and
/// the debt that counts no work ahead accept it whole. A float counted in commits
/// accepts those fills too, and is refused by commits of 16 values, each more than a
/// float may stand behind, at the fifth commit, where the sound debt accepts 800
/// values. A debt that counts the whole of what a call wrote ahead is refused by the
/// debt's own answers (`seeded_debt_that_counts_all_the_work_ahead_is_refused`), and a
/// float that a commit of these values is given by the float's own figures.
#[test]
#[ignore = "hourly"]
fn hourly_large_values_are_refused_no_earlier_and_seeded_floats_are() {
    let later = |first: Option<u64>| first.unwrap_or(u64::MAX);
    for size in [4, 1] {
        let before = first_refusal(Seed::AheadUnpaid, size, 0, 4_000);
        for pause in [0, 1, 5] {
            let bare = first_refusal(Seed::Unfloated, size, pause, 4_000);
            let sound = first_refusal(Seed::Sound, size, pause, 4_000);
            println!("values of 64 KiB, {size} to a commit, {pause} calls in a pause: first refused at {sound:?}, and at {bare:?} with no float");
            assert!(later(sound) >= later(bare) && later(sound) >= later(before));
            assert!(pause != 0 || sound == before);
        }
        let seeded = first_refusal(Seed::FloatUnbounded, size, 1, 4_000);
        println!("a float with no bound, {size} to a commit, 1 call in a pause: first refused at {seeded:?}");
        assert!(later(seeded) < later(before));
    }
    for pause in [0, 1, 5] {
        let sound = first_refusal(Seed::Sound, 16, pause, 800);
        let seeded = first_refusal(Seed::FloatByCommits, 16, pause, 800);
        println!("values of 64 KiB, 16 to a commit, {pause} calls in a pause: first refused at {sound:?}, and at {seeded:?} under a float counted in commits");
        assert_eq!((sound, seeded), (None, Some(64)));
    }
}

/// The work a call wrote with nothing owed meets half of the charges behind it, by the
/// debt's own answers. A commit of 131,072 bytes of the bounds, behind which nothing
/// floats, is paid by one call, and a second call writes as much again with nothing
/// owed: the next such commit waits for half its charge. A debt that counts no work
/// ahead leaves it waiting for the whole, and a seeded debt that counts the whole of
/// that work for nothing.
#[test]
fn seeded_debt_that_counts_all_the_work_ahead_is_refused() {
    use crate::debt::{rate, Debt};
    let (took, unit) = (131_072, 4_096);
    let charge = rate(0) * took;
    let waits = |seed: Seed| {
        let mut debt = Debt::default();
        debt.seed = seed;
        let mut pace = Pace {
            held: Pace::FULL * 2 / 3 + 1,
            ..Pace::default()
        };
        debt.pay(Pace::default(), Some(false), None);
        pace.added = took;
        debt.charge(pace, 0, usize::MAX);
        pace.maintained = charge;
        debt.pay(pace, Some(true), None);
        assert!(!debt.owed(), "{seed:?}: the first commit's charge is paid");
        pace.maintained += charge;
        debt.pay(pace, Some(true), None);
        pace.added += took;
        debt.charge(pace, 0, usize::MAX);
        let mut waited = 0;
        while debt.owed() {
            pace.maintained += unit;
            debt.pay(pace, Some(true), None);
            waited += unit;
        }
        waited
    };
    assert_eq!(waits(Seed::Sound), charge / 2);
    assert_eq!(waits(Seed::AheadUnpaid), charge);
    assert_eq!(waits(Seed::AheadWhole), 0);
}

/// A scattered arrival into an empty store: commits of four values of 64 KiB, of two
/// and of one, strict batches of 100 rows and one-row commits, in the order a fixed
/// generator gives, three in four of them values, with `pause` calls at most in the
/// pause behind each reply, made while the module says work is in flight. Returns the
/// commits accepted before the first that was answered busy, or all of them.
fn scattered(seed: Seed, commits: u64, pause: u64) -> u64 {
    scattered_from(7, seed, commits, pause)
}

/// The same from another state of the generator: another order of the same mix.
fn scattered_from(state: u64, seed: Seed, commits: u64, pause: u64) -> u64 {
    let (mut burst, mut state, mut values, mut rows) = (Burst::new(seed), state, 0, 1 << 40);
    for _ in 0..commits {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let (shape, from, size, durability) = match (state >> 33) % 8 {
            0 => (Shape::Marks, &mut rows, 100, Durability::Strict),
            1 => (Shape::Marks, &mut rows, 1, Durability::Relaxed),
            2 | 3 => (Shape::Large, &mut values, 1, Durability::Relaxed),
            4 | 5 => (Shape::Large, &mut values, 2, Durability::Relaxed),
            _ => (Shape::Large, &mut values, 4, Durability::Relaxed),
        };
        burst.commit(shape, *from, size, durability);
        if burst.reading.refused != 0 {
            return burst.reading.commits - 1;
        }
        *from += size;
        for _ in 0..pause {
            if burst.store.debt.state(usize::MAX) != 2 {
                break;
            }
            let _ = burst.store.maintain();
        }
    }
    burst.reading.commits
}

/// Commits of mixed sizes are refused no earlier than with no float, sent back to back
/// and with a call in each pause, and the first 120 are accepted under both. A float
/// with no bound is refused.
///
/// That is one order of the mix, three quarters of it values of 64 KiB. Hourly, over
/// 1,500 commits in the orders of four states, sent both ways, each of the eight
/// arrivals is accepted whole under the sound debt and under the debt with no float.
fn mixed(commits: u64, pauses: &[u64]) {
    for &pause in pauses {
        let bare = scattered(Seed::Unfloated, commits, pause);
        let sound = scattered(Seed::Sound, commits, pause);
        println!("{commits} scattered commits, {pause} calls in a pause: {sound} accepted before a refusal, and {bare} with no float");
        assert!(
            sound >= bare && bare >= commits.min(200),
            "{sound} against {bare}"
        );
    }
    let seeded = scattered(Seed::FloatUnbounded, commits, 0);
    println!("a float with no bound: {seeded} accepted before a refusal");
    assert!(seeded < commits);
    if commits < 1_500 {
        return;
    }
    let (mut bare, mut sound) = (0, 0);
    for (state, pause) in [
        (7, 0),
        (7, 1),
        (8, 0),
        (8, 1),
        (10, 0),
        (10, 1),
        (12, 0),
        (12, 1),
    ] {
        let accepted =
            [Seed::Unfloated, Seed::Sound].map(|seed| scattered_from(state, seed, commits, pause));
        println!("state {state}, {pause} calls in a pause: {} accepted before a refusal, and {} with no float", accepted[1], accepted[0]);
        assert!(accepted[1] >= accepted[0], "state {state}");
        (bare, sound) = (bare + accepted[0], sound + accepted[1]);
    }
    println!("in sum {sound}, and {bare} with no float");
    assert_eq!((sound, bare), (8 * commits, 8 * commits));
}

/// The float in the wrong unit, which lends the charge of whatever came last, is
/// refused by values of 64 KiB, 16 to a commit with a call in each pause, where the
/// sound debt accepts 200 of them.
#[test]
fn seeded_floats_are_refused_by_a_scattered_arrival_of_mixed_sizes() {
    mixed(120, &[0]);
    let (sound, seeded) = (
        first_refusal(Seed::Sound, 16, 1, 200),
        first_refusal(Seed::FloatByCommits, 16, 1, 200),
    );
    println!("a float counted in commits: first refused at {seeded:?}");
    assert!(sound.is_none() && seeded.is_some());
}

#[test]
#[ignore = "hourly"]
fn hourly_seeded_floats_are_refused_by_a_scattered_arrival_of_mixed_sizes() {
    mixed(120, &[0, 1]);
    mixed(1_500, &[0, 1]);
}

/// The float falls with the room: a commit that leaves the logs at a bound floats
/// nothing, so all that is owed is waited for there, and one at two thirds floats the
/// charge of a fifteenth of the room. It is read at each commit and needs no gap: sent
/// back to back, the second commit of a store at rest floats with the first. A seeded
/// float that stands whole at the bound is refused, and so is one that is taken once,
/// behind which the second commit waits for both charges.
#[test]
fn seeded_floats_that_stand_at_the_bound_or_are_taken_once_are_refused() {
    use crate::debt::{rate, Debt, FLOAT, THIRD};
    let pace = |added: u64, held: u64| Pace {
        added,
        held,
        ..Pace::default()
    };
    let crossed = Pace::FULL * 2 / 3 + 1;
    let owes = |seed: Seed, gap: bool, held: u64| {
        let mut debt = Debt::default();
        debt.seed = seed;
        debt.pay(pace(0, 0), Some(false), None);
        debt.charge(pace(4_096, crossed), 0, usize::MAX);
        let bare = seed == Seed::Unfloated;
        assert_eq!(
            (debt.owed(), debt.state(usize::MAX)),
            (bare, 2 - u32::from(bare))
        );
        if gap {
            debt.pay(pace(4_096, crossed), Some(true), None);
        }
        debt.charge(pace(8_192, held), 0, usize::MAX);
        (debt.owed(), debt.lent())
    };
    // Two charges of a unit of extent, less the unit the call in the gap paid.
    let (unit, paid) = (rate(0) * 4_096, 2 * rate(0) * 4_096 - 4_096);
    assert!(2 * unit <= rate(0) * THIRD / FLOAT);
    assert_eq!(owes(Seed::Sound, true, crossed), (false, paid));
    assert_eq!(owes(Seed::Sound, true, Pace::FULL), (true, 0));
    assert_eq!(owes(Seed::FloatStands, true, Pace::FULL), (false, paid));
    assert_eq!(owes(Seed::Sound, false, crossed), (false, 2 * unit));
    assert_eq!(owes(Seed::FloatsOnce, false, crossed), (true, 0));
}

/// A burst of the marks' batches into an empty store with a gap behind every `every`th:
/// `pause` calls at most, made while the module says work is in flight.
fn gapped(seed: Seed, rows: u64, every: u64, pause: u64) -> Reading {
    let mut burst = Burst::new(seed);
    for from in (0..rows).step_by(100) {
        burst.commit(Shape::Marks, from, 100, Durability::Strict);
        for _ in 0..pause * u64::from(from / 100 % every == 0) {
            if burst.store.debt.state(usize::MAX) != 2 {
                break;
            }
            let _ = burst.store.maintain();
        }
    }
    burst.mark(rows)
}

/// Over a store of `rows` rows at rest, batches of the marks until one leaves it past
/// two thirds of a bound, then at once a commit of `values` values of 64 KiB, sent
/// again behind the worker's calls while it is answered busy, eight times at most: the
/// times it was, and the calls from the batch's reply to the sending that was accepted.
fn behind(seed: Seed, rows: u64, values: u64) -> (u64, u64) {
    let mut burst = filled(seed, rows);
    let mut from = 0;
    while burst.store.debt.resting() {
        burst.commit(Shape::Marks, from, 100, Durability::Strict);
        from += 100;
    }
    let (large, mut calls) = (
        batch(Shape::Large, 1 << 40, values),
        *burst.reading.waits.last().unwrap(),
    );
    for busy in 0..8 {
        match burst.store.commit(&large, Durability::Relaxed) {
            Ok(()) => return (busy, calls),
            Err(Refusal::Busy) => calls += burst.store.own(),
            Err(refusal) => panic!("a commit was refused: {refusal}"),
        }
    }
    (8, calls)
}

/// The loan taken again and again: a burst with a gap behind every `every`th batch, in
/// which the float is paid and taken again. Nothing is refused, the logs stay under
/// their bounds and no nearer them than with no float by more than a thirty-sixth, and
/// the most calls between two replies are within a quarter and two calls. A float with
/// no bound is refused.
fn loaned(rows: u64, gaps: &[(u64, u64)]) {
    println!("{HEAD}");
    for &(every, pause) in gaps {
        let (bare, sound) = (
            gapped(Seed::Unfloated, rows, every, pause),
            gapped(Seed::Sound, rows, every, pause),
        );
        println!(
            "{}",
            bare.row(&format!("no float, {pause} calls behind every {every}"))
        );
        println!(
            "{}",
            sound.row(&format!("sound, {pause} calls behind every {every}"))
        );
        assert_eq!((sound.refused, bare.refused), (0, 0));
        assert!(sound.peak < Pace::FULL && sound.peak <= bare.peak + Pace::FULL / 36);
        assert!(at(&sound.waits, 100) <= at(&bare.waits, 100) * 5 / 4 + 2);
        assert!(sound.sum * 24 <= bare.sum * 25);
    }
    let (every, pause) = gaps[0];
    let seeded = gapped(Seed::FloatUnbounded, rows, every, pause);
    println!("{}", seeded.row("a float with no bound"));
    assert!(seeded.refused > 0, "a float with no bound refused nothing");
}

#[test]
fn seeded_floats_are_refused_by_a_burst_with_gaps_and_a_loan_taken_again_refuses_nothing() {
    loaned(8_000, &[(1, 1), (2, 1), (5, 1)]);
}

#[test]
#[ignore = "hourly"]
fn hourly_seeded_floats_are_refused_by_a_burst_with_gaps_and_a_loan_taken_again_refuses_nothing() {
    loaned(64_000, &[(1, 1), (2, 1), (3, 2), (5, 1), (8, 4)]);
}

/// The arrival that finds the loan: a commit that needs more than the room the logs have
/// left, sent behind a floated batch with no call between them. It is answered as with
/// no float: busy once where it passes a bound, 27 values of 64 KiB and more, up to
/// the 60 that a batch may hold, and accepted when sent again, behind no more calls;
/// under that, accepted at once. What answers it is the flush a refused commit owes,
/// which no float lends against: a seeded debt in which that commit owes nothing is
/// refused, its commit busy at every sending.
#[test]
fn seeded_debts_are_refused_by_a_commit_of_the_room_left_behind_a_floated_batch() {
    room_left(&[60]);
}

#[test]
#[ignore = "hourly: a commit of the room left at 26, 27 and 60 values of 64 KiB"]
fn hourly_a_commit_of_the_room_left_behind_a_floated_batch_is_busy_once_from_27_values() {
    room_left(&[26, 27, 60]);
}

fn room_left(sizes: &[u64]) {
    for &values in sizes {
        let (bare, sound) = (
            behind(Seed::Unfloated, 8_000, values),
            behind(Seed::Sound, 8_000, values),
        );
        println!("{values} values of 64 KiB behind the batch that crosses: busy and calls {sound:?}, and {bare:?} with no float");
        assert_eq!(sound.0, u64::from(values > 26));
        assert!(sound.0 == bare.0 && (sound.1 <= bare.1));
    }
    let seeded = behind(Seed::BusyOwesNothing, 8_000, 60);
    println!("a refused commit that owes nothing: {seeded:?}");
    assert_eq!(seeded.0, 8, "{seeded:?}");
}

/// What a phone reads as a burst, at one size: 300 batches over a store at rest. With no
/// float the 95th percentile of the calls between two replies is the charge of a batch
/// and the calls of its wait that write less than a slice, within four calls of the
/// phones' `charge`: 29 and 59 here. `charge` is two phones' reading of a list of four
/// runs, and no phone has read a list of six. The float changes the median nowhere and
/// refuses nothing, and the most calls are within a quarter and two calls.
fn phones(rows: u64, charge: u64) {
    println!("{HEAD}");
    let (bare, sound) = (
        after(Seed::Unfloated, rows, 300, 1).remove(0),
        after(Seed::Sound, rows, 300, 1).remove(0),
    );
    println!("{}", bare.row("no float"));
    println!("{}", sound.row("sound"));
    assert!(at(&bare.waits, 95).abs_diff(charge) <= 4, "{charge}");
    assert_eq!(
        (bare.refused, sound.refused, at(&sound.waits, 50)),
        (0, 0, 0)
    );
    assert!(at(&sound.waits, 100) <= at(&bare.waits, 100) * 5 / 4 + 2);
    assert!(sound.sum * 24 <= bare.sum * 25);
}

#[test]
#[ignore = "hourly"]
fn hourly_a_burst_over_a_store_at_rest_counts_what_two_phones_read() {
    phones(64_000, 25);
    phones(512_000, 59);
}

/// The float's size, by the debt's own answers, in the figures of the text: behind a
/// commit that took at most a 16th of the room two thirds of a bound leaves, 65,536
/// bytes of the bounds or 512 entries, the charge of a 15th of the room the logs have
/// left stands unpaid, and that room is never more than the 1,048,560 bytes the first
/// part past two thirds leaves, however little the logs hold once a flush is published.
/// `stands` is what stands unpaid, and whether a commit waits, behind the last of
/// `commits` commits sent back to back over a store at rest whose files hold `size`,
/// the first of which leaves the logs past two thirds and the last at `held` parts,
/// each taking `added` bytes of extent and `entries` entries.
fn stands(seed: Seed, size: u64, commits: u64, took: (u64, u64), held: u64) -> (bool, u64) {
    let mut debt = crate::debt::Debt::default();
    debt.seed = seed;
    debt.pay(Pace::default(), Some(false), None);
    for commit in 1..=commits {
        let pace = Pace {
            added: commit * took.0,
            shared: commit * took.1 * 128,
            held: if commit == commits { held } else { 43_691 },
            ..Pace::default()
        };
        debt.charge(pace, size, usize::MAX);
    }
    (debt.owed(), debt.lent())
}

fn pinned(seed: Seed) -> Result<(), String> {
    use crate::debt::rate;
    // A new store, one of 33 MiB, and 1,000,000 rows of the marks at 430 bytes.
    let sizes = [(0, 10), (33 << 20, 13), (430_000_000, 47)];
    // The parts held and the room left in bytes of the bound on records: just past two
    // thirds, midway, one part under the bound, at the bound, and under two thirds, as
    // the logs are in a flight once the frozen log's flush is published.
    let rooms = [
        (43_691, 1_048_560),
        (54_613, 524_304),
        (65_535, 48),
        (65_536, 0),
        (20_000, 1_048_560),
        (0, 1_048_560),
    ];
    let mut wrong = Vec::new();
    let mut expect = |name: String, read: (bool, u64), stated: (bool, u64)| {
        if read != stated {
            wrong.push(format!(
                "{name}: {read:?}, where the text states {stated:?}"
            ));
        }
    };
    for (size, price) in sizes {
        assert_eq!(rate(size), price);
        for (held, room) in rooms {
            // Two commits of the cap's size owe more than any float: the float stands whole.
            let read = stands(seed, size, 2, (65_536, 0), held);
            let name = format!("a charge of {price} at {held} parts");
            expect(name, read, (true, price * room / 15));
        }
    }
    let most = [699_040, 908_752, 3_285_488];
    for ((size, price), most) in sizes.into_iter().zip(most) {
        let read = stands(seed, size, 2, (4_096, 512), 43_691);
        expect(
            format!("the most at a charge of {price}"),
            read,
            (true, most),
        );
    }
    // The cap, 1 in 16 of the room two thirds leaves: its own charge floats whole there.
    for (took, floats) in [
        ((65_536, 0), true),
        ((65_537, 0), false),
        ((4_096, 512), true),
        ((4_096, 513), false),
    ] {
        let stated = (!floats, 655_360 * u64::from(floats));
        expect(
            format!("a commit of {took:?}"),
            stands(seed, 0, 1, took, 43_691),
            stated,
        );
    }
    // A commit of the cap's size floats whole while 15 parts in 16 of that room are left.
    expect(
        "at 45,056 parts".into(),
        stands(seed, 0, 1, (65_536, 0), 45_056),
        (false, 655_360),
    );
    expect(
        "at 45,057 parts".into(),
        stands(seed, 0, 1, (65_536, 0), 45_057),
        (true, 655_328),
    );
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("; "))
    }
}

/// The most that stands unpaid behind a reply of a burst of the marks into an empty
/// store, whose charge is 10 throughout, with the parts the logs held there.
fn most_lent(rows: u64) -> (u64, u64) {
    let (mut burst, mut most) = (Burst::new(Seed::Sound), (0, 0));
    for from in (0..rows).step_by(100) {
        burst.commit(Shape::Marks, from, 100, Durability::Strict);
        most = most.max((burst.store.debt.lent(), burst.store.store.written().held));
    }
    assert_eq!(crate::debt::rate(burst.store.pool.held()), 10);
    most
}

#[test]
fn seeded_float_of_a_tenth_is_refused_by_the_floats_own_figures() {
    assert_eq!(pinned(Seed::Sound), Ok(()));
    let seeded = pinned(Seed::FloatTenth).unwrap_err();
    println!("a float of a tenth: {seeded}");
    assert!(seeded.contains("the most at a charge of 10: (true, 1048560)"));
    let large = pinned(Seed::FloatsLarge).unwrap_err();
    println!("a float given to a commit of any size: {large}");
    assert!(large.starts_with("a commit of (65537, 0): (false, 655370)"));
    assert!(large.contains("a commit of (4096, 513): (false, 656640)"));
}

/// In a flight the logs hold less than two thirds once the frozen log's flush is
/// published, and the float there is that of two thirds, no more.
#[test]
fn the_most_that_stands_unpaid_in_a_burst_is_the_float_at_two_thirds() {
    let most = most_lent(8_000);
    println!(
        "the most that stood unpaid behind a reply of a burst: {} bytes at {} parts",
        most.0, most.1
    );
    assert!(most.0 <= 699_040, "{most:?}");
}

/// The float's price. Over a new store at rest, relaxed commits of entries with 3-byte
/// keys bring the logs to 16,376 entries of the 24,576 of their bound, where nothing is
/// charged; then `run` commits of 9 entries are sent with no gap, the first of which
/// leaves the logs past two thirds; then one commit of `last` entries, sent again
/// behind the worker's calls while it is answered busy, eight times at most. Returns
/// the times it was, the calls the worker made in the run, and the entries the store
/// holds at the end.
fn priced(seed: Seed, run: u64, last: u64) -> (u64, u64, u64) {
    let mut burst = Burst::new(seed);
    burst.store.rested();
    let mut from = 0;
    for entries in [1_000; 16].into_iter().chain([376]) {
        burst.commit(Shape::Entries, from, entries, Durability::Relaxed);
        from += entries;
    }
    assert!(burst.store.debt.resting() && burst.reading.sum == 0);
    for _ in 0..run {
        burst.commit(Shape::Entries, from, 9, Durability::Relaxed);
        from += 9;
    }
    assert_eq!(burst.reading.refused, 0, "a commit of the run was refused");
    let (calls, batch) = (burst.reading.sum, batch(Shape::Entries, from, last));
    let busy = (0..8).find(|_| {
        let accepted = burst.store.commit(&batch, Durability::Relaxed) == Ok(());
        burst.store.own();
        accepted
    });
    let mut count = 0;
    let counted = burst.store.store.range(super::ALL, &mut |_, _| {
        count += 1;
        true
    });
    assert_eq!(counted, Ok(()));
    (busy.unwrap_or(8), calls, count)
}

/// The law of the float's price, over gapless runs of each length in `runs` and last
/// commits of each size in `sizes`. With no float the freeze is taken behind the commit
/// that leaves the logs past two thirds, its flush is published 8 commits later, and
/// every last commit here is accepted at once. With the float no call is made while
/// what is owed may float, and the flush, nine calls here, is published later: until
/// it is, the last commit finds the logs as the run left them, and where they and it
/// pass the bound it is answered busy once, charged a flush, and accepted at the
/// second sending; nothing is lost. What is lent is the maintenance of at most
/// 69,904 bytes of the bounds, 546 entries: the worker's first call is made behind the
/// 57th commit of the run, 65,664 bytes of arrivals from the rest, and past 69,904
/// bytes of arrivals it has always been made.
fn price(seed: Seed, runs: &[u64], sizes: &[u64]) -> Result<u64, String> {
    let mut busied = 0;
    for &run in runs {
        for &last in sizes {
            let (bare, sound) = (priced(Seed::Unfloated, run, last), priced(seed, run, last));
            println!("a run of {run} and a commit of {last} entries: busy, calls in the run and entries held {sound:?}, and {bare:?} with no float");
            let held = 16_376 + 9 * run;
            let passes = held + last > 24_576 && sound.1 < 9;
            let stated = (u64::from(passes), u64::from(run >= 57), held + last);
            let read = (sound.0, sound.1.min(1), sound.2);
            if (bare.0, bare.2) != (0, held + last) {
                return Err(format!("no float, a run of {run} and {last}: {bare:?}"));
            }
            if read != stated || (sound.1 == 0 && run * 9 * 128 > 69_904) {
                return Err(format!(
                    "a run of {run} and {last}: {sound:?}, where the law states {stated:?}"
                ));
            }
            busied += sound.0;
        }
    }
    Ok(busied)
}

/// The arrival that the float makes busy once: 55 commits of 9 entries with no gap
/// behind the rest, then one of 8,000. A seeded debt in which a refused commit owes
/// nothing is busy seven times, until the slices inside the sendings have written the
/// flush, and a float of a tenth, or one with no bound, has
/// made no call 92,160 bytes of arrivals past the rest.
#[test]
fn seeded_floats_and_debts_are_refused_by_the_floats_price() {
    assert_eq!(priced(Seed::Unfloated, 55, 8_000), (0, 9, 24_871));
    assert_eq!(priced(Seed::Sound, 55, 8_000), (1, 0, 24_871));
    assert_eq!(price(Seed::Sound, &[8, 56, 57, 80], &[1_000, 8_000]), Ok(2));
    let owes = price(Seed::BusyOwesNothing, &[55], &[8_000]).unwrap_err();
    assert!(owes.contains("(7, 0, 24871), where the law"), "{owes}");
    for seed in [Seed::FloatTenth, Seed::FloatUnbounded] {
        let seeded = price(seed, &[80], &[1_000]).unwrap_err();
        println!("{seed:?}: {seeded}");
        assert!(seeded.contains("(0, 0, 18096), where the law"), "{seeded}");
    }
}

#[test]
#[ignore = "hourly"]
fn hourly_the_floats_price_is_one_busy_answer_over_runs_and_sizes() {
    let runs = [1, 8, 40, 55, 56, 57, 64, 80, 160, 512];
    let busied = price(Seed::Sound, &runs, &[1_000, 2_000, 4_000, 8_000, 8_190]);
    assert_eq!(busied, Ok(11));
}
