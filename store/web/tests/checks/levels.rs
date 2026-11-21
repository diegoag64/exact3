//! The laws of the policy (LLP 1172.026.004 §5): the log is bounded by constants, a flush
//! joins the newest level and is never behind a merge, and a store of any size opens,
//! writes and reads within stated counts.

use super::churn::Volume;
use super::*;
use exact_store_api::Operation;
use std::time::Instant;

const KEY: usize = 40;
const VALUE: usize = 300;
const LOGICAL: u64 = (KEY + VALUE) as u64;
const DIR: &str = "";
/// Maintenance to idle after each commit.
const SETTLED: u32 = u32::MAX;

const OPEN: &str = "an open read or allocated more than its logs and three reads a run";
const LOG: &str = "the live log passed its bound";
const WAIT: &str = "a freeze that was owed waited longer than one flush";
const BUSY: &str = "a commit was refused as busy at a rate maintenance keeps up with";
const WRITTEN: &str = "more than 16 bytes were written for a logical byte";
const READS: &str = "a get read more than its block and the filters' false positives";
const REPLAY: &str = "a stop would leave an open more to replay than the bound";
const LIST: &str = "the list held more than six runs or the store more than twelve files";

fn key(row: u32) -> Vec<u8> {
    let mut key = row.to_be_bytes().to_vec();
    key.resize(KEY, 7);
    key
}

