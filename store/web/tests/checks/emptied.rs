//! LLP 1172.026.004 §5 and §7, check 6: a store whose put was refused as full can be emptied.
use super::full_schedule::view;
use super::*;
use exact_store_api::Operation;
use std::time::Instant;

mod long_reservation;

/// A volume that refuses to hold more than its capacity in file lengths, and reports an
/// allowance.
#[derive(Clone, Default)]
struct Tight {
    files: Rc<RefCell<BTreeMap<FileNumber, Vec<u8>>>>,
    capacity: Rc<Cell<u64>>,
    reported: Rc<Cell<u64>>,
    peak: Rc<Cell<u64>>,
    refused: Rc<Cell<u64>>,
    written: Rc<Cell<u64>>,
    /// The most runs the store listed when it was served, and the times it was served
    /// with a flush and a merge both in flight.
    runs: Rc<Cell<usize>>,
    both: Rc<Cell<u64>>,
}

impl Tight {
    /// Three empty files, as a host prepares them, and one figure for both limits.
    fn new(allowance: u64) -> Self {
        let volume = Self::default();
        volume.limit(allowance);
        volume
            .files
            .borrow_mut()
            .extend((0..3).map(|file| (file, Vec::new())));
        volume
    }

    fn limit(&self, allowance: u64) {
        self.capacity.set(allowance);
        self.reported.set(allowance);
    }

    fn used(&self) -> u64 {
        self.files
            .borrow()
            .values()
            .map(|file| file.len() as u64)
            .sum()
    }

    fn serve(&self, requests: &WebStore<Tight>) {
        self.runs.set(self.runs.get().max(requests.runs.len()));
        let both = requests.rewrite.is_some() && requests.merge.is_some();
        self.both.set(self.both.get() + u64::from(both));
        let mut files = self.files.borrow_mut();
        for file in requests.finished() {
            files.remove(file);
        }
        for &file in requests.needed() {
            files.entry(file).or_default();
        }
    }

    fn resize(&self, file: FileNumber, length: u64, exact: bool) -> Result<(), FileRefusal> {
        let used = self.used();
        let mut files = self.files.borrow_mut();
        let data = files.get_mut(&file).ok_or(FileRefusal::NotFound)?;
        let old = data.len() as u64;
        if length > old && used - old + length > self.capacity.get() {
            self.refused.set(self.refused.get() + 1);
            return Err(FileRefusal::NoSpace);
        }
        if exact || length > old {
            data.resize(length as usize, 0);
            self.peak.set(self.peak.get().max(used - old + length));
        }
        Ok(())
    }
}

impl FileInventory for Tight {
    fn present(&self) -> Vec<FileNumber> {
        self.files.borrow().keys().copied().collect()
    }
}

impl FileLayer for Tight {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        let files = self.files.borrow();
        files
            .get(&file)
            .map(|data| data.len() as u64)
            .ok_or(FileRefusal::NotFound)
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        let files = self.files.borrow();
        let data = files.get(&file).ok_or(FileRefusal::NotFound)?;
        let from = data
            .get(at as usize..)
            .and_then(|tail| tail.get(..out.len()));
        out.copy_from_slice(from.ok_or(FileRefusal::ShortRead)?);
        Ok(())
    }

    fn write(&mut self, file: FileNumber, at: u64, data: &[u8]) -> Result<(), FileRefusal> {
        self.resize(file, at + data.len() as u64, false)?;
        self.written.set(self.written.get() + data.len() as u64);
        let mut files = self.files.borrow_mut();
        files.get_mut(&file).unwrap()[at as usize..][..data.len()].copy_from_slice(data);
        Ok(())
    }

    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        self.resize(file, length, true)
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        self.len(file).map(drop)
    }
}

impl Host for Tight {
    type Files = Self;

    fn files(&self, _: &Path) -> Result<Self, Refusal> {
        Ok(self.clone())
    }

    fn claim_writer(&self, _: &mut Self, _: Epoch) -> Result<(), Refusal> {
        Ok(())
    }

    fn busy(&self, _: &Path) -> bool {
        false
    }

    fn allowance(&self, _: &Self) -> Option<u64> {
        Some(self.reported.get())
    }
}

fn key(row: u32) -> Vec<u8> {
    let mut key = row.to_be_bytes().to_vec();
    key.resize(40, 0);
    key
}

fn puts(rows: std::ops::Range<u32>, value: usize) -> Batch {
    Batch::new(rows.map(|row| Operation::Put(key(row), vec![41; value]))).unwrap()
}

/// Maintenance until it owes nothing, with the host serving files between slices.
fn settle(store: &mut WebStore<Tight>, volume: &Tight) -> Result<usize, Refusal> {
    let mut slices = 0;
    loop {
        volume.serve(store);
        slices += 1;
        if !store.maintain()? {
            volume.serve(store);
            return Ok(slices);
        }
    }
}

/// Rows of 40-byte keys, committed and deleted `batch` at a time.
#[derive(Clone, Copy, Debug)]
struct Shape {
    allowance: u64,
    batch: u32,
    value: usize,
    freeze_bytes: u64,
    /// The length at which a run leaves the newest level.
    level_bytes: u64,
    mode: Durability,
}

/// Where the law of LLP 1172.026.004 §5 broke.
#[derive(Debug, Eq, PartialEq)]
enum Stuck {
    /// The host refused a call, maintenance failed or a put stayed busy while the store filled.
    Fill,
    /// A delete that fits one unit was refused again after maintenance ran to idle.
    Delete,
    /// Maintenance returned a refusal after a delete.
    Maintenance,
    /// With every row deleted, a row the store held was refused again after maintenance.
    Put,
    /// The disk never held fewer bytes than when the store was full.
    Space,
}

#[derive(Debug)]
struct Emptied {
    rows: u32,
    run: u64,
    full: u64,
    deleted: u64,
    low: u64,
    peak: u64,
    rewrites: u64,
    written: u64,
    runs: usize,
    both: u64,
}

enum Tried {
    Took,
    Refused(Refusal),
    Stopped(Refusal),
}

/// A commit as the law lets a caller make it: once, and after a refusal for room once
/// more when maintenance has run to idle. `low` takes the least disk seen after maintenance.
fn attempt(
    store: &mut WebStore<Tight>,
    volume: &Tight,
    batch: &Batch,
    mode: Durability,
    low: &mut u64,
) -> Tried {
    match store.commit(batch, mode) {
        Ok(()) => return Tried::Took,
        Err(Refusal::Full | Refusal::Busy) => {}
        Err(error) => return Tried::Refused(error),
    }
    if let Err(error) = settle(store, volume) {
        return Tried::Stopped(error);
    }
    *low = (*low).min(store.space().unwrap().disk);
    match store.commit(batch, mode) {
        Ok(()) => Tried::Took,
        Err(error) => Tried::Refused(error),
    }
}

fn opened(shape: Shape, defect: Defect) -> (Tight, WebStore<Tight>) {
    let volume = Tight::new(shape.allowance);
    let mut directory = WebDirectory {
        defect,
        ..WebDirectory::new(volume.clone())
    };
    directory.options.freeze_bytes = shape.freeze_bytes;
    directory.options.level_bytes = shape.level_bytes;
    let store = directory.open(Path::new(""), 1).unwrap();
    (volume, store)
}

