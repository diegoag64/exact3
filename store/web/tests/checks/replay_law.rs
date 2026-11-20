//! What an open's replay does with each byte and each entry (LLP 1172.026.004 §5), counted
//! over a frozen and a live log at the bounds of the logs, at three shapes.

use super::churn::Volume;
use super::*;
use exact_store_api::Operation;
use std::time::{Duration, Instant};

const DIR: &str = "";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Shape {
    /// Strict batches of 100 entries of 84 bytes: 40 new rows and 10 rewritten ones, each
    /// a row under its primary key and an entry under a secondary key that scatters.
    Indexed,
    /// Strict commits of one row of 300 bytes, each padded to a unit.
    Strict,
    /// Strict commits of one row of 32 KiB.
    Large,
}

impl Shape {
    /// The commits of the frozen log and of the live log that bring both to the bounds:
    /// 22,500 entries, 8 MiB of extent, and 2 MiB of records.
    pub(super) fn full(self) -> [u64; 2] {
        match self {
            Shape::Indexed => [113, 112],
            Shape::Strict => [1_025, 1_022],
            Shape::Large => [33, 31],
        }
    }

    fn operations(self, commit: u64) -> Vec<Operation> {
        let wide = |tag: u8, parts: [u64; 2], length: usize| {
            let mut key = vec![tag];
            parts.iter().for_each(|part| key.extend(part.to_be_bytes()));
            key.resize(length, 7);
            key
        };
        match self {
            Shape::Indexed => {
                // A row's secondary key leads with a hash of its number.
                let scattered = |row: u64| row.wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let new = (0..40).map(|row| commit * 40 + row);
                let old = (0..10).map(|row| scattered(commit * 10 + row) % (commit * 40).max(1));
                let entries = |row: u64| {
                    let value = vec![commit as u8; 54];
                    [
                        Operation::Put(wide(1, [row, 0], 24), value.clone()),
                        Operation::Put(wide(2, [scattered(row), row], 24), value),
                    ]
                };
                new.chain(old).flat_map(entries).collect()
            }
            Shape::Strict => vec![Operation::Put(wide(1, [commit, 0], 40), vec![7; 300])],
            Shape::Large => vec![Operation::Put(
                wide(1, [commit, 0], 40),
                vec![commit as u8; 32 << 10],
            )],
        }
    }
}

type Edits = Vec<(Vec<u8>, Option<Vec<u8>>)>;

/// A closed store of a frozen log and a live log, and what its commits were.
pub(super) struct Logs {
    volume: Volume,
    options: Options,
    defect: Defect,
    /// The edits of each log in the order its records hold them.
    edits: [Edits; 2],
    model: BTreeMap<Vec<u8>, Vec<u8>>,
    /// The record bytes, the entries and the extent of both logs.
    pub(super) records: u64,
    pub(super) entries: u64,
    extent: u64,
    /// The rising runs of keys in each log's order.
    pub(super) runs: [u64; 2],
    /// What the commits that wrote the logs counted in their memtables.
    pub(super) commits: Work,
    /// The bytes of the largest record.
    largest: u64,
    /// The file reads of the last counted open.
    reads: Cell<u64>,
}

pub(super) fn written(shape: Shape, commits: [u64; 2], defect: Defect) -> Logs {
    // A freeze is owed from the first record, and maintenance is called once.
    let options = Options {
        freeze_entries: 1,
        ..Options::default()
    };
    let volume = Volume::new();
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let mut edits = [Edits::new(), Edits::new()];
    let mut model = BTreeMap::new();
    let mut largest = 0;
    for commit in 0..commits[0] + commits[1] {
        if commit == commits[0] {
            volume.serve(&store);
            store.maintain().unwrap();
            assert!(store.state.frozen.is_some(), "one call froze the log");
        }
        let batch = Batch::new(shape.operations(commit)).unwrap();
        store.commit(&batch, Durability::Strict).unwrap();
        largest = largest.max(log::measure(&batch).0);
        for (key, value) in batch.entries() {
            edits[usize::from(commit >= commits[0])]
                .push((key.to_vec(), value.map(<[u8]>::to_vec)));
            model.insert(key.to_vec(), value.unwrap().to_vec());
        }
    }
    let (records, entries) = store.replay();
    let extent = store.uncompacted() + 2 * format::UNIT;
    assert!(store.runs.is_empty(), "nothing was flushed to a run");
    let rising = |edits: &Edits| {
        let falls = edits.windows(2).filter(|pair| pair[0].0 >= pair[1].0);
        falls.count() as u64 + u64::from(!edits.is_empty())
    };
    let runs = [rising(&edits[0]), rising(&edits[1])];
    let commits = work(&store);
    Logs {
        volume,
        options,
        defect,
        edits,
        model,
        records,
        entries,
        extent,
        runs,
        commits,
        largest,
        reads: Cell::new(0),
    }
}

