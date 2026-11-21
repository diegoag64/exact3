use super::{churn::Volume, *};
use exact_store_api::{Bound, Operation};
use std::time::{Duration, Instant};

const KEY_BYTES: usize = 40;
const VALUE_BYTES: usize = 300;
const LOGICAL_ROW: u64 = (KEY_BYTES + VALUE_BYTES) as u64;
const ENTRY: u64 = LOGICAL_ROW + 6;
const PER_BLOCK: u64 = (crate::run::BLOCK_BYTES as u64 - 4) / ENTRY;
const WINDOW: u64 = 200;
const WINDOW_BLOCKS: u64 = (WINDOW + PER_BLOCK - 1).div_ceil(PER_BLOCK);
const BATCH_READ: &str = "batched lookup did not read exactly its distinct blocks";
const POINT: &str = "point lookup read more than one run block";
const RANGE: &str = "200-row range read more than twenty run blocks";
const COMMIT: &str = "strict commit below pressure exceeded six file calls";
const OPEN: &str = "open exceeded its manifest, run metadata and log reads";
const FLUSH: &str = "maintenance exceeded its flush budget";
const SLICE_CALLS: &str = "maintenance exceeded its file call budget";
const SLICE_WRITES: &str = "a maintenance slice made more than one write";
pub(super) const SLICE: &str = "maintenance wrote past its slice";
const AMPLIFICATION: &str = "churn exceeded 16 bytes written per logical byte";

pub(super) fn key_bytes(number: u32) -> [u8; KEY_BYTES] {
    let mut key = [0; KEY_BYTES];
    key[..4].copy_from_slice(&number.to_be_bytes());
    key
}

pub(super) fn batch(keys: std::ops::Range<u32>, byte: u8) -> Batch {
    Batch::new(
        keys.map(|number| Operation::Put(key_bytes(number).to_vec(), vec![byte; VALUE_BYTES])),
    )
    .unwrap()
}

#[derive(Default)]
pub(super) struct Slices {
    pub(super) publications: usize,
    pub(super) slices: usize,
    peak_bytes: u64,
    pub(super) peak_calls: u64,
    /// The most bytes one call read.
    pub(super) peak_read: u64,
    peak_flushes: u64,
    peak_time: Duration,
    /// The pages one delete's asks may read beside the law's calls (LLP 1172.026.004 §5).
    pub(super) asks: u64,
}

impl Slices {
    pub(super) fn drain(
        &mut self,
        volume: &Volume,
        store: &mut WebStore<Volume>,
    ) -> Result<(), &'static str> {
        for _ in 0..65_536 {
            volume.serve(store);
            let prior = store.state.runs[0];
            // A call that freezes is told by the log it leaves frozen: a merge's slice
            // also runs with no flush in flight.
            let (frozen, budget) = (store.state.frozen, store.options.slice_bytes as u64);
            let flushes = 2 + u64::from(store.log.through != store.log.number);
            let before = volume.counts.get();
            let start = Instant::now();
            let more = store.maintain().unwrap();
            self.peak_time = self.peak_time.max(start.elapsed());
            let freeze = store.state.frozen != frozen && store.state.frozen.is_some();
            // A freeze writes the new log's header and the manifest. Any other call makes
            // one write: a slice's output, or a publication's manifest.
            let (flush_limit, write_limit, call_limit, writes) = if freeze {
                (
                    flushes,
                    format::UNIT + manifest::MAX_BYTES as u64,
                    7 + flushes,
                    2,
                )
            } else {
                let calls = 3 * (budget / (format::UNIT - 4)) + 11;
                (1, budget, calls.saturating_add(self.asks), 1)
            };
            let after = volume.counts.get();
            if after.writes - before.writes > writes {
                return Err(SLICE_WRITES);
            }
            let flushes = after.flushes - before.flushes;
            let written = after.written_bytes - before.written_bytes;
            let calls = after.total() - before.total();
            self.slices += 1;
            self.peak_bytes = self.peak_bytes.max(written);
            self.peak_calls = self.peak_calls.max(calls);
            self.peak_read = (self.peak_read).max(after.read_bytes - before.read_bytes);
            self.peak_flushes = self.peak_flushes.max(flushes);
            if flushes > flush_limit {
                return Err(FLUSH);
            }
            if written > write_limit {
                return Err(SLICE);
            }
            if calls > call_limit {
                return Err(SLICE_CALLS);
            }
            if prior != store.state.runs[0] {
                self.publications += 1;
            }
            if !more {
                volume.serve(store);
                return Ok(());
            }
        }
        panic!("maintenance never settled");
    }
}