/// The law on one shape. Fills a store until a put is refused as full with maintenance
/// idle, deletes every row, and puts every row again. A batch of deletes refused after
/// maintenance is made again a row at a time, since the law promises a delete of one unit.
fn emptied(shape: Shape, defect: Defect) -> Result<Emptied, (Stuck, String)> {
    let Shape {
        allowance,
        batch,
        value,
        mode,
        ..
    } = shape;
    let (volume, mut store) = opened(shape, defect);
    let mut rows = 0;
    let mut low = u64::MAX;
    let stuck = |what: &str, error: Refusal| (Stuck::Fill, format!("{what}: {error}"));
    loop {
        match attempt(
            &mut store,
            &volume,
            &puts(rows..rows + batch, value),
            mode,
            &mut low,
        ) {
            Tried::Took => {}
            Tried::Refused(Refusal::Full) => break,
            Tried::Refused(error) => return Err(stuck("put", error)),
            Tried::Stopped(error) => return Err(stuck("maintenance", error)),
        }
        rows += batch;
        // The engine runs a few slices between requests.
        for _ in 0..8 {
            volume.serve(&store);
            if !store
                .maintain()
                .map_err(|error| stuck("maintenance", error))?
            {
                break;
            }
        }
        volume.serve(&store);
    }
    assert!(rows > 0, "{shape:?} admits no put");
    let full = store.space().unwrap().disk;
    let run = store.state.runs[0].map_or(0, |run| run.length);
    let (generation, written) = (store.state.generation, volume.written.get());
    let said = |store: &WebStore<Tight>, what: String| {
        let space = store.space().unwrap();
        format!(
            "{what}; {rows} rows filled, {} of {allowance} bytes on disk",
            space.disk
        )
    };
    low = u64::MAX;
    let delete = |rows: std::ops::Range<u32>| {
        Batch::new(rows.map(|row| Operation::Delete(key(row)))).unwrap()
    };
    for first in (0..rows).step_by(batch as usize) {
        let mut pending: Vec<_> = std::iter::once(first..first + batch).collect();
        while let Some(part) = pending.pop() {
            match attempt(&mut store, &volume, &delete(part.clone()), mode, &mut low) {
                Tried::Took => {}
                Tried::Refused(_) if part.len() > 1 => {
                    pending.extend(part.rev().map(|row| row..row + 1));
                    continue;
                }
                Tried::Refused(error) => {
                    let what = format!("delete of row {} ({error})", part.start);
                    return Err((Stuck::Delete, said(&store, what)));
                }
                Tried::Stopped(error) => {
                    let what = format!("maintenance for the delete of row {}", part.start);
                    assert_eq!(error, Refusal::Full);
                    return Err((Stuck::Maintenance, said(&store, what)));
                }
            }
            if let Err(error) = settle(&mut store, &volume) {
                assert_eq!(error, Refusal::Full);
                let what = format!("maintenance after the delete from row {}", part.start);
                return Err((Stuck::Maintenance, said(&store, what)));
            }
        }
    }
    let deleted = store.space().unwrap().disk;
    let rewrites = (store.state.generation - generation) / 2;
    let written = volume.written.get() - written;
    for first in (0..rows).step_by(batch as usize) {
        let again = puts(first..first + batch, value);
        match attempt(&mut store, &volume, &again, mode, &mut low) {
            Tried::Took => {}
            Tried::Refused(error) | Tried::Stopped(error) => {
                let what = format!("put of row {first} after every delete ({error})");
                return Err((Stuck::Put, said(&store, what)));
            }
        }
    }
    if low.min(deleted) >= full {
        let what = format!("{full} bytes when full, never fewer");
        return Err((Stuck::Space, said(&store, what)));
    }
    // The reservation covered every write: the host never had to refuse one.
    assert_eq!(volume.refused.get(), 0, "{shape:?}");
    assert!(volume.peak.get() <= allowance);
    Ok(Emptied {
        rows,
        run,
        full,
        deleted,
        low: low.min(deleted),
        peak: volume.peak.get(),
        rewrites,
        written,
        runs: volume.runs.get(),
        both: volume.both.get(),
    })
}

const fn shape(allowance: u64, batch: u32, value: usize, freeze_bytes: u64) -> Shape {
    Shape {
        allowance,
        batch,
        value,
        freeze_bytes,
        level_bytes: 8 << 20,
        mode: Durability::Strict,
    }
}

const fn relaxed(shape: Shape) -> Shape {
    Shape {
        mode: Durability::Relaxed,
        ..shape
    }
}

const FLOOR: u64 = 256 * 1024;
/// A run of about 1 MiB and one of about 16 MiB when full, in batches.
const ABOUT_1_MIB: Shape = shape(2_500_000, 100, 300, FLOOR);
const ABOUT_16_MIB: Shape = shape(32 << 20, 1_000, 300, FLOOR);

/// The shapes the law is checked on in every build. The least allowance that admits a
/// put is 16,384 bytes and the put's own rewrite, so a strict 300-byte row needs 17,306
/// in a new store, and 60 more in one that has been emptied and keeps its empty run.
const SHAPES: [Shape; 6] = [
    // With nothing owed by the byte thresholds, only pressure frees a deleted row.
    relaxed(shape(18_200, 1, 300, FLOOR)),
    shape(17_306 + 60, 1, 300, FLOOR),
    shape(24_000, 1, 300, FLOOR),
    // With a rewrite owed after any record.
    shape(24_000, 1, 300, 1),
    // Deletes of large rows stay under the record threshold.
    shape(2_500_000, 20, 3_000, FLOOR),
    ABOUT_1_MIB,
];
const LARGE: [Shape; 3] = [
    // One-row strict commits pad every record to a unit: 30 rewrites of a 1.2 MB run.
    shape(2_500_000, 1, 300, FLOOR),
    ABOUT_16_MIB,
    shape(32 << 20, 100, 3_000, FLOOR),
];

/// The cost law (LLP 1177.010 W10) for emptying a full store of `rows` rows. A commit
/// refused for room causes at most one rewrite, so a delete does. Where each strict
/// commit deletes one row of s put bytes, a rewrite that has dropped j rows leaves
/// 2 j s bytes of room, the run's and its reserved rewrite's, and each delete takes one
/// unit of it: the rows deleted grow by the factor 1 + 2 s / 4,096 from one rewrite to
/// the next, after at most 4,096 / 2 s rewrites that each free less than a unit.
fn rewrite_bound(shape: Shape, rows: u32) -> u64 {
    let commits = u64::from(rows / shape.batch) * u64::from(shape.batch.min(2));
    if shape.batch > 1 || shape.mode != Durability::Strict || shape.freeze_bytes != FLOOR {
        // A refused batch is made again a row at a time.
        return commits.max(u64::from(rows));
    }
    let freed = 2.0 * (46 + shape.value) as f64 / 4_096.0;
    (1.0 / freed).ceil() as u64 + (f64::from(rows).ln() / freed.ln_1p()).ceil() as u64
}