/// What one open counted: bytes checksummed, bytes copied, key compares, handle moves,
/// and bytes carried to the front of the window.
pub(super) type Work = [u64; 5];

impl Logs {
    fn open(&self) -> (WebStore<Volume>, Duration) {
        let mut directory = WebDirectory::with_options(self.volume.clone(), self.options).unwrap();
        directory.defect = self.defect;
        let start = Instant::now();
        let store = directory.open_checked(Path::new(DIR), 1).unwrap();
        (store, start.elapsed())
    }

    /// Opens the store, reads what the replay counted and then compares every row.
    pub(super) fn replayed(&self) -> Work {
        self.volume.counts.set(Calls::default());
        let (store, _) = self.open();
        self.reads.set(self.volume.counts.get().reads);
        assert_eq!(store.replay(), (self.records, self.entries));
        let counted = work(&store);
        let mut rows = Vec::new();
        let mut visit = |key: &[u8], value: &[u8]| {
            rows.push((key.to_vec(), value.to_vec()));
            true
        };
        store.range(ALL, &mut visit).unwrap();
        assert!(
            rows.into_iter().eq(self.model.clone()),
            "the opened store reads every row as it was last committed"
        );
        counted
    }
}

/// What both memtables of a store have counted.
fn work(store: &WebStore<Volume>) -> Work {
    std::array::from_fn(|kind| store.frozen.work[kind].get() + store.rows.work[kind].get())
}

const CHECKSUMMED: &str = "replay checksummed a byte of a record twice";
const COPIED: &str = "replay copied a byte of a record twice";
const COMPARES: &str = "replay compared more keys than a merge of its rising runs";
const MOVES: &str = "replay moved more handles than a merge of its rising runs";
const CARRIED: &str = "replay carried more in its window than a record for each read";

impl Logs {
    /// The law, each bound stated before its reading. Of R bytes of records a replay
    /// checksums at most R and copies at most R. Each read may carry the record it ends
    /// in to the front of the window: one record, its continuations and two units.
    /// A log of n entries whose keys rise in r runs is ordered in at most
    /// n (ceil(log2 r) + 1) key compares and n (ceil(log2 r) + 2) handle moves: n - 1
    /// compares find the runs, and each of ceil(log2 r) passes merges neighbours in
    /// fewer than n compares and at most n moves; gathering is n moves and the leaves
    /// are n more. Every write of a handle is a move, one a later handle supersedes too.
    fn bounds(&self, work: Work) -> [(&'static str, u64, u64); 5] {
        let carried = self.reads.get() * (self.largest * 513 / 512 + 2 * format::UNIT);
        let merged = |log: usize| {
            let passes = u64::from(self.runs[log].next_power_of_two().trailing_zeros());
            self.edits[log].len() as u64 * (passes + 1)
        };
        let ordered = merged(0) + merged(1);
        [
            (CHECKSUMMED, work[0], self.records),
            (COPIED, work[1], self.records),
            (COMPARES, work[2], ordered),
            (MOVES, work[3], ordered + self.entries),
            (CARRIED, work[4], carried),
        ]
    }

    fn refused(&self, shape: Shape) -> Vec<&'static str> {
        let bounds = self.bounds(self.replayed());
        println!(
            "replay {shape:?} R {} n {} in {:?} runs: {}",
            self.records,
            self.entries,
            self.runs,
            bounds
                .map(|(law, got, bound)| format!("{got} of {bound} ({law})"))
                .join(", ")
        );
        let over = bounds.into_iter().filter(|&(_, got, bound)| got > bound);
        over.map(|(law, _, _)| law).collect()
    }
}

const SHAPES: [Shape; 3] = [Shape::Indexed, Shape::Strict, Shape::Large];

