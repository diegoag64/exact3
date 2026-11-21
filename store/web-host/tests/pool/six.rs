//! The list of six runs under the worker's pace (LLP 1172.026.004 §5), on the pool of
//! twelve files (LLP 1172.026.004.000 §3). A fill is sent back to back in each shape of
//! the pace's checks and the worker makes the calls its debt owes behind each reply, as
//! `session.mjs` does. Counted at every reply and after every call: the numbered files
//! the store holds or asks for, and whether the list has room for the next freeze's run.
//! A second fill, under bounds scaled down, reaches the state the twelve are counted
//! for, and three seeds are refused there.
use super::pace::{batch, Session, Shape};
use super::rig::Rig;
use crate::debt::Seed;
use crate::pool::{self, FILES, PIECE};
use exact_store_api::{Durability, Refusal, Store};
use exact_store_faults::Files;
use exact_store_files::{FileInventory, FileLayer, FileNumber, FileRequests};
use exact_store_web::{Options, WebDirectory};

const SHAPES: [(Shape, u64, Durability); 7] = [
    (Shape::Puts, 100, Durability::Strict),
    (Shape::Marks, 100, Durability::Strict),
    (Shape::Rows, 1, Durability::Strict),
    (Shape::Relaxed, 100, Durability::Relaxed),
    (Shape::Entries, 1_000, Durability::Relaxed),
    (Shape::Large, 4, Durability::Relaxed),
    (Shape::Churn, 100, Durability::Strict),
];

/// The runs the newest manifest on the files lists (LLP 1172.026.004.000 §6): the
/// count at byte 36 of the slot whose generation, at byte 16, is the greater.
fn listed(files: &mut impl FileLayer) -> usize {
    let slot = |file| {
        let mut slot = [0; 40];
        let whole = files.len(file).is_ok_and(|length| length >= 40);
        (whole && files.read(file, 0, &mut slot).is_ok()).then_some(slot)
    };
    let generation = |slot: &[u8; 40]| u64::from_le_bytes(slot[16..24].try_into().unwrap());
    let newest = [0, 1].into_iter().filter_map(slot).max_by_key(generation);
    newest.map_or(0, |slot| {
        u32::from_le_bytes(slot[36..40].try_into().unwrap()) as usize
    })
}

/// The distinct numbered files the store holds or asks for: those the pool holds that
/// the store has not handed back as finished, and those it asks for.
fn numbered(held: &[FileNumber], needed: &[FileNumber], finished: &[FileNumber]) -> usize {
    let kept = |file: &&FileNumber| **file > 1 && !finished.contains(file);
    let asked = needed.iter().filter(|file| !held.contains(file)).count();
    held.iter().filter(kept).count() + asked
}

#[derive(Debug, Default, PartialEq)]
struct Reading {
    /// The most numbered files the store held or asked for at once, the most runs the
    /// manifest listed and the most outputs of jobs that were unpublished at once.
    files: usize,
    listed: usize,
    outputs: usize,
    /// The replies and calls after which the list had no room for a freeze's run.
    full: u64,
    /// The commits answered busy, and the calls whose pool step was refused.
    busy: u64,
    steps: u64,
    calls: u64,
}

impl Reading {
    fn read(&mut self, store: &Session) {
        let (held, asks) = (store.pool.present(), &store.store);
        self.files = (self.files).max(numbered(&held, asks.needed(), asks.finished()));
        self.listed = self.listed.max(listed(&mut store.pool.clone()));
        self.outputs = (self.outputs).max(asks.needed().len().saturating_sub(2));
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
const STOP: &str = "the store refused its own manifest at a pool step";
const MORE: &str = "the store held or asked for more than twelve numbered files";
const LIST: &str = "the store's options refused the length of the list";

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
        if reading.files > FILES {
            return Err(MORE);
        }
        if reading.steps != 0 || reading.busy != 0 {
            return Err(FILE);
        }
    }
    Ok(())
}

/// The list keeps room for a freeze's run and the pool of twelve files a file for every
/// job (W10): in each shape, at each size, no reply and no call leaves the list with no
/// room, the store holds or asks for no more than twelve numbered files, no pool step
/// is refused and no commit is answered busy. These fills do not reach the twelve: the
/// check below does.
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
/// to back, where the list of six keeps it. A list of seven is no option of the store
/// (`seeded_asks_and_a_list_of_seven_are_refused_at_the_twelve`).
#[test]
#[ignore = "hourly: 2,000 values of 64 KiB over lists of five and six"]
fn hourly_seeded_list_of_five_is_refused() {
    let large = &SHAPES[5..6];
    assert_eq!(law(large, 64_000, 5), Err(ROOM));
    assert_eq!(law(large, 64_000, 6), Ok(()));
}

/// A host that is wrong in one way, at the boundary where the store's requests reach
/// the pool: the engine's own seeds are not reachable from this crate.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asks {
    Sound,
    /// The store asks for a third file ahead, the number after the two it names.
    ThirdAhead,
    /// A needed file is handed out before a finished one is taken back.
    HandsOutFirst,
}