fn the_law_holds(shapes: &[Shape]) {
    let mut broken = 0;
    for &shape in shapes {
        let start = Instant::now();
        let emptied = match emptied(shape, Defect::None) {
            Ok(emptied) => emptied,
            Err((stuck, sequence)) => {
                println!("the law broke ({stuck:?}), {shape:?}: {sequence}");
                broken += 1;
                continue;
            }
        };
        let Emptied {
            rows,
            run,
            full,
            deleted,
            low,
            peak,
            rewrites,
            written,
            ..
        } = emptied;
        println!(
            "emptied: allowance {} B, {:?} batches of {} rows of {} B, floor {}: {rows} rows, run {run} B, {full} B when full, {deleted} B with every row deleted, least {low} B, peak {peak} B, {rewrites} rewrites and {written} B written while deleting, {:?}",
            shape.allowance,
            shape.mode,
            shape.batch,
            shape.value,
            shape.freeze_bytes,
            start.elapsed()
        );
        assert!(
            rewrites <= rewrite_bound(shape, rows),
            "{rewrites} rewrites"
        );
    }
    assert_eq!(broken, 0, "shapes on which the law broke");
}

#[test]
fn a_full_store_is_emptied_by_deletes_and_maintenance() {
    the_law_holds(&SHAPES);
}

#[test]
#[ignore = "runs of 16 MiB, and thirty rewrites of 1.2 MB"]
fn hourly_a_full_store_with_a_large_run_is_emptied() {
    the_law_holds(&LARGE);
}

/// A put that reserves its log record and nothing for the rewrite: the rewrite the put
/// owes has no room.
#[test]
fn seeded_put_that_reserves_nothing_for_the_rewrite_fills_the_disk() {
    let (stuck, sequence) = emptied(ABOUT_1_MIB, Defect::LogOnlyPut).unwrap_err();
    assert_eq!(stuck, Stuck::Fill);
    assert_eq!(sequence, format!("maintenance: {}", Refusal::Full));
    println!("{sequence}");
}

/// Pressure that owes nothing: the put is answered busy, maintenance is idle, and the
/// put is busy again.
#[test]
fn seeded_pressure_that_owes_no_rewrite_leaves_a_put_busy() {
    let (stuck, sequence) = emptied(SHAPES[2], Defect::NoPressure).unwrap_err();
    assert_eq!(stuck, Stuck::Fill);
    assert_eq!(sequence, format!("put: {}", Refusal::Busy));
    println!("{sequence}");
}

/// Pressure after every delete: each of 280 deletes rewrites the run, against a bound of
/// 42 rewrites. The sound store's count at 10 rows is in the law's check, and at 3,491 hourly.
#[test]
fn seeded_rewrite_for_every_delete_is_over_the_bound() {
    let shape = shape(200_000, 1, 300, FLOOR);
    let sound = emptied(shape, Defect::None).unwrap();
    let eager = emptied(shape, Defect::EagerPressure).unwrap();
    let bound = rewrite_bound(shape, sound.rows);
    assert!(sound.rewrites <= bound && eager.rewrites > bound);
    println!(
        "{} rows: {} rewrites, the seeded store {}, bound {bound}",
        sound.rows, sound.rewrites, eager.rewrites
    );
}

const NO_UNIT: &str = "a store that had just accepted a put refused a delete of one unit";

/// A put leaves a unit: with no maintenance since the last put it accepted, a store
/// accepts a strict delete whose record is 4,096 bytes. Small relaxed rows fill the
/// allowance to within less than that record.
fn first_delete(allowance: u64, defect: Defect) -> Result<u32, &'static str> {
    let (volume, mut store) = opened(relaxed(shape(allowance, 1, 1, FLOOR)), defect);
    let mut rows = 0;
    while store.commit(&puts(rows..rows + 1, 1), Durability::Relaxed) == Ok(()) {
        rows += 1;
    }
    assert!(rows > 0, "{allowance} admits no put");
    let deletes = (0..88).map(key).chain([vec![9; 10]]).map(Operation::Delete);
    let unit = Batch::new(deletes).unwrap();
    let at = store.log.end;
    assert_eq!(log::framed_length(at - at % 4_096, 4_096), 4_096);
    if store.commit(&unit, Durability::Strict) != Ok(()) {
        return Err(NO_UNIT);
    }
    assert_eq!(
        store.log.record_bytes % 4_096,
        (u64::from(rows) * 79) % 4_096
    );
    assert_eq!(volume.refused.get(), 0);
    Ok(rows)
}

#[test]
fn a_put_leaves_a_unit_for_the_first_delete() {
    for allowance in [17_306, 24_000, 200_000] {
        let rows = first_delete(allowance, Defect::None).unwrap();
        println!("a unit left: allowance {allowance} B, {rows} relaxed rows");
    }
}

#[test]
fn seeded_put_that_leaves_no_unit_and_delete_that_takes_two() {
    for defect in [Defect::NoUnit, Defect::DeleteReservation] {
        for allowance in [17_306, 24_000, 200_000] {
            assert_eq!(first_delete(allowance, defect), Err(NO_UNIT));
        }
    }
    println!("{NO_UNIT}");
}

const NOT_OWED: &str = "a rewrite without room did not stay owed";
const BEGAN: &str = "a rewrite began without room";
const NOT_RECOVERED: &str = "the store did not recover when the allowance was raised";

/// A host lowers its allowance under a full store. The store learns of it when its own
/// figure refuses a commit. The rewrite that refusal makes owed has no room: it stays
/// owed, no file changes and the handle is not stopped. Raised again, the rewrite runs.
fn lowered(defect: Defect) -> Result<(), &'static str> {
    let allowance = 24_000;
    let (volume, mut store) = opened(shape(allowance, 1, 300, FLOOR), defect);
    let mut rows = 0;
    while store.commit(&puts(rows..rows + 1, 300), Durability::Strict) == Ok(()) {
        rows += 1;
    }
    // Two rows in a log of three units. A delete alone needs 12,728 bytes, and the
    // rewrite of this store after one more unit of log needs 21,604.
    assert_eq!((rows, store.log.end), (2, 3 * 4_096));
    volume.reported.set(16_000);
    let delete = |row| Batch::new([Operation::Delete(key(row))]).unwrap();
    let mut row = 0;
    while store.commit(&delete(row), Durability::Strict) == Ok(()) {
        row += 1;
    }
    assert!(row < rows, "every delete fit");
    // From here the disk holds no more either.
    volume.capacity.set(volume.used());
    volume.serve(&store);
    let before = volume.files.borrow().clone();
    for _ in 0..3 {
        volume.serve(&store);
        let owed = store.maintain();
        if volume.refused.get() != 0 || *volume.files.borrow() != before {
            return Err(BEGAN);
        }
        let again = store.commit(&delete(row), Durability::Strict);
        if owed != Err(Refusal::Full) || again != Err(Refusal::Busy) {
            return Err(NOT_OWED);
        }
    }
    assert_eq!(view(&store).unwrap().len() as u32, rows - row);
    volume.limit(allowance);
    if settle(&mut store, &volume).is_err()
        || store.commit(&delete(row), Durability::Strict) != Ok(())
    {
        return Err(NOT_RECOVERED);
    }
    assert_eq!(volume.refused.get(), 0);
    assert_eq!(view(&store).unwrap().len() as u32, rows - row - 1);
    Ok(())
}