/// The law at the bounds of the logs and at an eighth of them.
#[test]
fn web_replay_law() {
    for shape in SHAPES {
        for commits in [shape.full().map(|commits| commits / 8), shape.full()] {
            let logs = written(shape, commits, Defect::None);
            assert_eq!(logs.refused(shape), [""; 0], "{shape:?} at {commits:?}");
        }
    }
}

fn seeded(defect: Defect, shapes: &[Shape], laws: &[&str]) {
    for &shape in shapes {
        for commits in [shape.full().map(|commits| commits / 8), shape.full()] {
            let logs = written(shape, commits, defect);
            assert_eq!(logs.refused(shape), laws, "{shape:?} at {commits:?}");
        }
    }
}

#[test]
fn seeded_replay_checksums_and_copies_twice() {
    seeded(Defect::ReplayTwice, &SHAPES, &[CHECKSUMMED, COPIED]);
}

/// The replay that inserts each entry as it decodes compares log2 n keys for each, and
/// moves half a leaf of handles where keys scatter.
#[test]
fn seeded_replay_inserts_each_entry() {
    seeded(Defect::Rows(3), &[Shape::Indexed], &[COMPARES, MOVES]);
    seeded(Defect::Rows(3), &[Shape::Strict], &[COMPARES]);
}

/// A replay that copies its gathered handles before it merges them moves each once more.
#[test]
fn seeded_replay_copies_its_handles() {
    seeded(Defect::Rows(4), &SHAPES, &[MOVES]);
}

const HELD: &str = "ordering held more than the gathered handles and one merge of them";

/// What ordering one log holds beside the memtable, each bound stated before its reading.
/// The gathered handles are 24 bytes an entry in a vector that doubled, so at most 48 an
/// entry and four handles. A log of one rising run allocates nothing more. A log of r
/// runs allocates 24 bytes an entry to merge into and at most 8 bytes a run for where
/// the runs begin. Returns what was held in each of the two parts, and the law broken.
fn ordering(edits: &Edits, runs: u64, seeded: u8) -> ([u64; 2], Option<&'static str>) {
    use crate::measure::measured;
    let mut rows = Rows::default();
    rows.seeded = seeded;
    let gather = || {
        for (key, value) in edits {
            super::rows::gather(&mut rows, key, value.as_deref());
        }
    };
    let ((), gathering, _) = measured(0, gather);
    let buffers = rows.buffers.iter().map(Vec::capacity).sum::<usize>()
        + rows.buffers.capacity() * size_of::<Vec<u8>>();
    let gathered = gathering.bytes as u64 - buffers as u64;
    let (merged, merging, _) = measured(0, || rows.merged());
    let entries = edits.len() as u64;
    let bounds = [
        48 * entries + 96,
        u64::from(runs > 1) * (24 * entries + 8 * runs),
    ];
    let held = [gathered, merging.peak as u64];
    assert!(merged.len() as u64 <= entries);
    (
        (held),
        (held[0] > bounds[0] || held[1] > bounds[1]).then_some(HELD),
    )
}

/// Both logs of each shape at both sizes: what ordering held, and the laws broken.
fn orderings(seeded: u8) -> Vec<Option<&'static str>> {
    let mut refused = Vec::new();
    for shape in SHAPES {
        for commits in [shape.full().map(|commits| commits / 8), shape.full()] {
            let logs = written(shape, commits, Defect::None);
            for log in 0..2 {
                let (edits, runs) = (&logs.edits[log], logs.runs[log]);
                let (held, law) = ordering(edits, runs, seeded);
                println!(
                    "ordering {shape:?} n {} in {runs} runs: gathered {} B, merging {} B more{}",
                    edits.len(),
                    held[0],
                    held[1],
                    law.map_or(String::new(), |law| format!(" ({law})")),
                );
                refused.push(law);
            }
        }
    }
    refused
}

#[test]
fn ordering_holds_the_gathered_handles_and_one_merge_of_them() {
    assert_eq!(orderings(0), [None; 12]);
}

/// The copy is refused in every log, of one run and of many.
#[test]
fn seeded_ordering_copies_its_handles() {
    assert_eq!(orderings(4), [Some(HELD); 12]);
}

fn least(runs: usize, mut run: impl FnMut() -> Duration) -> f64 {
    let times = (0..runs).map(|_| run().as_secs_f64() * 1e3);
    times.fold(f64::INFINITY, f64::min)
}

fn timed<T>(run: impl FnOnce() -> T) -> Duration {
    let start = Instant::now();
    std::hint::black_box(run());
    start.elapsed()
}