/// The store's requests as a seeded host passes them to the pool.
struct Asked(Vec<FileNumber>, Vec<FileNumber>);

impl FileRequests for Asked {
    fn needed(&self) -> &[FileNumber] {
        &self.0
    }

    fn finished(&self) -> &[FileNumber] {
        &self.1
    }
}

/// What the tight fill reached: the most numbered files held or asked for and the
/// most runs listed; the readings of twelve files with six runs listed, a flush's and
/// a merge's outputs unpublished and two files asked for ahead; and the readings where
/// the pool had a file for what was asked only once a finished one was taken back.
#[derive(Debug, Default, PartialEq)]
struct Tight {
    files: usize,
    peak: u64,
    waits: u64,
    listed: usize,
}

/// A fill of 4,000 rows in strict batches of 25 with `calls` maintenance calls behind
/// each, a pool step after each accepted call, under bounds an eighth and less of the
/// defaults' (a slice of 8 KiB, a freeze at 16 KiB, a newest level of 64 KiB), so the
/// list fills and both jobs fly at a few thousand rows. Stops at the first count over
/// twelve and at the first pool step refused.
fn tight(asks: Asks, list: usize, calls: usize) -> Result<Tight, &'static str> {
    let rig = Rig::new(Files::default(), PIECE, pool::Seed::Sound);
    let options = Options {
        slice_bytes: 8 << 10,
        freeze_bytes: 16 << 10,
        level_bytes: 64 << 10,
        list_runs: list,
        ..Options::default()
    };
    let Ok(directory) = WebDirectory::with_options(rig.clone(), options) else {
        return Err(LIST);
    };
    let mut store = rig.open_in(&directory, 1).unwrap().store;
    let mut found = Tight::default();
    for from in (0..4_000).step_by(25) {
        let batch = batch(Shape::Puts, from, 25);
        for call in 0..=calls {
            let accepted = match call {
                0 => store.commit(&batch, Durability::Strict),
                _ => store.maintain().map(drop),
            };
            let held = rig.pool.present();
            let mut asked = Asked(store.needed().to_vec(), store.finished().to_vec());
            if let (Asks::ThirdAhead, Some(last)) = (asks, asked.0.iter().max().copied()) {
                asked.0.push(last + 1);
            }
            let listed = listed(&mut rig.pool.clone());
            found.listed = found.listed.max(listed);
            let files = numbered(&held, &asked.0, &asked.1);
            found.files = found.files.max(files);
            let two = store.needed().len() == 4;
            found.peak += u64::from(listed == 6 && two && files == FILES);
            let waiting = asked.0.iter().filter(|file| !held.contains(file)).count();
            found.waits += u64::from(held.len() - 2 + waiting > FILES && files <= FILES);
            if found.files > FILES {
                println!("{asks:?}, a list of {list}: {found:?}");
                return Err(MORE);
            }
            if asks == Asks::HandsOutFirst && waiting > 0 {
                asked.1.clear();
            }
            let claim = |_: &mut Asked| store.claim();
            match rig.pool.serve(accepted.is_ok(), &mut asked, 1, claim) {
                Err(Refusal::Busy) => {
                    println!("{asks:?}, a list of {list}: {found:?}");
                    return Err(FILE);
                }
                Err(refusal) => {
                    println!("{asks:?}, a list of {list}: {found:?}, {refusal:?}");
                    return Err(STOP);
                }
                Ok(_) => {}
            }
        }
    }
    println!("{asks:?}, a list of {list}, {calls} calls a commit: {found:?}");
    Ok(found)
}

/// The twelve are reached and not passed (W10): at four calls a commit the fill meets
/// six runs listed with a flush's and a merge's outputs unpublished and two files asked
/// for ahead, the store then holds or asks for twelve numbered files and at no reading
/// more, a needed file waits for a finished one's pool file, and no pool step is
/// refused.
#[test]
fn the_store_reaches_twelve_numbered_files_and_no_more() {
    let found = tight(Asks::Sound, 6, 4).unwrap();
    assert!(
        found.files == FILES && found.listed == 6 && found.peak >= 20 && found.waits >= 1,
        "{found:?}"
    );
}

/// A store that asks for a third file ahead is counted at thirteen files, and a host
/// that hands a needed file out before it takes a finished one back finds no pool file
/// free. A list of seven, which would ask for a thirteenth, is refused by the store's
/// options before a file is made, as the format reserves the count
/// (LLP 1172.026.004.000 §6).
#[test]
fn seeded_asks_and_a_list_of_seven_are_refused_at_the_twelve() {
    assert_eq!(tight(Asks::ThirdAhead, 6, 4).map(drop), Err(MORE));
    assert_eq!(tight(Asks::HandsOutFirst, 6, 4).map(drop), Err(FILE));
    assert_eq!(tight(Asks::Sound, 7, 4).map(drop), Err(LIST));
}
