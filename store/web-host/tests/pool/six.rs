//! The list of six runs under the worker's pace (LLP 1172.026.004 §5), on the pool of
//! twelve files (LLP 1172.026.004.000 §3). A fill is sent back to back in each shape of
//! the pace's checks and the worker makes the calls its debt owes behind each reply, as
//! `session.mjs` does. Counted at every reply and after every call: the numbered files
//! the store holds or asks for, the pool steps refused and the commits answered busy.
//! A second fill, under bounds scaled down, reaches the state the twelve are counted
//! for, and three seeds are refused there.
use super::pace::{batch, Session, Shape};
use super::rig::Rig;
use crate::debt::Seed;
use crate::pool::{self, FILES, PIECE};
use exact_store_api::{Bound, Durability, Range, Refusal, Store};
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

const FILE: &str = "the pool had no file to give";
const STOP: &str = "the store refused its own manifest at a pool step";
const MORE: &str = "the store held or asked for more than twelve numbered files";
const LIST: &str = "the store's options refused the length of the list";
const SHUT: &str = "a new worker did not open the files the fill left";
const LOST: &str = "a new worker read fewer rows than the fill put, or another value";

/// Each of `shapes` at `rows` over a list of `list` runs: the law's counts.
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
        if reading.files > FILES {
            return Err(MORE);
        }
        if reading.steps != 0 || reading.busy != 0 {
            return Err(FILE);
        }
    }
    Ok(())
}

/// The pool of twelve files has a file for every job of a list of six (W10): in each
/// shape, at each size, the store holds or asks for no more than twelve numbered files,
/// no pool step is refused and no commit is answered busy. These fills do not reach the
/// twelve: the check below does.
#[test]
fn the_pool_has_a_file_for_every_job_at_every_size() {
    law(&SHAPES, 1_000, 6).unwrap();
}

#[test]
#[ignore = "hourly: the list and the pool at 8,000 rows"]
fn hourly_the_pool_has_a_file_for_every_job_at_8_000_rows() {
    law(&SHAPES, 8_000, 6).unwrap();
}

#[test]
#[ignore = "hourly: the list and the pool at 64,000 and 512,000 rows"]
fn hourly_the_pool_has_a_file_for_every_job_at_every_size() {
    for rows in [64_000, 512_000] {
        law(&SHAPES, rows, 6).unwrap();
    }
}

/// A host that is wrong in one way, at the boundary where the store's requests reach
/// the pool, in the pool's own take-back or in what its caller sends again: the
/// engine's own seeds are not reachable from this crate.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asks {
    Sound,
    /// The store asks for a third file ahead, the number after the two it names.
    ThirdAhead,
    /// A needed file is handed out before a finished one is taken back.
    HandsOutFirst,
    /// A commit answered busy is not sent again.
    DropsBusy,
    /// The pool takes a finished file back by writing over its unit and leaves the
    /// bytes behind it (`pool::Seed::FreedByUnit`).
    FreesByUnit,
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
/// a merge's outputs unpublished and two files asked for ahead; the readings where
/// the pool had a file for what was asked only once a finished one was taken back;
/// the commits answered busy and sent again; and the rows a new worker read back.
#[derive(Debug, Default, PartialEq)]
struct Tight {
    files: usize,
    peak: u64,
    waits: u64,
    listed: usize,
    busy: u64,
    rows: u64,
}

/// A tight fill: its rows, the maintenance calls behind each commit, and the bytes of
/// records an open may be left to replay.
#[derive(Clone, Copy)]
struct Fill {
    rows: u64,
    calls: usize,
    replay: u64,
}

/// The fill that reaches the twelve. Under the default bound on what an open replays
/// no commit of it is answered busy.
const TWELVE: Fill = Fill {
    rows: 4_000,
    calls: 4,
    replay: 3 << 20,
};
/// The same fill where an open may replay three freezes of records, the defaults'
/// ratio: commits sent back to back meet that bound and are answered busy.
const BOUND: Fill = Fill {
    replay: 48 << 10,
    ..TWELVE
};