/// Every bound of the log and the first level at a thirty-second, so that a store of a
/// few megabytes has three levels and merges between them.
pub(super) fn scaled() -> Options {
    let full = Options::default();
    Options {
        freeze_bytes: full.freeze_bytes / 32,
        freeze_entries: full.freeze_entries / 32,
        freeze_extent: full.freeze_extent / 32,
        level_bytes: full.level_bytes / 32,
        replay_bytes: full.replay_bytes / 32,
        replay_entries: full.replay_entries / 32,
        ..full
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Shape {
    /// Batches of 100 rows over scattered keys, every twentieth strict.
    Scattered,
    /// The same batches in key order.
    Sorted,
    /// The scattered batches back to back, faster than one call a commit can flush.
    Burst,
    /// The sustained rate: twenty strict commits of one row for two such batches.
    Sustained,
    /// Strict commits of one row.
    Single,
}

struct Rig {
    store: WebStore<Volume>,
    volume: Volume,
    cadence: u32,
    busy: u64,
    logical: u64,
    padding: u64,
    waited: u64,
    peak: Peak,
}

/// The most of each thing a history held at once.
#[derive(Clone, Copy, Debug, Default)]
struct Peak {
    runs: usize,
    files: usize,
    live: u64,
    records: u64,
    logs: u64,
    waited: u64,
    /// The most an open would have replayed after a stop: bytes of records, and entries.
    replay: (u64, u64),
}

impl Rig {
    fn new(options: Options, cadence: u32, defect: Defect) -> Self {
        let volume = Volume::new();
        let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
        directory.defect = defect;
        let store = directory.open(Path::new(DIR), 1).unwrap();
        Self {
            store,
            volume,
            cadence,
            busy: 0,
            logical: 0,
            padding: 0,
            waited: 0,
            peak: Peak::default(),
        }
    }

    fn note(&mut self) {
        let files = self.volume.bytes.borrow().range(2..).count();
        let peak = &mut self.peak;
        peak.files = peak.files.max(files);
        peak.runs = peak.runs.max(self.store.runs.len());
        peak.live = peak.live.max(self.store.log.end - format::UNIT);
        peak.records = peak.records.max(self.store.log.record_bytes);
        peak.logs = peak.logs.max(self.store.uncompacted());
        let (bytes, entries) = self.store.replay();
        peak.replay = (peak.replay.0.max(bytes), peak.replay.1.max(entries));
        peak.waited = peak.waited.max(self.waited);
    }

    /// One maintenance call with the file requests served, and whether more is owed.
    /// A call made while a freeze is owed that does not freeze is a call the log waited.
    fn call(&mut self) -> bool {
        self.volume.serve(&self.store);
        let (due, log) = (self.store.freeze_due(), self.store.state.log);
        let more = self.store.maintain().unwrap();
        self.waited = if due && self.store.state.log == log {
            self.waited + 1
        } else {
            0
        };
        self.note();
        more
    }

    fn commit(&mut self, rows: impl Iterator<Item = u32>, value: u8, strict: bool) {
        let puts: Vec<_> = rows
            .map(|row| Operation::Put(key(row), vec![value; VALUE]))
            .collect();
        self.logical += puts.len() as u64 * LOGICAL;
        let batch = Batch::new(puts).unwrap();
        let mode = if strict {
            Durability::Strict
        } else {
            Durability::Relaxed
        };
        loop {
            let (end, records) = (self.store.log.end, self.store.log.record_bytes);
            match self.store.commit(&batch, mode) {
                Ok(()) => {
                    let charged = self.store.log.end - end;
                    self.padding += charged - (self.store.log.record_bytes - records);
                    break;
                }
                Err(Refusal::Busy) => {
                    self.busy += 1;
                    self.call();
                }
                Err(refusal) => panic!("a commit was refused: {refusal:?}"),
            }
        }
        self.note();
        for _ in 0..self.cadence {
            if !self.call() {
                break;
            }
        }
    }

    /// Writes each of `rows` rows once in `shape`, and at each new length of the list
    /// holds the reads to their law.
    fn pass(&mut self, rows: u32, shape: Shape, value: u8, read: bool) -> Result<(), &'static str> {
        let row = |at: u32| match shape {
            Shape::Sorted => at,
            _ => ((u64::from(at) * 1_000_003) % u64::from(rows)) as u32,
        };
        let (mut at, mut commit, mut longest) = (0, 0u32, self.store.runs.len());
        while at < rows {
            let width = match shape {
                Shape::Single => 1,
                Shape::Sustained if commit % 22 < 20 => 1,
                _ => 100.min(rows - at),
            };
            let strict = width == 1 || commit % 20 == 19;
            self.commit((at..at + width).map(row), value, strict);
            (at, commit) = (at + width, commit + 1);
            if read && self.store.runs.len() > longest {
                longest = self.store.runs.len();
                self.reads(rows)?;
            }
            // A history far over the mark is refused without being finished.
            if self.cadence == SETTLED && self.logical > 1 << 20 && self.written() > 32.0 {
                return Err(WRITTEN);
            }
        }
        Ok(())
    }

    fn written(&self) -> f64 {
        (self.volume.counts.get().written_bytes + self.padding) as f64 / self.logical as f64
    }

    fn settle(&mut self) {
        while self.call() {}
        self.volume.serve(&self.store);
    }

    /// The get law through the list as it stands: with the pages held, a key a run holds
    /// reads one block of the run that answers and one more only where a filter of a
    /// newer run passes it, under 2 in 100 of the runs passed, and a key no run holds
    /// reads only so. A range of every row reads no block twice.
    fn reads(&mut self, rows: u32) -> Result<(), &'static str> {
        let runs = self.store.runs.len() as u64;
        let sample: Vec<_> = (0..rows).step_by((rows as usize / 1_000).max(1)).collect();
        let absent = |row: &u32| [key(*row), vec![9]].concat();
        let ends: Vec<_> = (self.store.runs.iter())
            .map(|run| (run.file.number, run.data_bytes() + 16))
            .collect();
        let blocks = |volume: &Volume| {
            let trace = volume.read_trace.replace(Some(Vec::new())).unwrap();
            let block = |read: &&(FileNumber, u64, usize)| {
                ends.iter()
                    .any(|&(file, end)| file == read.0 && read.1 < end)
            };
            trace.iter().filter(block).count() as u64
        };
        for warm in [true, false] {
            self.volume.read_trace.replace(Some(Vec::new()));
            let mut found = 0;
            for row in &sample {
                let held = self
                    .store
                    .rows
                    .get(&key(*row))
                    .or(self.store.frozen.get(&key(*row)));
                found += u64::from(held.is_none() && self.store.get(&key(*row)).unwrap().is_some());
            }
            let hits = blocks(&self.volume);
            for row in &sample {
                assert_eq!(self.store.get(&absent(row)), Ok(None));
            }
            let misses = blocks(&self.volume);
            let asked = sample.len() as u64;
            // Two in a hundred of the runs passed, and four reads for a small sample.
            let most = |passed: u64| passed / 50 + 4;
            if !warm {
                println!("reads: {runs} runs | {found} gets read {hits} blocks | {asked} absent keys read {misses} blocks");
                if hits < found
                    || hits > found + most(found * (runs - 1))
                    || misses > most(asked * runs)
                {
                    return Err(READS);
                }
            }
        }
        self.volume.read_trace.replace(Some(Vec::new()));
        let mut seen = 0;
        self.store
            .range(ALL, &mut |_, _| {
                seen += 1;
                true
            })
            .unwrap();
        let mut trace = self.volume.read_trace.take().unwrap();
        let reads = trace.len();
        trace.sort();
        trace.dedup();
        if trace.len() != reads || seen == 0 {
            return Err(READS);
        }
        Ok(())
    }

    /// What an open costs once maintenance owes nothing and six small commits are in the
    /// log: the reads and bytes of the logs and manifests, whether each listed run was
    /// read three times within 4,152 bytes, the allocations, the bytes held and the flushes.
    fn open(mut self, options: Options) -> Opened {
        // Every record is flushed first, so the logs of each size are the six commits.
        self.store.options.freeze_bytes = 0;
        self.settle();
        self.store.options = options;
        for commit in 0..6 {
            self.commit(
                (commit * 10..commit * 10 + 10).map(|row| row),
                43,
                commit == 5,
            );
            self.store.maintain().unwrap();
        }
        let space = self.store.space().unwrap();
        let runs: Vec<_> = self.store.runs.iter().map(|run| run.file.number).collect();
        let (volume, peak) = (self.volume.clone(), self.peak);
        drop(self.store);
        let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
        volume.read_trace.replace(Some(Vec::new()));
        let before = volume.counts.get();
        let (store, allocation, time) =
            crate::measure::measured(0, || directory.open(Path::new(DIR), 1).unwrap());
        let after = volume.counts.get();
        let trace = volume.read_trace.take().unwrap();
        let whole = runs.iter().all(|run| {
            let sizes: Vec<_> = (trace.iter().filter(|read| read.0 == *run))
                .map(|read| read.2)
                .collect();
            sizes.len() == 3 && sizes.iter().sum::<usize>() <= 4_152
        });
        let rest = trace.iter().filter(|read| !runs.contains(&read.0));
        assert_eq!(store.get(&key(0)), Ok(Some(vec![43; VALUE])));
        let disk = volume.bytes.borrow().values().map(Vec::len).sum::<usize>() as u64;
        Opened {
            runs: runs.len(),
            reads: rest.clone().count(),
            bytes: rest.map(|read| read.2 as u64).sum(),
            whole,
            allocations: allocation.calls,
            held: allocation.bytes,
            flushes: after.flushes - before.flushes,
            written: after.written_bytes - before.written_bytes,
            time,
            disk,
            space,
            peak,
        }
    }
}