fn law(rows: u32, defect: Defect, churn_all: bool) -> Result<(), &'static str> {
    let dir = Path::new("");
    let volume = Volume::new();
    // The laws of one run: the levels are off, and a freeze is owed at an eighth of the run.
    let options = Options {
        freeze_bytes: (16 * 1024).max(u64::from(rows) * LOGICAL_ROW / 8),
        freeze_entries: u64::MAX,
        freeze_extent: u64::MAX,
        ..one_run()
    };
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(dir, 1).unwrap();
    const BATCH: u32 = 1024;
    for start in (0..rows).step_by(BATCH as usize) {
        store
            .commit(
                &batch(start..rows.min(start + BATCH), 41),
                Durability::Relaxed,
            )
            .unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    let mut initial = Slices::default();
    initial.drain(&volume, &mut store)?;
    assert_eq!(initial.publications, 1);
    let actual_run = store.runs.first().unwrap();
    let blocks = u64::from(rows).div_ceil(PER_BLOCK);
    assert_eq!(
        actual_run.data_bytes(),
        u64::from(rows) * ENTRY + blocks * 4
    );
    let firsts = actual_run.blocks(&mut *store.files.borrow_mut());
    assert_eq!(firsts.len() as u64, blocks);
    let depth = actual_run.depth();
    let counts = &volume.counts;
    store.defect = defect;

    // These counts are of a warm cache, which at its default holds every page of 64,000
    // rows. The tree's own check counts the pages a cold or bounded cache reads.
    let key = rows / 2;
    store.get(&key_bytes(key)).unwrap();
    counts.set(Calls::default());
    let time = Instant::now();
    assert_eq!(store.get(&key_bytes(key)), Ok(Some(vec![41; VALUE_BYTES])));
    let point_time = time.elapsed();
    let point = counts.get();
    if point.total() != 1 || point.reads != 1 || point.read_bytes > 4096 {
        return Err(POINT);
    }

    let keys = (0..100u32)
        .map(|i| key_bytes((i * 17) % PER_BLOCK as u32 + PER_BLOCK as u32 * (i % 2)))
        .collect::<Vec<_>>();
    let keys = keys
        .iter()
        .map(|key| key.as_slice())
        .chain([&[0][..]])
        .collect::<Vec<_>>();
    store.get_many(&keys).unwrap();
    counts.set(Calls::default());
    let time = Instant::now();
    let answers = store.get_many(&keys).unwrap();
    let many_time = time.elapsed();
    assert_eq!(answers.len(), keys.len());
    assert!(answers[..100]
        .iter()
        .all(|value| value.as_deref() == Some(&[41; VALUE_BYTES])));
    assert_eq!(answers[100], None);
    let many = counts.get();
    if (many.total(), many.reads, many.read_bytes) != (2, 2, 2 * (PER_BLOCK * ENTRY + 4)) {
        return Err(BATCH_READ);
    }
    println!(
        "{rows} rows | 101 keys: {} calls, {} B, {many_time:?}",
        many.reads, many.read_bytes
    );
    counts.set(Calls::default());
    assert_eq!(
        store.get_many(&[keys[0], &[]]),
        Err(Refusal::KeyOutOfBounds { bytes: 0 })
    );
    assert_eq!(counts.get().total(), 0);

    let lower = key_bytes(key - WINDOW as u32 / 2);
    let upper = key_bytes(key + WINDOW as u32 / 2 + 1);
    let mut range_reads = 0;
    let mut range_time = Duration::ZERO;
    let window = Range {
        lo: Bound::Excluded(&lower),
        hi: Bound::Excluded(&upper),
        ..ALL
    };
    store.range(window, &mut |_, _| true).unwrap();
    for reverse in [false, true] {
        counts.set(Calls::default());
        let time = Instant::now();
        let mut visited = 0;
        let range = Range {
            lo: Bound::Excluded(&lower),
            hi: Bound::Excluded(&upper),
            limit: WINDOW as usize,
            reverse,
        };
        store
            .range(range, &mut |key_bytes, value| {
                let found = u32::from_be_bytes(key_bytes[..4].try_into().unwrap());
                assert_eq!(
                    found,
                    if reverse {
                        key + 100 - visited
                    } else {
                        key - 99 + visited
                    }
                );
                assert_eq!(value, [41; VALUE_BYTES]);
                visited += 1;
                true
            })
            .unwrap();
        range_time = range_time.max(time.elapsed());
        assert_eq!(visited, WINDOW as u32);
        let read = counts.get();
        if read.reads > WINDOW_BLOCKS
            || read.total() != read.reads
            || read.read_bytes > WINDOW_BLOCKS * (PER_BLOCK * ENTRY + 4)
        {
            return Err(RANGE);
        }
        range_reads = range_reads.max(read.reads);
    }

    println!(
        "{rows} rows | index: {blocks} blocks, depth {depth}, {:?} B held in the root and the cache",
        store.runs.first().unwrap().held()
    );
    for reverse in [false, true] {
        for (limit, visited, reads) in [(1, 1, 1), (usize::MAX, (2 * PER_BLOCK) as usize, 2)] {
            counts.set(Calls::default());
            let mut delivered = 0;
            store
                .range(
                    Range {
                        lo: Bound::Included(&firsts[0].0),
                        hi: Bound::Excluded(&firsts[2].0),
                        reverse,
                        limit,
                    },
                    &mut |_, _| {
                        delivered += 1;
                        true
                    },
                )
                .unwrap();
            assert_eq!(delivered, visited);
            assert_eq!((counts.get().total(), counts.get().reads), (reads, reads));
        }
    }

    // Give the commit work to defer, while remaining below the pressure bound.
    let trigger = options.freeze_bytes;
    let mut added = 0;
    while store.log.record_bytes <= trigger {
        let end = (added + BATCH).min(rows);
        assert!(end > added);
        store
            .commit(&batch(added..end, 41), Durability::Relaxed)
            .unwrap();
        added = end;
    }
    assert!(store.owes_work());
    counts.set(Calls::default());
    let time = Instant::now();
    store.commit(&batch(0..1, 41), Durability::Strict).unwrap();
    let strict_time = time.elapsed();
    let strict = counts.get();
    if (
        strict.lengths,
        strict.reads,
        strict.writes,
        strict.flushes,
        strict.trims,
    ) != (2, 2, 1, 1, 0)
    {
        return Err(COMMIT);
    }
    // Settle the setup writes before starting the churn's numerator.
    initial.drain(&volume, &mut store)?;

    let mut churn = Slices::default();
    let mut charged_padding = 0;
    let batch_size = if rows <= 8_000 { 64 } else { BATCH };
    let churn_time = Instant::now();
    counts.set(Calls::default());
    if churn_all {
        for start in (0..rows).step_by(batch_size as usize) {
            let before = store.log.end;
            let written = counts.get().written_bytes;
            store
                .commit(
                    &batch(start..rows.min(start + batch_size), 42),
                    Durability::Relaxed,
                )
                .unwrap();
            charged_padding +=
                (store.log.end - before).saturating_sub(counts.get().written_bytes - written);
            churn.drain(&volume, &mut store)?;
            if counts.get().written_bytes + charged_padding > 16 * u64::from(rows) * LOGICAL_ROW {
                return Err(AMPLIFICATION);
            }
        }
        assert!(churn.publications > 0);
    }
    let churn_wall = churn_time.elapsed();
    let churn_bytes = counts.get().written_bytes;
    let amplification =
        (churn_bytes + charged_padding) as f64 / (u64::from(rows) * LOGICAL_ROW) as f64;

    // Read near the ordinary rewrite threshold without starting another rewrite.
    let trigger = options.freeze_bytes;
    let extra = (trigger
        .saturating_sub(store.log.record_bytes)
        .saturating_sub(4096)
        / (ENTRY + 1))
        .min(rows.into()) as u32;
    for start in (0..extra).step_by(BATCH as usize) {
        store
            .commit(
                &batch(start..extra.min(start + BATCH), 42),
                Durability::Relaxed,
            )
            .unwrap();
    }
    let live = store.live();
    // With the levels off every run is of the newest level, and a rest leaves one or two.
    let listed: Vec<_> = store.state.runs().collect();
    assert!(listed.len() <= 2, "{listed:?}");
    directory.close(store).unwrap();
    // Both writer epochs open the same image, including the relaxed appends.
    let run_image = std::mem::take(&mut *volume.bytes.borrow_mut());
    let log_bytes = run_image[&live].len() as u64;
    // Each listed run's three reads: its header, its footer and its root.
    let three = |run: &crate::run::File| {
        let footer = &run_image[&run.number][run.length as usize - 40..];
        let root_len = u16::from_le_bytes([footer[4], footer[5]]) as usize;
        let root_at = run.length - 40 - root_len as u64;
        [(0, 16), (run.length - 40, 40), (root_at, root_len)]
    };
    let wanted: Vec<_> = listed.iter().flat_map(three).collect();
    let roots = wanted.iter().map(|read| read.1 as u64).sum::<u64>();
    println!("{rows} rows | get: {} block, {point_time:?} | range: {range_reads} blocks, {range_time:?} | strict: {} calls, {strict_time:?} | slices: {} calls to maintain, peak {} file calls, {} B, {} flush, {:?} | churn: {} cycles, {churn_bytes} B + {charged_padding} B padding, {amplification:.3} B/B, {churn_wall:?}",
        point.reads, strict.total(), churn.slices + initial.slices,
        churn.peak_calls.max(initial.peak_calls), churn.peak_bytes.max(initial.peak_bytes),
        churn.peak_flushes.max(initial.peak_flushes), churn.peak_time.max(initial.peak_time),
        churn.publications);
    let mut openings = Vec::new();
    for (epoch, image) in [(1, run_image.clone()), (2, run_image)] {
        let volume = Volume::from_files(image);
        let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
        directory.defect = defect;
        let counts = &volume.counts;
        volume.read_trace.replace(Some(Vec::new()));
        let open_time = Instant::now();
        let mut store = directory.open(dir, epoch).unwrap();
        let open_wall = open_time.elapsed();
        let open = counts.get();
        let mut run_reads = Vec::new();
        let mut replay_bytes = 0;
        for (file, offset, size) in volume.read_trace.take().unwrap() {
            if listed.iter().any(|run| run.number == file) {
                run_reads.push((offset, size));
            } else if file == live {
                replay_bytes += size as u64;
            } else if file > 1 {
                return Err(OPEN);
            }
        }
        let publish = u64::from(epoch == 2);
        let lengths = 3 + listed.len() as u64;
        if run_reads != wanted
            || replay_bytes > 2 * log_bytes
            || (open.lengths, open.writes, open.flushes) != (lengths, publish, 1 + publish)
            || open.written_bytes != publish * manifest::MAX_BYTES as u64
            || open.read_bytes > 2 * 184 + roots + 2 * log_bytes
            || open.trims > 2
        {
            return Err(OPEN);
        }
        assert_eq!(store.get(&key_bytes(0)), Ok(Some(vec![42; VALUE_BYTES])));
        let last_value = if churn_all { 42 } else { 41 };
        assert_eq!(
            store.get(&key_bytes(rows - 1)),
            Ok(Some(vec![last_value; VALUE_BYTES]))
        );
        assert_eq!(store.state.epoch, epoch);
        let [memtable, frozen] = [&store.rows, &store.frozen].map(|rows| {
            rows.range(Bound::Unbounded, Bound::Unbounded)
                .map(|(key, value)| key.len() + value.map_or(0, <[u8]>::len))
                .sum::<usize>()
        });
        let [live_held, frozen_held] = [&mut store.rows, &mut store.frozen].map(|rows| {
            let (_, freed, _) = crate::measure::measured(0, || drop(std::mem::take(rows)));
            assert_eq!(freed.calls, 0);
            assert!(freed.bytes <= 0);
            freed.bytes.unsigned_abs()
        });
        let index = store.runs.first().unwrap().held();
        println!("{rows} rows | open epoch {epoch}: {} file calls, {} B read, {} B written, {} flushes, {open_wall:?} | logs: {log_bytes} B, index: {index:?} B, live memtable: {live_held} B ({memtable} B payload), frozen: {frozen_held} B ({frozen} B payload)",
            open.total(), open.read_bytes, open.written_bytes, open.flushes);
        assert_eq!(frozen, 0);
        openings.push((open.read_bytes, memtable));
    }
    assert_eq!(openings[0], openings[1]);
    Ok(())
}