#[test]
fn a_rewrite_without_room_stays_owed_until_the_allowance_is_raised() {
    assert_eq!(lowered(Defect::None), Ok(()));
}

#[test]
fn seeded_rewrite_that_freezes_without_room() {
    assert_eq!(lowered(Defect::FreezeWithoutRoom), Err(BEGAN));
    println!("{BEGAN}");
}

/// What a put, a delete and a rewrite reserve on a settled store, against the text's
/// figures (LLP 1172.026.004 §5), at three sizes.
#[test]
fn a_put_a_delete_and_a_rewrite_reserve_the_texts_figures() {
    for rows in [0u32, 3_000, 24_000] {
        let volume = Tight::new(1 << 40);
        let options = by_extent(Options::default());
        let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
        let mut store = directory.open(Path::new(""), 1).unwrap();
        for first in (0..rows).step_by(1_000) {
            let batch = puts(first..first + 1_000, 300);
            store.commit(&batch, Durability::Relaxed).unwrap();
        }
        store.pressed = rows > 0;
        settle(&mut store, &volume).unwrap();
        // A new handle counts no file the host has since removed.
        drop(store);
        let store = directory.open(Path::new(""), 1).unwrap();
        let run = store.state.runs[0].map_or(0, |run| run.length);
        let data = store.runs.first().map_or(0, |run| run.data_bytes());
        assert!(data >= u64::from(rows) * 346 && data <= u64::from(rows) * 348);
        // A store with no row has no key to bound an index entry by.
        let held = if rows == 0 { 0 } else { 40 };
        let bound = |data: u64, key| {
            let blocks = 2 * (data / 4_092) + 2;
            data + 4 * blocks + index(blocks, key) + 56
        };
        assert_eq!(store.log.end, 4_096);
        // A strict record of one row ends at 8,192, and a unit after it at 12,288.
        let put = store.charge(8_192, 346, 40, true);
        let delete = store.charge(8_192, 0, 0, false);
        let rewrite = store.charge(4_096, 0, 0, false)[0];
        let fixed = 2 * 184 + 4_096;
        assert_eq!(
            put,
            [
                fixed + 12_288 + run + bound(data + 346, 40),
                fixed + 2 * 4_096 + 2 * bound(data + 346, 40)
            ]
        );
        assert_eq!(
            delete,
            [
                fixed + 8_192 + run + bound(data, held),
                fixed + 2 * 4_096 + 2 * bound(data, held)
            ]
        );
        assert_eq!(rewrite, fixed + 4_096 + run + bound(data, held));
        println!(
            "reserved with a run of {run} B: a strict put of one 346 B row {} B, a strict delete of one row {} B, a rewrite {rewrite} B",
            put[0].max(put[1]),
            delete[0].max(delete[1]),
        );
    }
}

/// A seeded generator for the walk (splitmix64).
struct Walk(u64);

impl Walk {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % limit
    }
}

#[derive(Debug, Default)]
struct Walked {
    puts: u32,
    refused: u32,
    deletes: u32,
    after_maintenance: u32,
    slices: u32,
    rewrites: u64,
    held: usize,
    ended: u64,
    /// The most runs listed, and the calls made with both jobs in flight.
    runs: usize,
    both: u32,
}

/// A delete of at most 80 rows under 40-byte keys, a record of at most 3,712 bytes: it is
/// accepted, at once or after one run of maintenance to idle.
fn unit_delete(
    store: &mut WebStore<Tight>,
    volume: &Tight,
    rows: &[u32],
    mode: Durability,
    walked: &mut Walked,
) -> Result<(), String> {
    let batch = Batch::new(rows.iter().map(|&row| Operation::Delete(key(row)))).unwrap();
    match store.commit(&batch, mode) {
        Ok(()) => {
            walked.deletes += 1;
            return Ok(());
        }
        Err(Refusal::Busy | Refusal::Full) => {}
        Err(error) => return Err(format!("delete: {error}")),
    }
    settle(store, volume).map_err(|error| format!("maintenance for a delete: {error}"))?;
    store
        .commit(&batch, mode)
        .map_err(|error| format!("a delete of one unit after maintenance: {error}"))?;
    walked.after_maintenance += 1;
    Ok(())
}

/// The largest value a new store under this allowance takes in one strict put.
fn largest_put(allowance: u64) -> usize {
    let fits = |value: usize| {
        let (_, mut store) = opened(shape(allowance, 1, 0, FLOOR), Defect::None);
        let put = Batch::new([Operation::Put(key(0), vec![7; value])]).unwrap();
        store.commit(&put, Durability::Strict).is_ok()
    };
    let (mut least, mut most) = (0, exact_store_api::MAX_BATCH_BYTES - 6 - 40);
    assert!(fits(least), "{allowance} admits no put");
    if fits(most) {
        return most;
    }
    while most - least > 1 {
        let middle = (least + most) / 2;
        if fits(middle) {
            least = middle;
        } else {
            most = middle;
        }
    }
    least
}

/// The law on a generated history: puts and deletes of single rows and batches, strict
/// and relaxed, over a pool of keys sized to overwrite, with maintenance slices at random
/// points. Every delete is of one unit and is accepted after at most one run of
/// maintenance, maintenance never returns a refusal, and the host never refuses a write.
/// Then every row is deleted and maintenance runs to idle. A put is accepted. The largest
/// put a new store takes is then made under fresh keys until one is answered busy, and
/// after that refusal's maintenance the disk holds the emptied store's 4,412 bytes and
/// a run of those puts, with nothing of the history.
fn walk(allowance: u64, seed: u64, steps: u32, defect: Defect) -> Result<Walked, String> {
    walk_at(
        allowance,
        seed,
        steps,
        defect,
        Options::default().level_bytes,
    )
}