#[derive(Debug)]
struct Opened {
    runs: usize,
    reads: usize,
    bytes: u64,
    whole: bool,
    allocations: usize,
    held: isize,
    flushes: u64,
    written: u64,
    time: std::time::Duration,
    disk: u64,
    space: Space,
    peak: Peak,
}

/// A store loaded from empty to `rows` rows and then churned once over, in `shape`, with
/// `cadence` maintenance calls a commit, each law asserted as it goes.
fn history(
    rows: u32,
    shape: Shape,
    options: Options,
    cadence: u32,
    defect: Defect,
) -> Result<Opened, &'static str> {
    let start = Instant::now();
    let mut rig = Rig::new(options, cadence, defect);
    rig.pass(rows, shape, 41, false)?;
    let (load, busy_load) = (rig.written(), rig.busy);
    (rig.logical, rig.padding, rig.busy) = (0, 0, 0);
    rig.volume.counts.set(Calls::default());
    rig.pass(rows, shape, 42, true)?;
    let (churn, busy) = (rig.written(), rig.busy);
    let peak = rig.peak;
    let name = if options.level_bytes == Options::default().level_bytes {
        "default"
    } else {
        "scaled"
    };
    println!("{rows} rows, {shape:?}, {name} bounds, {cadence} calls a commit | written for a logical byte: {load:.2} from empty, {churn:.2} in churn | refused busy: {busy_load} from empty, {busy} in churn | {peak:?} | {:?}", start.elapsed());
    // One flush: the frozen log, with what arrived while the flush before it ran, and
    // the newest level, at a slice a call, with its freeze, publication and reclaim.
    let flush = 2 * (options.freeze_bytes + options.level_bytes) / options.slice_bytes as u64 + 16;
    let crossing = 100 * (LOGICAL + 6) + 32 + format::UNIT;
    if peak.runs > manifest::MAX_RUNS || peak.files > 12 {
        return Err(LIST);
    }
    if peak.logs > options.backpressure_bytes + crossing {
        return Err(LOG);
    }
    // A stop at any point leaves an open at most the bound to replay, in bytes of
    // records and in entries, and the empty record of one flush. A batch over the bound
    // is admitted alone, and no batch here is over it.
    let over = log::RECORD_OVERHEAD as u64;
    if peak.replay.0 > options.replay_bytes.saturating_add(over)
        || peak.replay.1 > options.replay_entries
    {
        return Err(REPLAY);
    }
    // At the sustained rate both logs hold less: the freeze's bound, the batch that
    // crosses it, and what arrives while one flush runs.
    if shape == Shape::Sustained && peak.replay.0 > 2 * options.freeze_bytes + crossing {
        return Err(REPLAY);
    }
    if matches!(shape, Shape::Sustained | Shape::Single) && peak.waited > flush {
        return Err(WAIT);
    }
    // Only batches back to back, faster than a call a commit flushes, are refused as busy.
    if shape != Shape::Burst && busy_load + busy != 0 {
        return Err(BUSY);
    }
    // The live log passes its bound by the batch that crosses it, and by what arrives
    // while one flush runs: less than the bound again. At one call a commit a merge in
    // a full list runs ahead of the freeze, and only the hard bound holds.
    if !matches!(shape, Shape::Burst | Shape::Single)
        && (peak.records > 2 * options.freeze_bytes + crossing
            || peak.live > options.freeze_extent + options.freeze_bytes + crossing)
    {
        return Err(LOG);
    }
    if matches!(shape, Shape::Scattered | Shape::Sorted) && load.max(churn) > 16.0 {
        return Err(WRITTEN);
    }
    let live = u64::from(rows) * LOGICAL;
    let opened = rig.open(options);
    println!("{rows} rows | open: {} runs, {} reads and {} B of logs and manifests, {} allocations, {} B held, {} flushes, {:?} | settled disk {} B / live {live} B = {:.3}, space {:?}",
        opened.runs, opened.reads, opened.bytes, opened.allocations, opened.held, opened.flushes, opened.time, opened.disk, opened.disk as f64 / live as f64, opened.space);
    if !opened.whole || opened.written != 0 || opened.flushes > 1 {
        return Err(OPEN);
    }
    Ok(opened)
}

