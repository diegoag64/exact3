//! The law of an open (LLP 1172.026.004 §5): what replaying a live log of L bytes of
//! extent, R bytes of records and n entries may cost, counted at three shapes.

use super::*;
use exact_store_api::{Operation, MAX_BATCH_BYTES, MAX_KEY_BYTES};

type Opened = WebStore<CountedFiles>;
use std::time::Duration;

const UNIT: u64 = format::UNIT;
/// The span one replay read fetches, and the size of a full memtable buffer.
const SPAN: u64 = log::SPAN;
/// An entry of at least this many bytes has a buffer of its own.
const OWN_BUFFER: usize = crate::rows::BUFFER / 8;
const KEY: usize = 40;
const VALUE: usize = 300;

const CALLS: &str = "replay read the log in more calls than one a span";
const BYTES: &str = "replay read more bytes than the log holds";
const ALLOCATIONS: &str = "replay allocated in proportion to its entries";
const HELD: &str = "the opened handle holds more than its records";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Shape {
    /// One-row strict commits of 300-byte values, each padded to a unit.
    Strict,
    /// Relaxed batches of 100 such rows, flushed once at the end.
    Batches,
    /// One put a batch, as large as the batch bound or the log allows.
    Large,
    /// Relaxed one-row commits that all put one key, so every value but the last is
    /// superseded and still held.
    Rewritten,
}

pub(super) const SHAPES: [Shape; 4] = [
    Shape::Strict,
    Shape::Batches,
    Shape::Large,
    Shape::Rewritten,
];

