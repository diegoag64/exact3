//! A range that leaves a run owing starts its merge (LLP 1172.026.004 §5). Over the real
//! store, with the worker's loop modelled as in `even.rs`: a range is a request, and
//! between two of them the worker makes one call at a time while the module says work
//! is in flight.
//!
//! The law (W10). Workload: the calls the owed merge takes, `settle`, which grow with
//! the run below the found one, and the calls a gap between two ranges holds. Counted:
//! the ranges that pass the stretch, by their file calls. Bound: the first range and one
//! more for each gap the merge's calls fill. A debt left at rest by the range is
//! refused: every range passes the stretch until the store is left alone.
use super::pace::{batch, Session, Shape};
use crate::debt::{Debt, Seed};
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Refusal};
use exact_store_web::{Options, Pace};
use std::sync::OnceLock;

/// The first row the found run deletes. Its deletes one after another are more than a
/// run may keep once they are known, and under its share of the run below, so no count
/// owes them: 600 over a bound of 256, and 2,400 over the default 2,048.
const FIRST: u64 = 1_000;
/// A fling asks for a window each frame, in µs.
const FRAME: u64 = 16_000;

fn key(row: u64) -> Vec<u8> {
    format!("{row:040}").into_bytes()
}

/// A level of 1 MiB, so that a store of 8,000 rows holds a run below the newest level,
/// of 12,000 entries or more, whose share is over 600 deletes.
fn small() -> Options {
    Options {
        level_bytes: 1 << 20,
        level_deletes: 256,
        ..Options::default()
    }
}

fn stretch(options: Options) -> u64 {
    [600, 2_400][usize::from(options.level_deletes > 256)]
}

/// What a worker left under its names: a store of `rows` rows of the marks at rest, in
/// which it deleted a stretch of rows one after another, flushed them as a run and closed
/// before the merge down that run owed it.
fn left(options: Options, rows: u64) -> Vec<Vec<u8>> {
    let mut store = Session::open(Seed::Sound, options);
    let commit = |store: &mut Session, batch: &Batch| {
        while let Err(refusal) = store.commit(batch, Durability::Strict) {
            assert_eq!(refusal, Refusal::Busy);
            store.own();
        }
        store.own();
    };
    for from in (0..rows).step_by(100) {
        commit(&mut store, &batch(Shape::Marks, from, 100));
    }
    store.rested();
    let deleted = (FIRST..FIRST + stretch(options)).map(|row| Operation::Delete(key(row)));
    commit(&mut store, &Batch::new(deleted).unwrap());
    // Rows beyond the store's fill the log to its freeze. The flush is published where
    // the logs hold less than they did, and the handle is closed there, before the
    // merge down that the run owes is written and with nothing in the log to flush.
    let mut from = rows;
    while !store.store.written().owes {
        let marks = batch(Shape::Marks, from, 100);
        store.commit(&marks, Durability::Strict).unwrap();
        from += 100;
    }
    let held = store.store.written().held;
    while store.store.written().held >= held {
        store.maintain().unwrap();
    }
    store.left()
}

/// A new worker over what `left` leaves: its handle finds the run and knows no stretch
/// in it. The smallest store is written once and each check opens a copy of its bytes.
fn found(seed: Seed, options: Options, rows: u64) -> Session {
    static SMALL: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    let names = if rows == 8_000 && options.level_deletes == 256 {
        SMALL.get_or_init(|| left(options, rows)).clone()
    } else {
        left(options, rows)
    };
    let mut store = Session::over_names(seed, options, &names);
    store.rested();
    let pace = store.store.written();
    assert!(
        store.debt.state(usize::MAX) == 0 && !pace.owes,
        "the found store is at rest"
    );
    store
}

/// The window a fling asks for, 20 rows upward from the first deleted key: its file calls.
fn window(store: &mut Session) -> u64 {
    let low = key(FIRST);
    let range = Range {
        lo: Bound::Included(&low),
        limit: 20,
        ..super::ALL
    };
    let (rows, calls) = store.range(range);
    assert_eq!(rows, 20);
    calls
}

/// What a fling over the found run read: the file calls of each range, the worker's
/// calls in the gaps, the calls of the store left alone after the last range, and the
/// file calls of the same range after that rest.
#[derive(Debug)]
struct Fling {
    ranges: Vec<u64>,
    calls: u64,
    settle: u64,
    rested: u64,
}

impl Fling {
    /// The ranges that passed the stretch: those of more than twice the file calls the
    /// range makes once the stretch is merged down.
    fn passes(&self) -> u64 {
        let passed = |calls: &&u64| **calls > 2 * self.rested;
        self.ranges.iter().filter(passed).count() as u64
    }
}

/// The worker's clock, in µs: one call of its own, and a range.
#[derive(Clone, Copy)]
struct Clock {
    call: u64,
    read: u64,
}