/// A reading, printed and not asserted: the counts of a replay at the bounds of the logs
/// and where its time goes. Each stage is timed alone over the same bytes and edits, and
/// the parse is what the open takes beyond them.
#[test]
#[ignore = "hourly: the stages of a replay at the bounds of the logs"]
fn hourly_replay_stage_table() {
    for shape in [Shape::Indexed, Shape::Strict, Shape::Large] {
        let logs = written(shape, shape.full(), Defect::None);
        let [checksummed, copied, compares, moves, carried] = logs.replayed();
        let Logs {
            records,
            entries,
            extent,
            runs,
            commits,
            ..
        } = logs;
        println!(
            "commits {shape:?}: n {entries}: {} compares ({:.2} an entry), {} handle moves ({:.2} an entry)",
            commits[2],
            commits[2] as f64 / entries as f64,
            commits[3],
            commits[3] as f64 / entries as f64,
        );
        println!(
            "replay {shape:?}: L {extent} R {records} n {entries} in {} and {} rising runs: checksummed {checksummed} B ({:.3} of R), copied {copied} B ({:.3} of R) and carried {carried} B, {compares} compares ({:.2} an entry), {moves} handle moves ({:.2} an entry)",
            runs[0], runs[1],
            checksummed as f64 / records as f64,
            copied as f64 / records as f64,
            compares as f64 / entries as f64,
            moves as f64 / entries as f64,
        );
        let inserting = Logs {
            defect: Defect::Rows(3),
            ..written(shape, shape.full(), Defect::None)
        };
        let readings =
            |logs: &Logs| -> Vec<_> { (0..5).map(|_| least(7, || logs.open().1)).collect() };
        let (before, opens) = (readings(&inserting), readings(&logs));
        let (before, opens, again) = (before, opens, (readings(&inserting), readings(&logs)));
        println!("replay {shape:?} ms, five readings of the least of seven opens: inserting each entry {before:.3?} and {:.3?}, built once {opens:.3?} and {:.3?}", again.0, again.1);
        let files: Vec<Vec<u8>> = logs
            .volume
            .bytes
            .borrow()
            .values()
            .skip(2)
            .cloned()
            .collect();
        let mut span = vec![0; log::SPAN as usize];
        let read = least(7, || {
            timed(|| {
                for file in &files {
                    for part in file.chunks(log::SPAN as usize) {
                        span[..part.len()].copy_from_slice(part);
                        std::hint::black_box(&mut span);
                    }
                }
            })
        });
        let body = vec![42; records as usize];
        let checksum = least(7, || {
            timed(|| {
                let wide = format::Wide::new();
                let mut sum = format::Checksum::default();
                body.chunks(4088)
                    .for_each(|part| wide.update(&mut sum, part));
                sum.finish()
            })
        });
        let window = least(7, || {
            timed(|| [vec![0u8; log::SPAN as usize], vec![0u8; log::SPAN as usize]])
        });
        let arena = |edits: &Edits| {
            let mut rows = Rows::default();
            for (key, value) in edits {
                let buffer = rows.room(key.len() + value.as_ref().map_or(0, Vec::len));
                rows.buffers[buffer].extend(key);
                rows.buffers[buffer].extend(value.as_deref().unwrap_or_default());
            }
            rows
        };
        let copy = least(7, || timed(|| logs.edits.each_ref().map(arena)));
        let ordered = |edits: &Edits| {
            let mut rows = Rows::default();
            for (key, value) in edits {
                super::rows::gather(&mut rows, key, value.as_deref());
            }
            rows.order();
            rows
        };
        let order = least(7, || timed(|| logs.edits.each_ref().map(ordered))) - copy;
        let inserted = |edits: &Edits| {
            let mut rows = Rows::default();
            for (key, value) in edits {
                rows.apply(key, value.as_deref());
            }
            rows
        };
        let insert = least(7, || timed(|| logs.edits.each_ref().map(inserted))) - copy;
        let open = opens.iter().copied().fold(f64::INFINITY, f64::min);
        println!(
            "replay {shape:?} ms: open {opens:.3?}; alone: read {read:.3}, checksum {checksum:.3}, copy {copy:.3}, order {order:.3} (one insertion an entry {insert:.3}), window {window:.3}, parse and the rest {:.3}",
            open - read - checksum - copy - order - window,
        );
    }
}