#[test]
fn web_run_cost_law() {
    for rows in [1_000, 8_000] {
        law(rows, Defect::None, rows == 1_000).unwrap();
    }
}

#[test]
#[ignore = "large retained byte-store run"]
fn hourly_web_run_cost_law() {
    for rows in [64_000, 512_000] {
        law(rows, Defect::None, true).unwrap();
    }
}

fn seeded_run_work(rows: u32) {
    for (defect, expected) in [
        (Defect::ExtraPointBlock, POINT),
        (Defect::PerKeyBlock, BATCH_READ),
        (Defect::ExtraRangeBlock, RANGE),
        (Defect::BelowBoundMaintenance, COMMIT),
        (Defect::ExtraRunReadOnOpen, OPEN),
        (Defect::OversizeSlice, SLICE),
        (Defect::WritesByBlock, SLICE_WRITES),
        (Defect::TwoFlushSlice, FLUSH),
        (Defect::ExtraTakeoverFlush, OPEN),
        (Defect::RewriteTooSoon, AMPLIFICATION),
    ] {
        // A freeze at every commit writes each small run and its joins: the mark is
        // passed once the store is some hundred commits long.
        let rows = [rows, rows.max(8_000)][usize::from(defect == Defect::RewriteTooSoon)];
        let found = law(rows, defect, true);
        assert_eq!(found, Err(expected), "{rows} rows: {expected}");
        println!("{rows} rows: {expected}");
    }
}

#[test]
fn seeded_excess_run_work() {
    seeded_run_work(1_000);
}

#[test]
#[ignore = "excess-work seeds on larger shapes"]
fn hourly_seeded_excess_run_work() {
    for rows in [8_000, 64_000] {
        seeded_run_work(rows);
    }
}