fn key(row: u64) -> Vec<u8> {
    let mut key = vec![0; KEY];
    key[..8].copy_from_slice(&row.to_be_bytes());
    key
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Reading {
    pub(super) extent: u64,
    pub(super) records: u64,
    pub(super) entries: u64,
    /// Entries of at least `OWN_BUFFER` bytes.
    large: u64,
    calls: Calls,
    allocations: usize,
    held: usize,
    pub(super) time: Duration,
}

/// Writes a live log of `extent` bytes in `shape` and returns its directory, closed.
pub(super) fn written(shape: Shape, extent: u64, defect: Defect) -> (Driver, [u64; 4]) {
    let dir = Path::new("");
    let mut directory = directory(TestHost::default(), defect);
    directory.inner.options = never_frozen();
    let mut store = directory.open(dir, 1).unwrap();
    let (mut entries, mut large) = (0, 0);
    // The closing flush takes the last unit, and the model disk holds 16 MiB a file.
    let extent = extent - UNIT;
    loop {
        let room = extent.saturating_sub(store.log.end);
        let (rows, value, durability) = match shape {
            Shape::Strict if room >= UNIT => (1, VALUE, Durability::Strict),
            Shape::Batches if room >= 40_000 => (100, VALUE, Durability::Relaxed),
            Shape::Rewritten if room >= 2 * UNIT => (1, VALUE, Durability::Relaxed),
            Shape::Large if room >= 2 * UNIT => {
                let framed = room - UNIT - 8 * (room / (UNIT - 8) + 1);
                let value = (framed as usize - 78).min(MAX_BATCH_BYTES - KEY - 6);
                (1, value, Durability::Relaxed)
            }
            _ => break,
        };
        let one = u64::from(shape != Shape::Rewritten);
        let puts = (entries..entries + rows)
            .map(|row| Operation::Put(key(row * one), vec![row as u8; value]));
        store
            .commit(&Batch::new(puts).unwrap(), durability)
            .unwrap();
        entries += rows;
        large += u64::from(KEY + value >= OWN_BUFFER) * rows;
    }
    closed(directory, store, [entries, large])
}

/// Flushes and closes a store whose log holds `entries`, `large` of them large, and
/// returns its directory with the log's extent and record bytes before the two counts.
fn closed(directory: Driver, mut store: Opened, [entries, large]: [u64; 2]) -> (Driver, [u64; 4]) {
    let dir = Path::new("");
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    let figures = [
        format::boundary(store.log.end).unwrap(),
        store.log.record_bytes,
        entries,
        large,
    ];
    directory.close(store).unwrap();
    // The first open extends the log to its unit boundary, so the measured open cuts
    // nothing and the model disk allocates nothing for it.
    directory.close(directory.open(dir, 1).unwrap()).unwrap();
    (directory, figures)
}

/// Opens the log `closed` left and counts the open. The handle is the caller's to read.
fn opened(directory: &Driver, [extent, records, entries, large]: [u64; 4]) -> (Reading, Opened) {
    let counts = &directory.host.counts;
    counts.set(Calls::default());
    let (store, allocation, time) =
        crate::measure::measured(0, || directory.inner.open_checked(Path::new(""), 1));
    let store = store.unwrap();
    assert_eq!(store.log.record_bytes, records);
    let reading = Reading {
        extent,
        records,
        entries,
        large,
        calls: counts.get(),
        allocations: allocation.calls,
        held: allocation.bytes as usize,
        time,
    };
    (reading, store)
}

pub(super) fn reading(shape: Shape, extent: u64, defect: Defect) -> Reading {
    let (directory, figures) = written(shape, extent, defect);
    let (reading, store) = opened(&directory, figures);
    let entries = reading.entries;
    assert_eq!(
        store
            .get(&key(0))
            .unwrap()
            .map(|value| value.len())
            .is_some(),
        entries > 0
    );
    let mut seen = 0;
    store.range(ALL, &mut |_, _| (seen += 1, true).1).unwrap();
    let rows = if shape == Shape::Rewritten {
        // The last value put, though every earlier one is still held.
        let last = vec![(entries - 1) as u8; VALUE];
        assert_eq!(store.get(&key(0)), Ok(Some(last)));
        1
    } else {
        entries
    };
    assert_eq!(seen, rows);
    reading
}

/// The batches of a log whose entries are as small as a put can be: relaxed batches of 64
/// two-byte keys with empty values, eight bytes of records an entry, so the handles are
/// most of what the opened store holds. The orders differ in where a batch's keys fall
/// among the keys of the batches before it.
#[derive(Clone, Copy, Debug)]
enum Order {
    /// Each batch below every key before it.
    Falling,
    /// Each batch above every key before it.
    Rising,
    /// Each batch one key in every stretch of as many keys as the log has batches.
    Interleaved,
}

const ORDERS: [Order; 3] = [Order::Falling, Order::Rising, Order::Interleaved];
const BATCH: u64 = 64;

/// The batches of 64 entries that bring a live log to the bound on what an open replays.
fn full() -> u64 {
    Options::default().replay_entries / BATCH
}

fn small(order: Order, batches: u64, defect: Defect) -> Reading {
    let mut directory = directory(TestHost::default(), defect);
    directory.inner.options = never_frozen();
    let mut store = directory.open(Path::new(""), 1).unwrap();
    let key = |number: u64| (number as u16).to_be_bytes().to_vec();
    for batch in 0..batches {
        let number = |at: u64| match order {
            Order::Falling => (batches - 1 - batch) * BATCH + at,
            Order::Rising => batch * BATCH + at,
            Order::Interleaved => at * batches + batch,
        };
        let puts = (0..BATCH).map(|at| Operation::Put(key(number(at)), Vec::new()));
        store
            .commit(&Batch::new(puts).unwrap(), Durability::Relaxed)
            .unwrap();
    }
    let (directory, figures) = closed(directory, store, [batches * BATCH, 0]);
    let (reading, store) = opened(&directory, figures);
    // Every key once and in order, each with its empty value.
    let mut next = 0;
    let mut visit = |found: &[u8], value: &[u8]| {
        assert_eq!((found, value), (&key(next)[..], &[][..]));
        next += 1;
        true
    };
    store.range(ALL, &mut visit).unwrap();
    assert_eq!(next, batches * BATCH);
    reading
}

/// One relaxed batch of a put for each key length from 1 to `longest`, each value one
/// byte: as many distinct key lengths among the surviving puts as the log has entries.
fn lengths(longest: usize, defect: Defect) -> Reading {
    let mut directory = directory(TestHost::default(), defect);
    directory.inner.options = never_frozen();
    let mut store = directory.open(Path::new(""), 1).unwrap();
    let puts = (1..=longest).map(|length| Operation::Put(vec![7; length], vec![length as u8]));
    store
        .commit(&Batch::new(puts).unwrap(), Durability::Relaxed)
        .unwrap();
    let (directory, figures) = closed(directory, store, [longest as u64, 0]);
    let (reading, store) = opened(&directory, figures);
    // Every length once, shortest first, each with its value.
    let mut next = 1;
    let mut visit = |found: &[u8], value: &[u8]| {
        assert_eq!((found.len(), value), (next, &[next as u8][..]));
        next += 1;
        true
    };
    store.range(ALL, &mut visit).unwrap();
    assert_eq!(next, longest + 1);
    reading
}

impl Reading {
    /// The bounds, each stated before its reading: two manifests and the first unit, then
    /// one read a span; the log's bytes and the manifests'; a buffer for each span of
    /// extent and for each large entry, and growth of the ordered handles; nine eighths of
    /// the record bytes and 384 KiB.
    fn bounds(&self) -> [(&'static str, u64, u64); 4] {
        let Self {
            extent, entries, ..
        } = *self;
        let doublings = u64::from((entries + 1).next_power_of_two().trailing_zeros());
        [
            (CALLS, self.calls.reads, 3 + extent.div_ceil(SPAN)),
            (
                BYTES,
                self.calls.read_bytes,
                extent + 2 * manifest::MAX_BYTES as u64,
            ),
            (
                ALLOCATIONS,
                self.allocations as u64,
                40 + extent.div_ceil(SPAN) + self.large + 3 * doublings,
            ),
            (HELD, self.held as u64, self.records * 9 / 8 + 384 * 1024),
        ]
    }

    fn refused(&self) -> Vec<&'static str> {
        let refused = |&(_, got, bound): &(_, u64, u64)| got > bound;
        let named = |(law, _, _)| law;
        self.bounds()
            .into_iter()
            .filter(refused)
            .map(named)
            .collect()
    }

    /// Prints the reading and asserts every bound and the unchanged part of an open of a
    /// whole log: no write, no cut and one flush.
    fn accepted(&self, shape: impl std::fmt::Debug + Copy) {
        self.print(shape, "");
        assert_eq!(self.refused(), [""; 0], "{shape:?} at {}", self.extent);
        let calls = self.calls;
        assert!(calls.lengths <= 3 && calls.writes == 0 && calls.flushes == 1);
        assert_eq!(calls.trims, 0);
    }

    fn print(&self, shape: impl std::fmt::Debug, note: &str) {
        let Self {
            extent,
            records,
            entries,
            held,
            time,
            ..
        } = *self;
        let [calls, bytes, allocations, bound] = self.bounds().map(|(_, got, bound)| (got, bound));
        println!(
            "open {shape:?} L {extent} R {records} n {entries}{note}: reads {} of {}, read bytes {} of {}, allocations {} of {}, held {held} of {} ({:.3} of R), {time:?}",
            calls.0, calls.1, bytes.0, bytes.1, allocations.0, allocations.1, bound.1,
            held as f64 / records as f64,
        );
    }
}

fn law(sizes: &[u64]) {
    for shape in SHAPES {
        for &extent in sizes {
            reading(shape, extent, Defect::None).accepted(shape);
        }
    }
}

#[test]
fn web_open_law() {
    law(&[128 << 10, 1 << 20]);
}

/// The bound on held bytes where the records are smallest and the handles are the bound's
/// 384 KiB: a log at the bound on its entries and at an eighth of it, in each order.
#[test]
fn web_open_law_holds_the_smallest_entries_in_any_order() {
    for order in ORDERS {
        for batches in [full() / 8, full()] {
            small(order, batches, Defect::None).accepted(order);
        }
    }
}

/// The bound on allocations where every surviving put has a key length of its own: the
/// longest key a put may have, and an eighth of it.
#[test]
fn web_open_law_holds_a_put_of_every_key_length() {
    for longest in [MAX_KEY_BYTES / 8, MAX_KEY_BYTES] {
        lengths(longest, Defect::None).accepted(("lengths", longest));
    }
}

#[test]
#[ignore = "hourly: a 4 MiB and a 16 MiB live log at each shape"]
fn hourly_web_open_law() {
    law(&[4 << 20, 16 << 20]);
}

/// A seeded replay is refused, by its own law, over a live log of `extent` bytes: 1 MiB
/// in every build, and 4 MiB hourly, where the same replay costs four times as much.
fn seeded(defect: Defect, law: &str, shapes: &[Shape], extent: u64) {
    for &shape in shapes {
        let reading = reading(shape, extent, defect);
        reading.print(shape, " seeded");
        assert_eq!(reading.refused(), [law], "{shape:?} at {extent}");
    }
}

const PER_ENTRY: (Defect, &str, &[Shape]) = (
    Defect::ReplayPerEntry,
    ALLOCATIONS,
    &[Shape::Strict, Shape::Batches],
);
// One put a batch is read whole in one call, so a unit a call shows where records are small.
const BY_UNIT: (Defect, &str, &[Shape]) = (
    Defect::ReplayByUnit,
    CALLS,
    &[Shape::Strict, Shape::Batches],
);
const KEEPS_LOG: (Defect, &str, &[Shape]) = (Defect::ReplayKeepsLog, HELD, &SHAPES);

#[test]
fn seeded_open_allocates_per_entry() {
    let (defect, law, shapes) = PER_ENTRY;
    seeded(defect, law, shapes, 1 << 20);
}

#[test]
#[ignore = "hourly: each seeded replay over a 4 MiB live log"]
fn hourly_seeded_opens_are_refused_at_4_mib() {
    for (defect, law, shapes) in [PER_ENTRY, BY_UNIT, KEEPS_LOG] {
        seeded(defect, law, shapes, 4 << 20);
    }
}

#[test]
fn seeded_open_allocates_for_each_key_length() {
    let reading = lengths(MAX_KEY_BYTES, Defect::Rows(5));
    reading.print("lengths", " seeded");
    assert_eq!(reading.refused(), [ALLOCATIONS]);
}

#[test]
fn seeded_open_reads_a_unit_a_call() {
    let (defect, law, shapes) = BY_UNIT;
    seeded(defect, law, shapes, 1 << 20);
}

#[test]
fn seeded_open_keeps_a_second_copy_of_the_log() {
    let (defect, law, shapes) = KEEPS_LOG;
    seeded(defect, law, shapes, 1 << 20);
}

#[test]
fn seeded_open_leaves_its_leaves_half_full() {
    // A replay that places each entry as it decodes splits a full leaf in two for the
    // batches below it. At an eighth of the bound the 384 KiB of the law cover either.
    let reading = small(Order::Falling, full(), Defect::Rows(3));
    reading.print(Order::Falling, " seeded");
    assert_eq!(reading.refused(), [HELD]);
}

const COMMIT: &str = "a commit allocated in proportion to its entries";

/// What a commit allocates once the store is open: the framed record, and a memtable
/// buffer or more handles when the last is full, never one for an entry. Sixteen commits
/// of `rows` rows each over a volume whose log has its room, so the host allocates
/// nothing; the most any one commit allocated.
fn commit_allocations(rows: u64, defect: Defect) -> Result<usize, &'static str> {
    let volume = churn::Volume::new();
    volume
        .bytes
        .borrow_mut()
        .get_mut(&2)
        .unwrap()
        .reserve(8 << 20);
    let directory = WebDirectory {
        defect,
        options: never_frozen(),
        ..WebDirectory::new(volume.clone())
    };
    let mut store = directory.open(Path::new(""), 1).unwrap();
    let mut counts = Vec::new();
    for commit in 0..16 {
        let puts = (commit * rows..(commit + 1) * rows)
            .map(|row| Operation::Put(key(row), vec![42; VALUE]));
        let batch = Batch::new(puts).unwrap();
        let commit = || store.commit(&batch, Durability::Strict).unwrap();
        let ((), allocation, _) = crate::measure::measured(0, commit);
        counts.push(allocation.calls);
    }
    let (least, most) = (*counts.iter().min().unwrap(), *counts.iter().max().unwrap());
    println!("commit of {rows} rows: {least} to {most} allocations");
    // The frame alone where nothing grows. A memtable's first commits also make its
    // first seven buffers, and any commit a buffer for each 256 KiB, the handles, their
    // leaves and the count of a key length when one must grow.
    let doublings = (rows + 1).next_power_of_two().trailing_zeros() as usize;
    let buffers = rows as usize * (KEY + VALUE) / crate::rows::BUFFER;
    if most > 16 + 2 * doublings || least > 1 + buffers {
        return Err(COMMIT);
    }
    Ok(most)
}

