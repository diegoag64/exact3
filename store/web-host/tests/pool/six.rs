//! The list of six runs under the worker's pace (LLP 1172.026.004 §5), on the pool of
//! twelve files (LLP 1172.026.004.000 §3). A fill is sent back to back in each shape of
//! the pace's checks and the worker makes the calls its debt owes behind each reply, as
//! `session.mjs` does. Counted at every reply and after every call: the pool files that
//! hold a file of the store, and whether the list has room for the next freeze's run.
use super::pace::{batch, Session, Shape};
use crate::debt::Seed;
use crate::pool::FILES;
use exact_store_api::Durability;
use exact_store_web::Options;

const SHAPES: [(Shape, u64, Durability); 7] = [
    (Shape::Puts, 100, Durability::Strict),
    (Shape::Marks, 100, Durability::Strict),
    (Shape::Rows, 1, Durability::Strict),
    (Shape::Relaxed, 100, Durability::Relaxed),
    (Shape::Entries, 1_000, Durability::Relaxed),
    (Shape::Large, 4, Durability::Relaxed),
    (Shape::Churn, 100, Durability::Strict),
];

#[derive(Debug, Default, PartialEq)]
struct Reading {
    /// The most pool files that held a file of the store at once.
    named: usize,
    /// The replies and calls after which the list had no room for a freeze's run.
    full: u64,
    /// The commits answered busy, and the calls whose pool step was refused.
    busy: u64,
    steps: u64,
    calls: u64,
}

impl Reading {
    fn read(&mut self, store: &Session) {
        let named = |length: &Option<u64>| *length != Some(0);
        self.named = (self.named).max(store.pool.records().iter().filter(|l| named(l)).count());
        self.full += u64::from(store.store.written().list_room == 0);
        self.steps += u64::from(store.served.is_err());
    }
}

/// A fill of `rows` in one shape under `options`, and its rest.
fn filled(shape: (Shape, u64, Durability), rows: u64, options: Options) -> Reading {
    let mut store = Session::open(Seed::Sound, options);
    let mut reading = Reading::default();
    let (shape, size, durability) = shape;
    // Values of 64 KiB are counted as 32 rows each, and 4,000 of them at most.
    let rows = match shape {
        Shape::Large => (rows / 32).min(4_000),
        Shape::Entries => rows * 8,
        _ => rows,
    };
    for from in (0..rows).step_by(size as usize) {
        let batch = batch(shape, from, size);
        while store.commit(&batch, durability).is_err() {
            reading.busy += 1;
            reading.read(&store);
            let _ = store.maintain();
            reading.read(&store);
            if reading.busy > 1 << 16 {
                return reading;
            }
        }
        reading.read(&store);
        let mut calls = 0;
        while store.debt.owed() && calls < 1 << 16 {
            let _ = store.maintain();
            reading.read(&store);
            calls += 1;
        }
        reading.calls += calls;
    }
    reading.calls += store.rested();
    reading.read(&store);
    reading
}

const ROOM: &str = "the list had no room for a freeze";
const FILE: &str = "the pool had no file to give";

/// Each of `shapes` at `rows` over a list of `list` runs: the law's two counts.
fn law(shapes: &[(Shape, u64, Durability)], rows: u64, list: usize) -> Result<(), &'static str> {
    let options = Options {
        list_runs: list,
        ..Options::default()
    };
    for &shape in shapes {
        let began = std::time::Instant::now();
        let reading = filled(shape, rows, options);
        println!(
            "{:?} to {rows} rows, a list of {list}: {reading:?}, {:?}",
            shape.0,
            began.elapsed()
        );
        if reading.full != 0 {
            return Err(ROOM);
        }
        if reading.named > FILES || reading.steps != 0 || reading.busy != 0 {
            return Err(FILE);
        }
    }
    Ok(())
}

/// The list keeps room for a freeze's run and the pool of twelve files a file for every
/// job (W10): in each shape, at each size, no reply and no call leaves the list with no
/// room, no more than twelve pool files hold a file of the store, no pool step is
/// refused and no commit is answered busy.
#[test]
fn the_list_keeps_room_and_the_pool_a_file_at_every_size() {
    law(&SHAPES, 1_000, 6).unwrap();
}

#[test]
#[ignore = "hourly: the list and the pool at 8,000 rows"]
fn hourly_the_list_keeps_room_and_the_pool_a_file_at_8_000_rows() {
    law(&SHAPES, 8_000, 6).unwrap();
}

#[test]
#[ignore = "hourly: the list and the pool at 64,000 and 512,000 rows"]
fn hourly_the_list_keeps_room_and_the_pool_a_file_at_every_size() {
    for rows in [64_000, 512_000] {
        law(&SHAPES, rows, 6).unwrap();
    }
}

/// A list of five runs has no room for a freeze under 2,000 values of 64 KiB sent back
/// to back, and a list of seven asks the pool for a thirteenth file there, which stops
/// the store: each is refused by its own count, where the list of six keeps both.
#[test]
#[ignore = "hourly: 2,000 values of 64 KiB over lists of five, six and seven"]
fn hourly_seeded_lists_of_five_and_of_seven_are_refused() {
    let large = &SHAPES[5..6];
    assert_eq!(law(large, 64_000, 5), Err(ROOM));
    assert_eq!(law(large, 64_000, 7), Err(FILE));
    assert_eq!(law(large, 64_000, 6), Ok(()));
}