const CLOCKS: [Clock; 2] = [
    Clock {
        call: 2_150,
        read: 1_000,
    },
    Clock {
        call: 4_300,
        read: 2_000,
    },
];

/// `ranges` ranges, one each frame. A call that began before a range fell due ends
/// ahead of it, and the range begins behind it.
fn fling(mut store: Session, ranges: u64, clock: Clock) -> Fling {
    let (mut free, mut calls, mut read) = (0, 0, Vec::new());
    for frame in 0..ranges {
        let due = frame * FRAME;
        while free < due && store.debt.state(usize::MAX) == 2 {
            let _ = store.maintain();
            (free, calls) = (free + clock.call, calls + 1);
        }
        assert_ne!(
            store.debt.state(usize::MAX),
            1,
            "no request waits for a range's merge"
        );
        read.push(window(&mut store));
        free = free.max(due) + clock.read;
    }
    let settle = store.rested();
    Fling {
        ranges: read,
        calls,
        settle,
        rested: window(&mut store),
    }
}

/// The law at one size: under the seed every range passes the stretch and the merge is
/// left to the rest, whose calls are the workload; under the rule the ranges that pass
/// it are within the bound on each of `clocks`. Returns those.
fn law(options: Options, rows: u64, clocks: &[Clock]) -> Vec<u64> {
    let seeded = fling(found(Seed::RangeRests, options, rows), 32, CLOCKS[0]);
    let first = seeded.ranges[0];
    println!(
        "{rows} rows: a range over the found run makes {first} file calls and {} once it is merged down; a debt left at rest: {} of 32 ranges pass it, {} calls in the gaps and {} at the rest",
        seeded.rested,
        seeded.passes(),
        seeded.calls,
        seeded.settle
    );
    assert!(first > 8 * seeded.rested, "the found run holds a stretch");
    assert_eq!((seeded.passes(), seeded.calls), (32, 0), "{seeded:?}");
    let law = |&clock: &Clock| {
        // The first range, the frames whose gaps the merge's calls fill, and one for
        // the call that began in a gap and ended behind it.
        let bound = 2 + (seeded.settle * clock.call).div_ceil(FRAME - clock.read);
        let sound = fling(found(Seed::Sound, options, rows), bound + 8, clock);
        let passes = sound.passes();
        println!(
            "{rows} rows, {} µs a call: {passes} ranges pass the stretch where the law allows {bound}, {} calls in the gaps and {} at the rest",
            clock.call, sound.calls, sound.settle
        );
        assert!((1..=bound).contains(&passes), "{sound:?}");
        // The passes are the first ranges, and the merge is written before the rest.
        let after = &sound.ranges[passes as usize..];
        assert!(after.iter().all(|calls| *calls <= 2 * sound.rested));
        assert!(sound.settle <= 2 && sound.calls >= seeded.settle - 2);
        passes
    };
    clocks.iter().map(law).collect()
}

/// The smallest size on one clock, with its seed, in every build.
#[test]
fn a_range_that_leaves_a_run_owing_starts_its_merge_in_the_gaps() {
    law(small(), 8_000, &CLOCKS[..1]);
}

/// The middle size is 56,000 rows. At 64,000 the run the worker left reaches the oldest
/// run's level with the run below it, so the new worker's rest merges it down by its
/// level and its ranges find no stretch.
#[test]
#[ignore = "hourly: the ranges that pass a found stretch on both clocks, at 56,000 rows and at the default level"]
fn hourly_a_range_that_leaves_a_run_owing_starts_its_merge_in_the_gaps() {
    law(small(), 8_000, &CLOCKS);
    law(small(), 56_000, &CLOCKS);
    law(Options::default(), 40_000, &CLOCKS);
}

/// The range's flight where a call is refused (INTERFACE.md, "Work in flight"), on an
/// origin with no room for a pool file's unit, which the merge's output needs. What
/// `debt` says: behind a range over the found run; once a call of the worker's own has
/// had its pool step refused; behind a second range there; behind a maintenance request
/// that is accepted when the origin has room again; and, on a debt alone, behind a range
/// that leaves work owed after a call the module refused. Then the worker's calls
/// before the refusal. A refusal stands: no range begins the calls again behind it.
fn stopped(seed: Seed) -> ([u32; 5], u64) {
    let mut store = found(seed, small(), 8_000);
    // The flight is the handle's: a worker started again finds the run with no stretch
    // known and nothing in flight, and its first range begins the merge again.
    window(&mut store);
    assert_eq!(store.debt.state(usize::MAX), 2);
    let mut store = store.reopen();
    let pace = store.store.written();
    assert!(store.debt.state(usize::MAX) == 0 && !pace.owes, "{pace:?}");
    store.room(false);
    window(&mut store);
    let (begun, mut calls) = (store.debt.state(usize::MAX), 0);
    while store.debt.state(usize::MAX) == 2 && calls < 8 {
        let _ = store.maintain();
        calls += 1;
    }
    let refused = store.debt.state(usize::MAX);
    window(&mut store);
    let again = store.debt.state(usize::MAX);
    assert!(store.store.written().owes && store.own() == 0);
    store.room(true);
    assert_eq!(store.maintain(), Ok(true));
    let accepted = store.debt.state(usize::MAX);
    let mut debt = Debt::default();
    debt.seed = seed;
    debt.pay(Pace::default(), None, None);
    let owes = Pace {
        owes: true,
        ..Pace::default()
    };
    debt.read(false, owes);
    (
        [begun, refused, again, accepted, debt.state(usize::MAX)],
        calls,
    )
}