#[test]
fn a_commit_allocates_for_its_record_and_not_for_an_entry() {
    for rows in [1, 100, 800] {
        commit_allocations(rows, Defect::None).unwrap();
    }
}

#[test]
fn seeded_commit_allocates_per_entry() {
    for rows in [1, 100, 800] {
        assert_eq!(
            commit_allocations(rows, Defect::ReplayPerEntry),
            Err(COMMIT)
        );
    }
}

/// A reading, printed and not asserted: what a megabyte of extent and a thousand entries
/// cost an open, and what the read, the checksum and the copy with its ordering cost alone.
#[test]
#[ignore = "hourly: the rate of replay and where its time goes"]
fn hourly_web_open_rate() {
    use std::time::Instant;
    let median = |run: &mut dyn FnMut()| {
        let mut times: Vec<_> = (0..9)
            .map(|_| {
                let start = Instant::now();
                run();
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        times[4]
    };
    for extent in [4 << 20, 16 << 20] {
        for shape in SHAPES {
            let (directory, [extent, records, entries, _]) = written(shape, extent, Defect::None);
            let dir = Path::new("");
            let open = median(&mut || drop(directory.inner.open_checked(dir, 1).unwrap()));
            let mut files = directory.host.files(dir).unwrap();
            let mut span = vec![0; SPAN as usize];
            let read = median(&mut || {
                for at in (UNIT..extent).step_by(SPAN as usize) {
                    let count = (extent - at).min(SPAN) as usize;
                    files.read(2, at, &mut span[..count]).unwrap();
                }
            });
            let body = vec![42; records as usize];
            let wide = format::Wide::new();
            let checksum = median(&mut || {
                let mut sum = format::Checksum::default();
                body.chunks(4088)
                    .for_each(|part| wide.update(&mut sum, part));
                std::hint::black_box(sum.finish());
            });
            let value = vec![42; (records / entries) as usize - KEY - 6];
            let keys: Vec<_> = (0..entries).map(key).collect();
            let order = median(&mut || {
                let mut rows = Rows::default();
                for key in &keys {
                    super::rows::gather(&mut rows, key, Some(&value));
                }
                rows.order();
                std::hint::black_box(rows);
            });
            let mib = extent as f64 / (1 << 20) as f64;
            let thousands = entries as f64 / 1e3;
            println!(
                "rate {shape:?} L {extent} R {records} n {entries}: open {open:.3} ms, {:.3} ms a MiB of extent, {:.4} ms a thousand entries; alone: read {read:.3} ms, checksum {checksum:.3} ms, copy and order {order:.3} ms",
                open / mib,
                open / thousands,
            );
        }
    }
}

/// The replay's sixteen-table checksum against the definition, over every length to 80 at
/// eight alignments and over a megabyte taken in uneven parts.
fn wide_agrees(wide: &format::Wide) -> Result<(), &'static str> {
    let bytes: Vec<u8> = (0..1u32 << 20)
        .map(|index| (index.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let taken = |parts: &[&[u8]]| {
        let mut sum = format::Checksum::default();
        parts.iter().for_each(|part| wide.update(&mut sum, part));
        sum.finish()
    };
    if taken(&[b"123456789"]) != 0xe306_9283 {
        return Err("the sixteen-table checksum misses the RFC 3720 check value");
    }
    for start in 0..8 {
        for length in 0..=80 {
            let part = &bytes[start..start + length];
            if taken(&[part]) != format::checksum(&[part]) {
                return Err("the sixteen-table checksum differs from the definition");
            }
        }
    }
    let parts: Vec<&[u8]> = bytes
        .chunks(4088)
        .flat_map(|part| <[&[u8]; 2]>::from(part.split_at(29)))
        .collect();
    if taken(&parts) != format::checksum(&[&bytes]) {
        return Err("the sixteen-table checksum differs over parts");
    }
    Ok(())
}

#[test]
fn replay_checksum_agrees_with_the_definition() {
    wide_agrees(&format::Wide::new()).unwrap();
}

#[test]
fn seeded_replay_checksum_table_is_refused() {
    for table in 0..16 {
        let mut wide = format::Wide::new();
        wide.corrupt(table, 0x5a);
        let refusal = wide_agrees(&wide).unwrap_err();
        println!("sixteen-table checksum, table {table} seeded: {refusal}");
    }
}