/// The walk with the newest level's target at `level`, so that an allowance far under
/// the default target holds a list of levels and both jobs.
fn walk_at(
    allowance: u64,
    seed: u64,
    steps: u32,
    defect: Defect,
    level: u64,
) -> Result<Walked, String> {
    let (volume, mut store) = opened(shape(allowance, 1, 0, FLOOR), defect);
    store.options.level_bytes = level;
    let mut model = BTreeMap::<u32, usize>::new();
    let mut walk = Walk(seed);
    let mut walked = Walked::default();
    // An allowance has some 16,500 bytes that hold no row. Some thirty of the largest
    // batches fill the rest, a delete is of at most as many rows as a put, and the keys
    // number four times what the rest holds.
    let rest = allowance - 16_500;
    let value = (rest / 16).clamp(1, 3_000);
    let most = (rest / 30 / (value + 46)).clamp(1, 400);
    let pool = 4 * rest / (value + 46) + 8;
    let generation = store.state.generation;
    for step in 0..steps {
        let said =
            |what: String| format!("allowance {allowance}, seed {seed}, step {step}: {what}");
        let mode = [Durability::Strict, Durability::Relaxed][walk.below(2) as usize];
        match walk.below(10) {
            0..=4 => {
                let count = 1 + walk.below(4).min(1) * walk.below(most);
                let first = walk.below(pool) as u32;
                let value = (value / 2 + walk.below(value / 2 + 1)) as usize;
                let rows = first..first + count as u32;
                match store.commit(&puts(rows.clone(), value), mode) {
                    Ok(()) => {
                        model.extend(rows.map(|row| (row, value)));
                        walked.puts += 1;
                    }
                    Err(Refusal::Full | Refusal::Busy) => walked.refused += 1,
                    Err(error) => return Err(said(format!("put: {error}"))),
                }
            }
            5..=7 => {
                let from = walk.below(pool) as u32;
                let count = 1 + (walk.below(4).min(1) * walk.below(most.min(80))) as usize;
                let rows: Vec<u32> = model.range(from..).take(count).map(|row| *row.0).collect();
                if !rows.is_empty() {
                    unit_delete(&mut store, &volume, &rows, mode, &mut walked).map_err(said)?;
                }
                for row in rows {
                    model.remove(&row);
                }
            }
            _ => {
                for _ in 0..=walk.below(8) {
                    volume.serve(&store);
                    walked.slices += 1;
                    walked.runs = walked.runs.max(store.runs.len());
                    if store.rewrite.is_some() && store.merge.is_some() {
                        walked.both += 1;
                        // The merge's output is counted beside the flush's. A merge of
                        // every run holds nothing beyond the standing reservation.
                        let both = store.charge(store.log.end, 0, 0, false)[0];
                        let merge = store.merge.take();
                        let one = store.charge(store.log.end, 0, 0, false)[0];
                        let reserve = merge.as_ref().map_or(0, |merge| merge.reserve);
                        store.merge = merge;
                        if both - one != reserve {
                            return Err(said(ONE_JOB.into()));
                        }
                    }
                    match store.maintain() {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(error) => return Err(said(format!("maintenance: {error}"))),
                    }
                }
                volume.serve(&store);
            }
        }
    }
    let said = |what: String| format!("allowance {allowance}, seed {seed}, at the end: {what}");
    let found = view(&store).unwrap();
    let lengths = found.values().map(Vec::len);
    assert!(found.keys().cloned().eq(model.keys().map(|&row| key(row))));
    assert!(lengths.eq(model.values().copied()), "values differ");
    walked.held = model.len();
    let all: Vec<u32> = model.into_keys().collect();
    for rows in all.chunks(80) {
        unit_delete(&mut store, &volume, rows, Durability::Strict, &mut walked).map_err(said)?;
    }
    settle(&mut store, &volume).map_err(|error| said(format!("maintenance: {error}")))?;
    assert!(view(&store).unwrap().is_empty());
    let mut low = u64::MAX;
    match attempt(
        &mut store,
        &volume,
        &puts(0..1, 300),
        Durability::Strict,
        &mut low,
    ) {
        Tried::Took => {}
        Tried::Refused(error) | Tried::Stopped(error) => {
            return Err(said(format!("a put with every row deleted: {error}")))
        }
    }
    unit_delete(&mut store, &volume, &[0], Durability::Strict, &mut walked).map_err(said)?;
    // An emptied store's run of 60 bytes stands in the room of a new store's largest put.
    let value = largest_put(allowance) - 64;
    let mut live = 0;
    for row in 0.. {
        let large = Batch::new([Operation::Put(key(u32::MAX - row), vec![7; value])]).unwrap();
        let mut taken = store.commit(&large, Durability::Strict);
        // A put above what an open may replay waits for the logs to empty: busy with no
        // rewrite made owed is that bound's answer and not the allowance's.
        for _ in 0..3 {
            if taken != Err(Refusal::Busy) || store.pressed {
                break;
            }
            settle(&mut store, &volume).map_err(|error| said(format!("{error}")))?;
            taken = store.commit(&large, Durability::Strict);
        }
        match taken {
            Ok(()) => live += value as u64 + 46,
            Err(Refusal::Busy) => {
                settle(&mut store, &volume).map_err(|error| said(format!("{error}")))?;
                walked.ended = store.space().unwrap().disk;
                let run = if live == 0 {
                    0
                } else {
                    live + (live / 2_046 + 2) * 74
                };
                if walked.ended > 4_524 + run {
                    let what = format!("{} bytes around {live} bytes of rows", walked.ended);
                    return Err(said(what));
                }
                let again = store.commit(&large, Durability::Strict);
                if live == 0 && again != Ok(()) {
                    return Err(said("an emptied store refused a new store's put".into()));
                }
                break;
            }
            Err(error) => return Err(said(format!("the largest put: {error}"))),
        }
    }
    walked.rewrites = (store.state.generation - generation) / 2;
    if volume.refused.get() != 0 || volume.peak.get() > allowance {
        return Err(format!("allowance {allowance}, seed {seed}: {HOST}"));
    }
    Ok(walked)
}

/// Ten allowances from the least that holds a strict 300-byte row in an emptied store to
/// 32 MiB. Below 17,306 bytes no such row is admitted at all.
const ALLOWANCES: [u64; 10] = [
    17_366,
    20_000,
    24_000,
    48_000,
    131_072,
    500_000,
    1 << 20,
    2_500_000,
    8 << 20,
    32 << 20,
];

fn walks(allowances: &[u64], seeds: u64, steps: u32) {
    let mut total = Walked::default();
    for &allowance in allowances {
        let start = Instant::now();
        for seed in 0..seeds {
            let walked = walk(allowance, seed, steps, Defect::None).unwrap();
            // The generator feeds the law only with what the store accepts, and only
            // where its puts fill the allowance. The least allowance holds a few rows
            // and refuses most puts, so the floor is one accepted step in forty.
            let deletes = walked.deletes + walked.after_maintenance;
            assert!(
                walked.puts >= steps / 40 && deletes >= steps / 40 && walked.refused > 0,
                "{allowance}, {seed}: {walked:?}"
            );
            total.puts += walked.puts;
            total.refused += walked.refused;
            total.deletes += walked.deletes;
            total.after_maintenance += walked.after_maintenance;
            total.slices += walked.slices;
            total.rewrites += walked.rewrites;
            total.held += walked.held;
            total.ended = total.ended.max(walked.ended);
        }
        println!("walked: allowance {allowance} B, {seeds} seeds of {steps} steps, so far {total:?}, {:?}", start.elapsed());
    }
    let walks = allowances.len() as u32 * seeds as u32;
    assert!(
        total.after_maintenance >= walks && total.held > 0,
        "{total:?}"
    );
}

#[test]
fn a_generated_history_ends_emptied_and_takes_a_put() {
    walks(&ALLOWANCES[..7], 3, 240);
}

#[test]
#[ignore = "walks under 2.5 MB, 8 MiB and 32 MiB, and more seeds under each allowance"]
fn hourly_generated_histories_end_emptied() {
    walks(&ALLOWANCES, 12, 400);
}

/// The walk refuses pressure that owes nothing and a put that reserves no rewrite.
#[test]
fn seeded_stores_are_refused_by_the_walk() {
    for (defect, reason) in [
        (Defect::NoPressure, ": store is busy; retry"),
        (
            Defect::LogOnlyPut,
            ": store is full; make space before retrying",
        ),
    ] {
        let found = (0..3).find_map(|seed| walk(24_000, seed, 240, defect).err());
        let found = found.expect("a seeded store walked");
        assert!(found.ends_with(reason), "{found}");
        println!("{found}");
    }
}