#[test]
fn a_range_behind_a_refused_call_starts_no_call_of_the_workers_own() {
    // Three calls of the worker's own, the last of which is refused the unit of the
    // merge's output. The merge is then left to a rest or a charged commit.
    assert_eq!(stopped(Seed::Sound), ([2, 0, 0, 0, 0], 3));
}

#[test]
fn seeded_debt_that_flies_on_behind_a_refused_call_is_refused_by_a_range() {
    assert_eq!(stopped(Seed::FliesOn), ([2, 2, 2, 2, 2], 8));
}

/// A range the origin refuses midway, at the first read by which it has passed more of
/// the found run's deletes than the run may keep: the run owes its merge down whether
/// or not the range was answered, and a range after it finds that owed already and
/// starts nothing. So the refused range starts it. Returns what `debt` says behind it,
/// and of 32 ranges that follow, a frame apart, the worker's calls in their gaps and
/// the ranges that passed the stretch. `tells` is false for a module that tells the debt
/// only of a range it answered.
fn refused_midway(tells: bool) -> (u32, u64, u64) {
    let mut store = found(Seed::Sound, small(), 8_000);
    let low = key(FIRST);
    let range = Range {
        lo: Bound::Included(&low),
        limit: 20,
        ..super::ALL
    };
    let mut after = 0;
    while !store.store.written().owes {
        after += 1;
        store.fail_reads(after);
        let (result, rows, _) = store.ranged(range, tells);
        assert!(result.is_err(), "read {after}: {rows} rows");
    }
    store.fail_reads(0);
    let state = store.debt.state(usize::MAX);
    let fling = fling(store, 32, CLOCKS[0]);
    (state, fling.calls, fling.passes())
}

#[test]
fn a_range_refused_midway_starts_the_merge_it_left_owed() {
    let (state, calls, passes) = refused_midway(true);
    println!("a range refused midway: debt {state}, then {calls} calls in the gaps of 32 ranges, {passes} of which pass the stretch");
    assert!(
        state == 2 && calls > 100 && passes <= 20,
        "{calls} {passes}"
    );
    // A module that tells the debt only of an answered range leaves every later range
    // to pass the stretch until the store is left alone.
    assert_eq!(refused_midway(false), (0, 0, 32));
}

/// A burst right behind such a range: the first range over the found run, `gaps` calls
/// of the worker's own where the module says work is in flight, then 100 strict batches
/// of 100 rows sent back to back. Returns the commits answered busy.
fn burst(seed: Seed, rows: u64, range: bool, gaps: u64) -> u64 {
    let mut refused = 0;
    let mut store = found(seed, small(), rows);
    if range {
        window(&mut store);
        assert_eq!(
            store.debt.state(usize::MAX),
            2,
            "the range starts the merge it left owed"
        );
    }
    for _ in 0..gaps {
        if store.debt.state(usize::MAX) == 2 {
            let _ = store.maintain();
        }
    }
    for turn in 0..100 {
        let marks = batch(Shape::Marks, turn * 100 % (rows - 200), 100);
        while let Err(refusal) = store.commit(&marks, Durability::Strict) {
            assert_eq!(refusal, Refusal::Busy);
            refused += 1;
            store.own();
        }
        store.own();
    }
    refused
}

/// One gap in every build; the hourly check has three.
#[test]
fn a_burst_behind_a_range_that_started_a_merge_is_refused_no_more() {
    let alone = burst(Seed::Sound, 8_000, false, 0);
    let behind = burst(Seed::Sound, 8_000, true, 16);
    println!("a burst of 100 batches: {alone} refused with no range ahead, {behind} behind a range and 16 calls");
    assert!(behind <= alone);
}

#[test]
#[ignore = "hourly: a burst behind a range and 0, 16 and 64 calls"]
fn hourly_a_burst_behind_a_range_that_started_a_merge_is_refused_no_more() {
    let alone = burst(Seed::Sound, 8_000, false, 0);
    let behind = [0, 16, 64].map(|gaps| burst(Seed::Sound, 8_000, true, gaps));
    println!("a burst of 100 batches: {alone} refused with no range ahead, {behind:?} behind a range and 0, 16 and 64 calls");
    assert!(behind.iter().all(|refused| *refused <= alone));
}