/// A fill in strict batches of 25 rows with `calls` maintenance calls behind each, a
/// pool step after each accepted call, under bounds an eighth and less of the
/// defaults' (a slice of 8 KiB, a freeze at 16 KiB, a newest level of 64 KiB), so the
/// list fills and both jobs fly at a few thousand rows. A commit answered busy is sent
/// again behind one more call, so every row is accepted. Stops at the first count over
/// twelve and at the first pool step refused. A new worker then opens the files a stop
/// leaves and reads the fill back.
fn tight(asks: Asks, list: usize, fill: Fill) -> Result<Tight, &'static str> {
    let seed = match asks {
        Asks::FreesByUnit => pool::Seed::FreedByUnit,
        _ => pool::Seed::Sound,
    };
    let rig = Rig::new(Files::default(), PIECE, seed);
    let options = Options {
        slice_bytes: 8 << 10,
        freeze_bytes: 16 << 10,
        level_bytes: 64 << 10,
        replay_bytes: fill.replay,
        list_runs: list,
        ..Options::default()
    };
    let Ok(directory) = WebDirectory::with_options(rig.clone(), options) else {
        return Err(LIST);
    };
    let mut store = rig.open_in(&directory, 1).unwrap().store;
    let mut found = Tight::default();
    for from in (0..fill.rows).step_by(25) {
        let batch = batch(Shape::Puts, from, 25);
        // The commit, then one call behind each busy answer and the commit again, and
        // then the calls behind it. `waits` is a busy commit waiting for that call.
        let (mut waits, mut behind) = (false, 0);
        while behind <= fill.calls {
            let commit = !waits && behind == 0;
            let accepted = match commit {
                true => store.commit(&batch, Durability::Strict),
                false => store.maintain().map(drop),
            };
            // A commit refused for anything else is not sent again, and neither is a
            // busy one by a caller that drops it, or past 4,096 busy answers: the read
            // misses its rows.
            let busy = commit && accepted == Err(Refusal::Busy);
            let again = busy && asks != Asks::DropsBusy && found.busy < 1 << 12;
            found.busy += u64::from(busy);
            (waits, behind) = (again, behind + usize::from(!again && !waits));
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
    drop(store);
    let read = read_back(&rig, options);
    found.rows = *read.as_ref().unwrap_or(&0);
    let calls = fill.calls;
    println!("{asks:?}, a list of {list}, {calls} calls a commit: {found:?}");
    match read {
        Ok(rows) if rows == fill.rows => Ok(found),
        Ok(_) => Err(LOST),
        Err(refusal) => {
            println!("the new worker's open or its range: {refusal:?}");
            Err(SHUT)
        }
    }
}

/// The rows of the fill a new worker reads, in order and each with its value, from
/// the files a stop leaves: what was flushed, and nothing that was not. Every commit
/// of the fill was strict, so that is every row.
fn read_back(rig: &Rig, options: Options) -> Result<u64, Refusal> {
    let stopped = rig.disk.crash().resolve("-").unwrap();
    let rig = Rig::new(Files::from_image(stopped), PIECE, pool::Seed::Sound);
    let directory = WebDirectory::with_options(rig.clone(), options).unwrap();
    let opened = rig.open_in(&directory, 2);
    let store = opened.map_err(|failure| failure.refusal)?.store;
    let (mut rows, all) = (0, Bound::Unbounded);
    let range = Range {
        lo: all,
        hi: all,
        limit: usize::MAX,
        reverse: false,
    };
    store.range(range, &mut |key, value| {
        let same = key == format!("{rows:040}").as_bytes() && value == [rows as u8; 300];
        rows += u64::from(same);
        same
    })?;
    Ok(rows)
}

/// The twelve are reached and not passed (W10): at four calls a commit the fill meets
/// six runs listed with a flush's and a merge's outputs unpublished and two files asked
/// for ahead, the store then holds or asks for twelve numbered files and at no reading
/// more, a needed file waits for a finished one's pool file, and no pool step is
/// refused. No commit of it is answered busy, and a new worker reads every row.
#[test]
fn the_store_reaches_twelve_numbered_files_and_no_more() {
    let found = tight(Asks::Sound, 6, TWELVE).unwrap();
    assert!(
        found.files == FILES && found.listed == 6 && found.peak >= 20 && found.waits >= 1,
        "{found:?}"
    );
    assert_eq!((found.busy, found.rows), (0, TWELVE.rows), "{found:?}");
}

/// A store that asks for a third file ahead is counted at thirteen files, and a host
/// that hands a needed file out before it takes a finished one back finds no pool file
/// free. A list of seven, which would ask for a thirteenth, is refused by the store's
/// options before a file is made, as the format reserves the count
/// (LLP 1172.026.004.000 §6).
#[test]
fn seeded_asks_and_a_list_of_seven_are_refused_at_the_twelve() {
    assert_eq!(tight(Asks::ThirdAhead, 6, TWELVE).map(drop), Err(MORE));
    assert_eq!(tight(Asks::HandsOutFirst, 6, TWELVE).map(drop), Err(FILE));
    assert_eq!(tight(Asks::Sound, 7, TWELVE).map(drop), Err(LIST));
}

/// Where the logs' bound answers commits busy, each is sent again behind a call and
/// lands: the twelve are reached and not passed with those calls counted, and a new
/// worker reads every row. Returns the commits answered busy.
fn busy_fill(rows: u64, twelve: bool) -> u64 {
    let found = tight(Asks::Sound, 6, Fill { rows, ..BOUND }).unwrap();
    assert!(found.files <= FILES && found.rows == rows, "{found:?}");
    assert!(
        !twelve || (found.files == FILES && found.listed == 6 && found.peak >= 20),
        "{found:?}"
    );
    found.busy
}

#[test]
fn a_commit_answered_busy_is_sent_again_and_a_new_worker_reads_the_fill() {
    assert!(busy_fill(2_000, true) >= 30);
}

#[test]
#[ignore = "hourly: the twelve files under commits answered busy, at 4,000 rows"]
fn hourly_the_twelve_are_reached_under_commits_answered_busy() {
    assert!(busy_fill(BOUND.rows, true) >= 200);
}

/// A caller that drops a commit answered busy leaves rows the new worker does not
/// read. A pool that frees a file by writing over its unit leaves the old bytes behind
/// the next file's: the handle that wrote it reads every row, and the new worker,
/// which reads each file's length from the file, refuses to open.
#[test]
fn seeded_dropped_commit_and_stale_file_are_refused_by_the_new_worker() {
    let half = Fill {
        rows: 2_000,
        ..BOUND
    };
    assert_eq!(tight(Asks::DropsBusy, 6, half).map(drop), Err(LOST));
    let small = Fill { rows: 500, ..BOUND };
    assert_eq!(tight(Asks::FreesByUnit, 6, small).map(drop), Err(SHUT));
}

/// What each place in the list is for, read on the fill above with eight calls behind
/// a commit: a flush that finds no place takes runs with it or waits for a merge, so
/// a shorter list is answered busy more often. Lists of four, five and six are
/// answered busy 152, 120 and 40 times, and each is read back whole by a new worker.
/// A list of five keeps the pool's law above, counted here at 8,000 rows, and holds
/// eleven files at the most.
#[test]
#[ignore = "hourly: the commits answered busy under lists of four, five and six"]
fn hourly_a_shorter_list_is_answered_busy_more_often() {
    let fill = Fill { calls: 8, ..BOUND };
    let [four, five, six] = [4, 5, 6].map(|list| tight(Asks::Sound, list, fill).unwrap());
    assert!(
        six.busy < five.busy && five.busy < four.busy,
        "{four:?}, {five:?}, {six:?}"
    );
    assert_eq!((five.files, six.files), (FILES - 1, FILES));
    law(&SHAPES, 8_000, 5).unwrap();
}