const ONE_JOB: &str = "the reservation does not count both jobs' outputs";
const HOST: &str = "the host refused a write or held more than the allowance";

/// With the newest level's target at a sixty-fourth of the allowance a walk holds a
/// list of levels, and a flush runs ahead of a merge between them.
#[test]
#[ignore = "hourly: nine generated histories with levels"]
fn a_generated_history_with_levels_ends_emptied_and_takes_a_put() {
    let mut most = [0; 2];
    for allowance in [500_000, 1 << 20, 2_500_000] {
        for seed in 0..3 {
            let walked = walk_at(allowance, seed, 400, Defect::None, allowance / 64).unwrap();
            most = [most[0].max(walked.runs), most[1] + walked.both as usize];
            println!("levels: allowance {allowance}, seed {seed}: {walked:?}");
        }
    }
    assert!(
        most[0] >= 3 && most[1] > 0,
        "the walks held {most:?} runs and calls of both jobs"
    );
}

const NOT_THE_TEXT: &str = "the reservation is not the figure the text states";

/// LLP 1172.026.004 §5's worst case: an old run, a log at the extent bound and one batch
/// of the largest size crossing it. Returns the reservation, the peak on disk through the
/// rewrite that follows, and the text's bound on disk use.
fn worst_case(backpressure: u64, defect: Defect) -> Result<(u64, u64, u64), &'static str> {
    use exact_store_api::MAX_BATCH_BYTES;
    const MIB_OF_ROWS: u32 = 3_000;
    let dir = Path::new("");
    let volume = Tight::new(u64::MAX / 4);
    let options = by_extent(Options {
        backpressure_bytes: backpressure,
        freeze_bytes: FLOOR,
        freeze_extent: backpressure / 4,
        ..Options::default()
    });
    let directory = WebDirectory {
        defect,
        ..WebDirectory::with_options(volume.clone(), options).unwrap()
    };
    let mut store = directory.open(dir, 1).unwrap();
    store
        .commit(&puts(0..MIB_OF_ROWS, 300), Durability::Strict)
        .unwrap();
    settle(&mut store, &volume).unwrap();
    let old = store.state.runs[0].unwrap().length;
    // The host calls no maintenance while commits take the log to the bound.
    let mut next = MIB_OF_ROWS;
    while store.uncompacted() + (2 << 20) <= backpressure {
        let batch = puts(next..next + MIB_OF_ROWS, 300);
        store.commit(&batch, Durability::Strict).unwrap();
        next += MIB_OF_ROWS;
    }
    // The store reads the allowance at open and asks again only when that figure refuses.
    drop(store);
    volume.reported.set(1);
    let mut store = directory.open(dir, 1).unwrap();
    let value = vec![7; MAX_BATCH_BYTES - 6 - 40];
    let crossing = Batch::new([Operation::Put(key(next), value)]).unwrap();

    // The figure, from the text: both manifests and a replacement that holds every put
    // with an index entry for each block at the longest key, beside the larger of two
    // sums. Now: the next log's first unit, the log through this record and its padding,
    // and the old run.
    let run = store.runs.first().unwrap();
    let data = run.data_bytes() + store.rows.put_bytes + MAX_BATCH_BYTES as u64;
    let blocks = 2 * (data / 4_092) + 2;
    let replacement = data + 4 * blocks + index(blocks, 40) + 56;
    let record = log::RECORD_OVERHEAD + MAX_BATCH_BYTES;
    let end = boundary(store.log.end + log::framed_length(store.log.end, record) as u64).unwrap();
    // Now, one more unit of log follows the record. Later, the replacement stands beside
    // a log of two units, the next log's first unit and its own rewrite. The index bound
    // of two blocks for each 4,092 bytes makes the later figure the larger here.
    let now = 4_096 + end + 4_096 + old;
    let later = 3 * 4_096 + replacement;
    assert!(later > now);
    let figure = 2 * 184 + replacement + later;

    volume.reported.set(figure - 1);
    let before = volume.used();
    // The batch would fit a store holding nothing else, so the refusal is busy.
    if store.commit(&crossing, Durability::Strict) != Err(Refusal::Busy) || volume.used() != before
    {
        return Err(NOT_THE_TEXT);
    }
    volume.limit(figure);
    if store.commit(&crossing, Durability::Strict) != Ok(()) {
        return Err(NOT_THE_TEXT);
    }
    assert!(
        store.uncompacted() > backpressure,
        "the batch did not cross"
    );
    volume.peak.set(0);
    settle(&mut store, &volume).expect("the reserved rewrite ran out of room");
    assert_eq!(volume.refused.get(), 0);
    let new = store.state.runs[0].unwrap().length;
    let text = old + new + 2 * 184 + 2 * 4_096 + backpressure + (4 << 20) + (24 << 10);
    Ok((figure, volume.peak.get(), text))
}

fn worst_case_holds(backpressure: u64) {
    let start = Instant::now();
    let (figure, peak, text) = worst_case(backpressure, Defect::None).unwrap();
    assert!(
        peak <= figure && peak <= text,
        "{peak} of {figure} and {text}"
    );
    println!(
        "worst case at a {backpressure} B bound: reserved {figure} B, peak {peak} B, the text's bound {text} B, {:?}",
        start.elapsed()
    );
}

#[test]
fn the_reservation_is_the_texts_figure_and_covers_the_worst_rewrite() {
    worst_case_holds(exact_store_api::MAX_BATCH_BYTES as u64 + 1);
}

#[test]
#[ignore = "a 64 MiB log and the rewrite of it"]
fn hourly_the_reservation_covers_the_worst_rewrite_at_the_default_bound() {
    worst_case_holds(Options::default().backpressure_bytes);
}

#[test]
fn seeded_reservation_at_the_interface_key_limit() {
    let bound = exact_store_api::MAX_BATCH_BYTES as u64 + 1;
    assert_eq!(
        worst_case(bound, Defect::WideReservation),
        Err(NOT_THE_TEXT)
    );
}

/// The text's bound on a run's index (LLP 1172.026.004 §5), written apart from the store's:
/// a leaf entry of 14 bytes and the key for each block, then for each level of more than
/// one page a checksum and an entry of 18 bytes and the key for each page, at the fewest
/// entries a page of that key holds, and the root's checksum.
fn index(blocks: u64, key: u64) -> u64 {
    let mut bytes = blocks * (30 + key);
    let mut pages = blocks.div_ceil(4_092 / (30 + key));
    while pages > 1 {
        bytes += pages * (4 + 18 + key);
        pages = pages.div_ceil(4_092 / (18 + key));
    }
    bytes + 4
}

/// A shape under a list of levels: the newest level's target at a sixty-fourth of the
/// allowance, and a freeze owed at `freeze_bytes` of records.
const fn leveled(shape: Shape, freeze_bytes: u64) -> Shape {
    Shape {
        level_bytes: shape.allowance / 64,
        freeze_bytes,
        ..shape
    }
}