/// For equal logs an open reads the same and allocates the same at every size, but for
/// three reads, at most two allocations and a root of at most 4,200 bytes for each run.
fn opens_equal(opened: &[Opened]) -> Result<(), &'static str> {
    let first = &opened[0];
    for open in opened {
        let more = open.runs.saturating_sub(first.runs);
        if (open.reads, open.bytes, open.flushes) != (first.reads, first.bytes, first.flushes)
            || open.allocations > first.allocations + 2 * more
            || open.held > first.held + 4_200 * open.runs as isize
        {
            return Err(OPEN);
        }
    }
    Ok(())
}

fn law(sizes: &[u32], shapes: &[(Shape, u32)], options: Options) {
    for &(shape, cadence) in shapes {
        let opened: Vec<_> = (sizes.iter())
            .map(|&rows| history(rows, shape, options, cadence, Defect::None).unwrap())
            .collect();
        opens_equal(&opened).unwrap();
    }
}

#[test]
#[ignore = "hourly: three shapes at 2,000 and 16,000 rows"]
fn a_store_under_the_policy_keeps_its_laws_at_every_size() {
    let shapes = [
        (Shape::Scattered, SETTLED),
        (Shape::Burst, 1),
        (Shape::Sustained, 8),
    ];
    law(&[2_000, 16_000], &shapes, scaled());
}

#[test]
#[ignore = "hourly: each shape at 8,000, 64,000 and 512,000 rows"]
fn hourly_a_store_under_the_policy_keeps_its_laws_at_every_size() {
    let shapes = [
        (Shape::Scattered, SETTLED),
        (Shape::Sorted, SETTLED),
        (Shape::Burst, 1),
        (Shape::Sustained, 8),
        (Shape::Single, 1),
    ];
    law(&[8_000, 64_000, 512_000], &shapes, Options::default());
}

#[test]
#[ignore = "hourly: grouped commits at a million rows"]
fn hourly_a_store_of_a_million_rows_keeps_its_laws() {
    // The mark is kept through a million rows and not far past it: 64,000 rows under the
    // scaled bounds, the shape of two million under the default, write 15.97 bytes for a
    // logical byte from empty and 20.75 in churn.
    let shapes = [(Shape::Scattered, SETTLED), (Shape::Sorted, SETTLED)];
    law(&[64_000, 1_000_000], &shapes, Options::default());
}

