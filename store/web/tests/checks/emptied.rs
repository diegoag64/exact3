//! LLP 1172.026.004 §7, check 6: a store whose put was refused as full can be emptied.
use super::*;
use exact_store_api::Operation;
use std::time::Instant;

/// A volume that refuses to hold more than its capacity in file lengths, and reports an
/// allowance.
#[derive(Clone, Default)]
struct Tight {
    files: Rc<RefCell<BTreeMap<FileNumber, Vec<u8>>>>,
    capacity: Rc<Cell<u64>>,
    reported: Rc<Cell<u64>>,
    peak: Rc<Cell<u64>>,
    refused: Rc<Cell<u64>>,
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

    fn serve(&self, requests: &impl FileRequests) {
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

/// Rows of 40-byte keys, committed and deleted strictly `batch` at a time.
#[derive(Clone, Copy, Debug)]
struct Shape {
    allowance: u64,
    batch: u32,
    value: usize,
    rewrite_floor: u64,
}

/// Where a full store stayed full.
#[derive(Debug, Eq, PartialEq)]
enum Stuck {
    /// The host refused a call or maintenance failed while the store filled.
    Fill,
    /// A delete was refused as full while rows remained and maintenance owed nothing.
    Delete,
    /// Maintenance ran out of room after a delete, which stops the handle.
    Maintenance,
    /// Every row was deleted and maintenance owes nothing, with no fewer bytes on disk.
    Space,
    /// The put that was refused is refused again after every row was deleted.
    Put,
}

#[derive(Debug)]
struct Emptied {
    rows: u32,
    run: u64,
    full: u64,
    after: u64,
    peak: u64,
}

/// Fills a store until a put is refused though maintenance owes nothing, deletes every
/// row with maintenance run to idle after each batch, and commits the refused put.
fn emptied(shape: Shape, defect: Defect) -> Result<Emptied, (Stuck, String)> {
    let Shape {
        allowance,
        batch,
        value,
        rewrite_floor,
    } = shape;
    let volume = Tight::new(allowance);
    let mut directory = WebDirectory {
        defect,
        ..WebDirectory::new(volume.clone())
    };
    directory.options.rewrite_floor = rewrite_floor;
    let mut store = directory.open(Path::new(""), 1).unwrap();
    let mut rows = 0;
    let stuck = |what: &str, error: Refusal| (Stuck::Fill, format!("{what}: {error}"));
    loop {
        let batch = puts(rows..rows + batch, value);
        match store.commit(&batch, Durability::Strict) {
            Ok(()) => {}
            Err(Refusal::Full) => {
                // Full is a put refused again once maintenance owes nothing and the
                // host has removed every finished file.
                settle(&mut store, &volume).map_err(|error| stuck("maintenance", error))?;
                match store.commit(&batch, Durability::Strict) {
                    Ok(()) => {}
                    Err(Refusal::Full) => break,
                    Err(error) => return Err(stuck("put", error)),
                }
            }
            Err(error) => return Err(stuck("put", error)),
        }
        rows += batch.entries().count() as u32;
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
    let run = store.state.run.map_or(0, |run| run.length);
    let said = |store: &WebStore<Tight>, what: String| {
        let space = store.space().unwrap();
        format!(
            "{what}; {rows} rows filled, {} of {allowance} bytes on disk",
            space.disk
        )
    };
    for first in (0..rows).step_by(batch as usize) {
        let deletes = (first..first + batch).map(|row| Operation::Delete(key(row)));
        if let Err(error) = store.commit(&Batch::new(deletes).unwrap(), Durability::Strict) {
            assert_eq!(error, Refusal::Full);
            assert_eq!(settle(&mut store, &volume), Ok(1), "maintenance owed work");
            return Err((
                Stuck::Delete,
                said(&store, format!("delete from row {first}")),
            ));
        }
        if let Err(error) = settle(&mut store, &volume) {
            assert_eq!(error, Refusal::Full);
            let what = format!("maintenance after the delete from row {first}");
            return Err((Stuck::Maintenance, said(&store, what)));
        }
    }
    let after = store.space().unwrap().disk;
    if after >= full {
        return Err((
            Stuck::Space,
            said(&store, format!("{full} bytes when full")),
        ));
    }
    if let Err(error) = store.commit(&puts(rows..rows + batch, value), Durability::Strict) {
        assert_eq!(error, Refusal::Full);
        return Err((Stuck::Put, said(&store, "put after every delete".into())));
    }
    // The reservation covered every write: the host never had to refuse one.
    assert_eq!(volume.refused.get(), 0, "{shape:?}");
    assert!(volume.peak.get() <= allowance);
    Ok(Emptied {
        rows,
        run,
        full,
        after,
        peak: volume.peak.get(),
    })
}

const fn shape(allowance: u64, batch: u32, value: usize, rewrite_floor: u64) -> Shape {
    Shape {
        allowance,
        batch,
        value,
        rewrite_floor,
    }
}

const FLOOR: u64 = 256 * 1024;
/// A run of about 1 MiB and one of about 16 MiB when full, in batches whose deletes pass
/// the rewrite's record threshold.
const ABOUT_1_MIB: Shape = shape(2_500_000, 100, 300, FLOOR);
const ABOUT_16_MIB: Shape = shape(32 << 20, 1_000, 300, FLOOR);

/// What does not hold yet (LLP 1177.010 W1): each entry stays stuck in the way listed
/// until its fix lands, and one that empties while listed fails the check.
const OPEN: [(Shape, Stuck); 6] = [
    // Just above an empty store's 4,360 bytes: one row fits, its delete adds a unit of
    // log, and no rewrite is owed below 256 KiB of records.
    (shape(16 << 10, 1, 300, FLOOR), Stuck::Space),
    // Strict deletes each take a unit of the room the last put left for the rewrite.
    (shape(24_000, 1, 300, FLOOR), Stuck::Delete),
    // With a rewrite owed after any record, that rewrite no longer fits.
    (shape(24_000, 1, 300, 1), Stuck::Maintenance),
    // One-row strict puts fill 2.5 MB with alignment padding around 193 KB of rows.
    (shape(2_500_000, 1, 300, FLOOR), Stuck::Delete),
    // Deletes of large rows stay under the record threshold, so no rewrite is owed.
    (shape(2_500_000, 20, 3_000, FLOOR), Stuck::Space),
    (shape(32 << 20, 100, 3_000, FLOOR), Stuck::Space),
];

fn emptied_or_listed(shapes: &[Shape], open: &[(Shape, Stuck)]) {
    for &shape in shapes {
        let start = Instant::now();
        let emptied = emptied(shape, Defect::None).unwrap();
        let Emptied {
            rows,
            run,
            full,
            after,
            peak,
        } = emptied;
        println!(
            "emptied: allowance {} B, {rows} rows, run {run} B, {full} B when full, {after} B after, peak {peak} B, {:?}",
            shape.allowance,
            start.elapsed()
        );
        assert!(run > 0 && after < 2 * format::UNIT);
    }
    for (shape, want) in open {
        let (stuck, sequence) = emptied(*shape, Defect::None).expect_err("a listed shape emptied");
        assert_eq!(stuck, *want, "{shape:?}: {sequence}");
        println!("still stuck ({stuck:?}), {shape:?}: {sequence}");
    }
}

#[test]
fn a_full_store_is_emptied_by_deletes_and_maintenance() {
    emptied_or_listed(&[ABOUT_1_MIB, ABOUT_16_MIB], &OPEN[..5]);
}

#[test]
#[ignore = "a 16 MiB run of 3,000-byte rows"]
fn hourly_a_full_store_of_large_rows_stays_full() {
    emptied_or_listed(&[], &OPEN[5..]);
}

/// A put that reserves its log record and nothing for the rewrite: the host has to refuse
/// a write of the rewrite the put owes, which stops the handle.
#[test]
fn seeded_put_that_reserves_nothing_for_the_rewrite_fills_the_disk() {
    let (stuck, sequence) = emptied(ABOUT_1_MIB, Defect::LogOnlyPut).unwrap_err();
    assert_eq!(stuck, Stuck::Fill);
    assert_eq!(sequence, format!("maintenance: {}", Refusal::Full));
    println!("{sequence}");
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
    let options = Options {
        backpressure_bytes: backpressure,
        ..Options::default()
    };
    let directory = WebDirectory {
        defect,
        ..WebDirectory::with_options(volume.clone(), options).unwrap()
    };
    let mut store = directory.open(dir, 1).unwrap();
    store
        .commit(&puts(0..MIB_OF_ROWS, 300), Durability::Strict)
        .unwrap();
    settle(&mut store, &volume).unwrap();
    let old = store.state.run.unwrap().length;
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

    // The figure, from the text: both manifests, the next log's first unit, the log
    // through this record and its padding, the old run, and a replacement that holds
    // every put with an index entry for each block at the longest key.
    let run = store.run.as_ref().unwrap();
    let data = run.data_bytes() + store.rows.put_bytes + MAX_BATCH_BYTES as u64;
    let blocks = 2 * (data / 4_092) + 2;
    let replacement = data + blocks * (40 + 18) + 52;
    let record = log::RECORD_OVERHEAD + MAX_BATCH_BYTES;
    let end = boundary(store.log.end + log::framed_length(store.log.end, record) as u64).unwrap();
    let figure = 2 * 132 + 4_096 + end + old + replacement;

    volume.reported.set(figure - 1);
    let before = volume.used();
    if store.commit(&crossing, Durability::Strict) != Err(Refusal::Full) || volume.used() != before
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
    let new = store.state.run.unwrap().length;
    let text = old + new + 2 * 132 + 2 * 4_096 + backpressure + (4 << 20) + (24 << 10);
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