/// The six shapes with their freeze's bound at a quarter of the level target, or after
/// any record where the shape's own is. Beside each: the most runs its store lists, and
/// whether a flush and a merge are ever in flight together. A store of one row lists one
/// run, and one of two rows has no merge behind its flush.
const LEVELED: [(Shape, usize, bool); 6] = [
    (leveled(SHAPES[0], 71), 2, false),
    (leveled(SHAPES[1], 67), 1, false),
    (leveled(SHAPES[2], 93), 6, true),
    (leveled(SHAPES[3], 1), 6, true),
    (leveled(SHAPES[4], 9_765), 6, true),
    (leveled(SHAPES[5], 9_765), 6, true),
];
/// The three large shapes. One-row commits freeze after any record. Batches larger than
/// the eight slices between commits keep a flush in flight, and a merge starts only when
/// none is, so those two stores list six runs and never have both jobs at once.
const LEVELED_LARGE: [(Shape, usize, bool); 3] = [
    (leveled(LARGE[0], 1), 6, true),
    (leveled(LARGE[1], 131_072), 6, false),
    (leveled(LARGE[2], 131_072), 6, false),
];

/// "A full store can be emptied" over a list of levels: every clause of the law on each
/// shape, with the count of runs and of both jobs that shows the list was there.
fn the_law_holds_with_levels(shapes: &[(Shape, usize, bool)]) {
    for &(shape, runs, both) in shapes {
        let start = Instant::now();
        let emptied = emptied(shape, Defect::None)
            .unwrap_or_else(|(stuck, said)| panic!("the law broke ({stuck:?}), {shape:?}: {said}"));
        println!(
            "emptied with levels: allowance {} B, {:?} batches of {} rows of {} B, freeze {} B, level {} B: {} rows, at most {} runs, {} calls with both jobs, {} B when full, {} B with every row deleted, {} publications and {} B written while deleting, {:?}",
            shape.allowance, shape.mode, shape.batch, shape.value, shape.freeze_bytes, shape.level_bytes,
            emptied.rows, emptied.runs, emptied.both, emptied.full, emptied.deleted, emptied.rewrites, emptied.written, start.elapsed()
        );
        assert_eq!((emptied.runs, emptied.both > 0), (runs, both), "{shape:?}");
    }
}

#[test]
fn a_full_store_with_levels_is_emptied_by_deletes_and_maintenance() {
    the_law_holds_with_levels(&LEVELED);
}

#[test]
#[ignore = "runs of 16 MiB under levels, and a flush for each of 3,462 deletes"]
fn hourly_a_full_store_with_levels_and_a_large_run_is_emptied() {
    the_law_holds_with_levels(&LEVELED_LARGE);
}

/// The least allowance at which a store that lists `runs` runs of one 300-byte row each
/// admits one more strict row of 300 bytes, beside the text's figure for it: four units,
/// the two manifests and the listed runs, and the bound of the run that holds every row.
fn least_over_a_list(runs: u32) -> (u64, u64) {
    let roomy = Tight::new(1 << 30);
    let mut store = WebDirectory::new(roomy.clone())
        .open(Path::new(""), 1)
        .unwrap();
    for row in 0..runs {
        store
            .commit(&puts(row..row + 1, 300), Durability::Strict)
            .unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        settle(&mut store, &roomy).unwrap();
    }
    assert_eq!(store.runs.len(), runs as usize);
    let listed: u64 = store.runs.iter().map(|run| run.file.length).sum();
    let data = store.runs.iter().map(|run| run.data_bytes()).sum::<u64>() + 346;
    drop(store);
    let files = roomy.files.borrow().clone();
    let admits = |allowance: u64| {
        let volume = Tight::new(allowance);
        volume.files.replace(files.clone());
        let mut store = WebDirectory::new(volume.clone())
            .open(Path::new(""), 1)
            .unwrap();
        let admitted = store
            .commit(&puts(runs..runs + 1, 300), Durability::Strict)
            .is_ok();
        assert_eq!(volume.refused.get(), 0);
        admitted
    };
    let (mut refused, mut admitted) = (roomy.used(), roomy.used() + (1 << 20));
    assert!(!admits(refused) && admits(admitted));
    while admitted - refused > 1 {
        let middle = (refused + admitted) / 2;
        if admits(middle) {
            admitted = middle;
        } else {
            refused = middle;
        }
    }
    let figure =
        4 * format::UNIT + 2 * manifest::MAX_BYTES as u64 + listed + space::run_bound(data, 40);
    (admitted, figure)
}

/// The least allowances over a list: with no run it is the 17,306 bytes of a new store,
/// and each listed run adds its length and its row's part of the bound.
#[test]
fn the_least_allowance_that_admits_a_put_is_the_texts_figure_over_a_list() {
    let least: Vec<_> = (0..=3).map(least_over_a_list).collect();
    println!("least allowance over a list of 0 to 3 runs, measured and stated: {least:?}");
    assert_eq!(least[0], (17_306, 17_306));
    assert!(
        least.iter().all(|(measured, stated)| measured == stated),
        "{least:?}"
    );
}

/// Both jobs' outputs on disk under a full allowance (LLP 1172.026.004 §5). Runs above
/// the oldest hold deletes of keys the oldest run holds under no value: a writer keeps
/// those, and the bound of the job of every run does not count them, since that job
/// drops them. A merge of the two newest has written most
/// of its output and a flush on top of it has begun when puts fill the allowance.
/// Maintenance then writes both outputs: the host refuses no write and holds no more than
/// the allowance. Returns the puts admitted and the two outputs' reservations.
fn both_outputs(allowance: u64, defect: Defect) -> Result<[u64; 3], &'static str> {
    const DELETES: u32 = 2_000;
    let part = |part: u32| (part + 1) * 1_000_000..(part + 1) * 1_000_000 + DELETES;
    let absent = |at: u32| Batch::new(part(at).map(|row| Operation::Delete(key(row)))).unwrap();
    let volume = Tight::new(allowance);
    let mut directory = WebDirectory::new(volume.clone());
    directory.options = never_frozen();
    let mut store = directory.open(Path::new(""), 1).unwrap();
    let flushed = |store: &mut WebStore<Tight>, batch: &Batch| {
        store.commit(batch, Durability::Relaxed).unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        settle(store, &volume).unwrap();
    };
    for at in 0..3 {
        store
            .commit(&puts(part(at), 0), Durability::Relaxed)
            .unwrap();
    }
    flushed(&mut store, &puts(0..1, 300));
    flushed(&mut store, &absent(0));
    flushed(&mut store, &absent(1));
    assert!(store.choose_job(Chosen::Newest));
    // The keys of both runs alone are that long. A merge that is written is published
    // before a freeze, so the flush begins a slice or two before.
    let most = |store: &WebStore<Tight>| store.merge.as_ref().map(|merge| merge.offset);
    while most(&store).is_none_or(|written| written < 2 * 40 * u64::from(DELETES)) {
        volume.serve(&store);
        assert_eq!(store.maintain(), Ok(true));
    }
    assert!(store.merge.as_ref().unwrap().ready().is_none());
    store.commit(&absent(2), Durability::Relaxed).unwrap();
    assert!(store.choose_job(Chosen::Flush(0)));
    volume.serve(&store);
    assert_eq!(store.maintain(), Ok(true));
    let reserved = [&store.rewrite, &store.merge].map(|job| job.as_ref().unwrap().reserve);
    assert!(reserved[0] > 40_000 && reserved[1] > 80_000, "{reserved:?}");
    store.defect = defect;
    let mut admitted = 0;
    while store
        .commit(&puts(admitted + 1..admitted + 2, 300), Durability::Relaxed)
        .is_ok()
    {
        admitted += 1;
    }
    let settled = settle(&mut store, &volume);
    if settled.is_err() || volume.refused.get() != 0 || volume.peak.get() > allowance {
        return Err(HOST);
    }
    Ok([u64::from(admitted), reserved[0], reserved[1]])
}