/// Each seed is refused by its own law: a freeze bound that follows the run by the log's,
/// a merge that blocks a flush by the wait's, a level that never merges down by the bytes
/// written, a get that reads no filter by the reads', and logs bounded by their extent
/// alone by the replay's.
#[test]
#[ignore = "hourly: seeded policies at 16,000 rows"]
fn seeded_policies_are_refused_by_their_laws() {
    let found = |rows, shape, options, cadence, defect| {
        history(rows, shape, options, cadence, defect).map(drop)
    };
    // The freeze's bound is judged with the replay bound out of its way: under that
    // bound the same seed is commits refused as busy while the log waits for its freeze.
    let late = |rows, options| {
        found(
            rows,
            Shape::Scattered,
            options,
            SETTLED,
            Defect::FreezeByRun,
        )
    };
    assert_eq!(late(16_000, by_extent(scaled())), Err(LOG));
    assert_eq!(late(16_000, scaled()), Err(BUSY));
    // Where an eighth of what the list holds stays near the bound, that seed keeps
    // every law.
    assert_eq!(late(500, scaled()), Ok(()));
    assert_eq!(
        found(
            16_000,
            Shape::Sustained,
            scaled(),
            8,
            Defect::MergeBlocksFlush
        ),
        Err(WAIT)
    );
    assert_eq!(
        found(
            16_000,
            Shape::Scattered,
            scaled(),
            SETTLED,
            Defect::NeverMergesDown
        ),
        Err(WRITTEN)
    );
    assert_eq!(
        found(
            16_000,
            Shape::Scattered,
            scaled(),
            SETTLED,
            Defect::NoFilter
        ),
        Err(READS)
    );
    let burst = |defect| found(16_000, Shape::Burst, scaled(), 1, defect);
    assert_eq!(burst(Defect::ReplayByExtent), Err(REPLAY));
}

/// The replay bound counts what an open reads (W10). Batches back to back, with no
/// maintenance call but what a refused commit makes, are stopped wherever the logs are
/// too full for the next: the store opened on those files replays the records and entries
/// the bound counted, within the bound, at a small store and at one eight times it. A batch over the bound is
/// admitted alone and replayed alone.
#[test]
fn an_open_after_a_stop_replays_at_most_the_bound() {
    stops_replay_the_bound(&[2_000]);
}

#[test]
#[ignore = "hourly: an open after each stop of 16,000 rows sent back to back"]
fn hourly_an_open_after_a_stop_replays_at_most_the_bound() {
    stops_replay_the_bound(&[16_000]);
}

fn stops_replay_the_bound(sizes: &[u32]) {
    let options = scaled();
    for &rows in sizes {
        let mut rig = Rig::new(options, 0, Defect::None);
        let (mut stops, mut most) = (0, (0, 0));
        let batch = (100 * (LOGICAL + 6) + log::RECORD_OVERHEAD as u64, 100);
        for at in (0..rows).step_by(100) {
            rig.commit(at..at + 100, 41, false);
            if !rig.store.replay_over(batch) {
                continue;
            }
            let held = rig.store.replay();
            let directory = WebDirectory::with_options(rig.volume.clone(), options).unwrap();
            drop(rig.store);
            rig.store = directory.open(Path::new(DIR), 1).unwrap();
            assert_eq!(
                rig.store.replay(),
                held,
                "an open replayed what the bound counted"
            );
            assert!(held.0 <= options.replay_bytes && held.1 <= options.replay_entries);
            (stops, most) = (stops + 1, (most.0.max(held.0), most.1.max(held.1)));
        }
        println!("{rows} rows back to back: {stops} stops at full logs, at most {} B of records and {} entries replayed, bound {} B and {}",
            most.0, most.1, options.replay_bytes, options.replay_entries);
        assert!(stops >= rows / 1_000 && most.0 > options.replay_bytes / 2);
        // One batch over the bound, after a small one: it waits for the logs to empty.
        rig.settle();
        rig.commit(0..1, 44, false);
        rig.commit(0..400, 45, false);
        let (bytes, entries) = rig.store.replay();
        assert!(
            bytes > options.replay_bytes && entries == 400,
            "{bytes} B, {entries} entries"
        );
    }
}
