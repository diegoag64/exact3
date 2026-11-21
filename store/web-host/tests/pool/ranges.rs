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
use crate::debt::Seed;
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Refusal};
use exact_store_web::Options;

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

/// A store of `rows` rows of the marks at rest, in which an earlier handle deleted
/// a stretch of rows one after another, flushed them as a run and closed before the merge
/// down that run owed it. The handle that finds the run knows no stretch in it.
fn found(seed: Seed, options: Options, rows: u64) -> Session {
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
    let mut store = store.reopen();
    store.debt.seed = seed;
    store.rested();
    let pace = store.store.written();
    assert!(
        store.debt.state() == 0 && !pace.owes,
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
        while free < due && store.debt.state() == 2 {
            let _ = store.maintain();
            (free, calls) = (free + clock.call, calls + 1);
        }
        assert_ne!(
            store.debt.state(),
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
/// it are within the bound on each clock. Returns those, for the two clocks.
fn law(options: Options, rows: u64) -> [u64; 2] {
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
    CLOCKS.map(|clock| {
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
    })
}

#[test]
fn a_range_that_leaves_a_run_owing_starts_its_merge_in_the_gaps() {
    law(small(), 8_000);
}

#[test]
#[ignore = "hourly: the ranges that pass a found stretch at 64,000 rows, and at the default level"]
fn hourly_a_range_that_leaves_a_run_owing_starts_its_merge_in_the_gaps() {
    law(small(), 64_000);
    law(Options::default(), 40_000);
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
            store.debt.state(),
            2,
            "the range starts the merge it left owed"
        );
    }
    for _ in 0..gaps {
        if store.debt.state() == 2 {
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

#[test]
fn a_burst_behind_a_range_that_started_a_merge_is_refused_no_more() {
    let alone = burst(Seed::Sound, 8_000, false, 0);
    let behind = [0, 16, 64].map(|gaps| burst(Seed::Sound, 8_000, true, gaps));
    println!("a burst of 100 batches: {alone} refused with no range ahead, {behind:?} behind a range and 0, 16 and 64 calls");
    assert!(behind.iter().all(|refused| *refused <= alone));
}