#[test]
fn a_flush_and_a_merge_in_flight_both_have_their_room() {
    for allowance in [2_000_000, 8_000_000] {
        let [admitted, flush, merge] = both_outputs(allowance, Defect::None).unwrap();
        println!("both jobs in flight under {allowance} B: {admitted} puts admitted beside reservations of {flush} and {merge} B");
        assert!(admitted > 0);
    }
}

/// A put that reserves its log record alone is admitted past the room the outputs need.
#[test]
fn seeded_put_that_reserves_no_rewrite_meets_the_host_with_both_jobs_in_flight() {
    for allowance in [2_000_000, 8_000_000] {
        assert_eq!(both_outputs(allowance, Defect::LogOnlyPut), Err(HOST));
    }
}

const UNPUBLISHED: &str = "a merge that was written was not published before a freeze without room";
const FREEABLE: &str = "the store answered full with files maintenance could still free";

/// A merge that is written when a freeze has no room (LLP 1172.026.004 §5). Two runs hold
/// the same rows, and a merge of the pair has written its output, half its inputs, when
/// the host lowers its allowance by `lowered` below the store without the merge's
/// reservation. Puts fill what the store last read until one is refused for room, which
/// makes a flush owed. Maintenance, to idle or to its first answer of full, publishes the
/// merge, since that takes no room and returns its inputs. Returns whether the store then
/// froze and took the refused put, the puts admitted before it and the bytes the disk
/// fell by. A store that froze held no more than the allowance from then
/// on. One that answers full holds two runs, no job and no file to hand back.
fn written_merge(lowered: u64, defect: Defect) -> Result<(bool, u32, u64), &'static str> {
    const ROWS: u32 = 100;
    let build = |allowance: u64| {
        let volume = Tight::new(allowance);
        let mut directory = WebDirectory::new(volume.clone());
        directory.options = never_frozen();
        directory.defect = defect;
        let mut store = directory.open(Path::new(""), 1).unwrap();
        // The third run, of one other row, is on top: the merge leaves it.
        for rows in [0..ROWS, 0..ROWS, ROWS..ROWS + 1] {
            store.commit(&puts(rows, 300), Durability::Relaxed).unwrap();
            assert!(store.choose_job(Chosen::Flush(0)));
            settle(&mut store, &volume).unwrap();
        }
        assert!(store.choose_job(Chosen::Oldest));
        while store
            .merge
            .as_ref()
            .is_none_or(|merge| merge.ready().is_none())
        {
            volume.serve(&store);
            assert_eq!(store.maintain(), Ok(true));
        }
        (volume, store)
    };
    // What the store charges with the merge written, read from a store with room.
    let (_, roomy) = build(1 << 30);
    let charged = roomy.charge(roomy.log.end, 0, 0, false)[0];
    let (reserve, output) = roomy
        .merge
        .as_ref()
        .map(|merge| (merge.reserve, merge.file))
        .unwrap();
    drop(roomy);
    let (volume, mut store) = build(charged + 8 * format::UNIT);
    // The policy chooses from here, and a freeze is owed after any record.
    (store.chosen, store.options.freeze_bytes) = (false, 0);
    let allowance = charged - reserve - lowered;
    volume.reported.set(allowance);
    volume.peak.set(volume.used());
    let mut admitted = 0;
    let put = |row: u32| puts(ROWS + row + 1..ROWS + row + 2, 300);
    while store.commit(&put(admitted), Durability::Relaxed) == Ok(()) {
        admitted += 1;
    }
    assert!(admitted > 0 && store.log.end > format::UNIT && store.pressed);
    let held = store.charge(store.log.end, 0, 0, false)[0];
    assert!(held - reserve > allowance, "the freeze has room");
    let before = store.space().unwrap().disk;
    let (mut full, mut published) = (false, false);
    for _ in 0..200 {
        volume.serve(&store);
        published |=
            store.runs.len() == 2 && store.merge.is_none() && store.runs[1].file.number == output;
        match store.maintain() {
            Ok(true) => {}
            Ok(false) => break,
            Err(Refusal::Full) => {
                full = true;
                break;
            }
            Err(refusal) => panic!("maintenance stopped: {refusal:?}"),
        }
    }
    volume.serve(&store);
    if !published {
        return Err(UNPUBLISHED);
    }
    let space = store.space().unwrap();
    let rows = view(&store).unwrap().len() as u32;
    assert_eq!(rows, ROWS + 1 + admitted);
    assert_eq!(volume.refused.get(), 0);
    if full {
        // Nothing is left that maintenance could free, and the answer repeats.
        let jobs = store.merge.is_some() || store.rewrite.is_some() || store.retired.is_some();
        if jobs || store.runs.len() != 2 || space.reclaimable != 0 {
            return Err(FREEABLE);
        }
        let files = volume.files.borrow().clone();
        assert_eq!(store.maintain(), Err(Refusal::Full));
        assert!(*volume.files.borrow() == files);
        return Ok((false, admitted, before - space.disk));
    }
    assert!(
        volume.peak.get() <= allowance,
        "{} B held",
        volume.peak.get()
    );
    assert!(store.log.end == format::UNIT && store.frozen_extent == 0);
    assert_eq!(store.commit(&put(admitted), Durability::Relaxed), Ok(()));
    Ok((true, admitted, before - space.disk))
}

/// Under an allowance a unit below the store without the merge's reservation, the merge's
/// publication returns the room the freeze needs. Under one far below, the store answers
/// full with the merge published and nothing left to free.
#[test]
fn a_written_merge_is_published_before_a_freeze_without_room() {
    let (froze, admitted, returned) = written_merge(format::UNIT, Defect::None).unwrap();
    println!("a written merge under a lowered allowance: {admitted} puts admitted, then published, {returned} B returned, and the freeze taken");
    assert!(froze && returned > 30_000);
    let (froze, admitted, returned) = written_merge(24 * format::UNIT, Defect::None).unwrap();
    println!("the same under an allowance 24 units lower: {admitted} puts admitted, the merge published, {returned} B returned, and full with nothing to free");
    assert!(!froze && returned > 30_000);
}

#[test]
fn seeded_freeze_ahead_of_a_written_merge_is_refused() {
    for lowered in [format::UNIT, 24 * format::UNIT] {
        assert_eq!(
            written_merge(lowered, Defect::FreezeBeforeWritten).err(),
            Some(UNPUBLISHED)
        );
    }
}
