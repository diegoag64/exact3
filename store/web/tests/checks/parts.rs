//! What one plain maintenance call costs, by part (LLP 1172.026.004 §5): an instrument, not
//! a check. A plain call is a whole slice of a merge or of a flush that neither begins
//! nor ends its job and flushes nothing. Read with
//! `cargo test --release -p exact-store-web call_parts -- --ignored --nocapture`.
//!
//! The history is the one `store/web-host/tests/call-parts.mjs` sends the published
//! module: 64,000 rows of 300 bytes under 40-byte keys, levels a ratio of two apart so
//! that the store has three, then six commits that each put a new key beside every
//! seventh row, so no entry of a merge is dead and its inputs' keys alternate. The runs
//! of three commits are joined, the two joins are merged between levels and that output
//! is merged into the oldest run.
use super::{churn::Volume, run_law::key_bytes, *};
use exact_store_api::Operation;
use std::time::Instant;

/// Where a call's time goes. A span's time is its own: what a span inside it takes is
/// that span's, so the parts of a call add up to the call.
#[derive(Clone, Copy)]
pub(crate) enum Part {
    /// The call's routing, the writer check's own work and the publication's.
    Other,
    /// The file layer's calls. Natively they are copies to and from the model's vectors.
    Files,
    /// The checksum of a block or a page, read or written.
    Checksum,
    /// A block read: its buffer, its entries decoded and checked, its filter made again.
    Load,
    /// The merge: the least key of the inputs, which input decides, the cursors' steps.
    Merge,
    /// An entry copied into the output block and set in its filter.
    Blocks,
    /// The index: a leaf entry for each block, and the pages.
    Index,
    /// The page cache's lookups and puts.
    Cache,
    /// The least key of the inputs and which input decides: part of the merge, timed
    /// apart where the clock is fine.
    Compare,
    /// A key's six bits, set in a block's filter as it is read and as it is written.
    Filter,
    /// The delete rule's asks of the runs behind the output.
    Asks,
}

const PARTS: usize = 11;
const NAMES: [&str; PARTS] = [
    "other", "files", "checksum", "load", "merge", "blocks", "index", "cache", "compare", "filter",
    "asks",
];

struct Clock {
    part: usize,
    since: Instant,
    nanos: [u64; PARTS],
    /// The spans each part began, and all of them.
    counts: [u64; PARTS],
    spans: u64,
    /// Which spans read the clock: every part's, the first eight's as before the three
    /// that are taken an entry, or the file layer's alone, which are a few a call.
    grain: Grain,
}

#[derive(Clone, Copy, PartialEq)]
enum Grain {
    Files,
    Parts,
    Entries,
}

impl Clock {
    fn new(grain: Grain) -> Self {
        Self {
            part: Part::Other as usize,
            since: Instant::now(),
            nanos: [0; PARTS],
            counts: [0; PARTS],
            spans: 0,
            grain,
        }
    }
}

impl Clock {
    fn enter(&mut self, part: usize) -> usize {
        let now = Instant::now();
        self.nanos[self.part] += (now - self.since).as_nanos() as u64;
        self.since = now;
        std::mem::replace(&mut self.part, part)
    }
}

thread_local! {
    /// The measured thread's clock. No other test sets one, and a span without one reads
    /// no time.
    static CLOCK: RefCell<Option<Clock>> = const { RefCell::new(None) };
}

pub(crate) struct Span(Option<usize>);

pub(crate) fn span(part: Part) -> Span {
    CLOCK.with_borrow_mut(|clock| {
        let timed = |clock: &&mut Clock| match clock.grain {
            Grain::Files => matches!(part, Part::Files),
            Grain::Parts => (part as usize) < Part::Compare as usize,
            Grain::Entries => true,
        };
        Span(clock.as_mut().filter(timed).map(|clock| {
            clock.spans += 1;
            clock.counts[part as usize] += 1;
            clock.enter(part as usize)
        }))
    })
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(part) = self.0 {
            CLOCK.with_borrow_mut(|clock| clock.as_mut().map(|clock| clock.enter(part)));
        }
    }
}

thread_local! {
    /// The bytes of blocks this thread checksummed a byte a step and sixteen a step.
    static SUMMED: Cell<[u64; 2]> = const { Cell::new([0; 2]) };
}

thread_local! {
    /// The pairs of keys this thread's reads of blocks and its jobs put in order.
    static COMPARED: Cell<u64> = const { Cell::new(0) };
}

pub(crate) fn compared() {
    COMPARED.set(COMPARED.get() + 1);
}

/// The comparisons since the last taking.
pub(super) fn compares() -> u64 {
    COMPARED.take()
}

/// The two counts since the last taking.
pub(super) fn taken() -> [u64; 2] {
    SUMMED.take()
}

pub(crate) fn summed(wide: bool, bytes: usize) {
    let mut summed = SUMMED.get();
    summed[usize::from(wide)] += bytes as u64;
    SUMMED.set(summed);
}

mod burst;
mod density;

const ROWS: u32 = 64_000;
const CALLS: usize = 300;
/// The rows of the first table: 300 bytes under 40-byte keys.
const ROW: Shape = Shape {
    key: 40,
    value: 300,
};

/// The entries of a history, each a key of `key` bytes under `value` bytes.
#[derive(Clone, Copy)]
struct Shape {
    key: usize,
    value: usize,
}

impl Shape {
    /// The entries that take the bytes of `rows` rows of the first table.
    fn entries(self, rows: u32) -> u32 {
        (u64::from(rows) * 346 / (6 + self.key + self.value) as u64) as u32
    }
}
const KINDS: [&str; 4] = [
    "a join of three runs",
    "a merge between levels",
    "a rewrite of the oldest run",
    "a flush of the frozen memtable to a run of its own",
];

/// One plain call: its nanoseconds, its file calls and bytes, the pace's nanoseconds
/// behind it, and its parts where the clock ran.
#[derive(Clone, Copy, Default)]
struct Call {
    whole: u64,
    pace: u64,
    calls: [u64; 3],
    parts: [u64; PARTS],
    counts: [u64; PARTS],
    spans: u64,
    /// The pairs of keys the call put in order and the bytes it summed sixteen a step.
    ordered: u64,
    summed: u64,
}

/// A put of the shape's value for each of `rows`, under the row's key with `mark` in its
/// fifth byte: a key of its own beside the row's where `mark` is not zero.
fn puts(rows: impl Iterator<Item = u32>, mark: u8, shape: Shape) -> Batch {
    let put = |row| {
        let mut key = key_bytes(row);
        key[4] = mark;
        Operation::Put(key[..shape.key].to_vec(), vec![mark; shape.value])
    };
    Batch::new(rows.map(put)).unwrap()
}

/// Maintenance to rest, with each plain call of a merge kept under its kind.
fn rest(
    volume: &Volume,
    store: &mut WebStore<Volume>,
    probed: Option<Grain>,
    found: &mut [Vec<Call>; 4],
) {
    let slice = store.options.slice_bytes as u64;
    loop {
        volume.serve(store);
        let job = match (&store.rewrite, &store.merge) {
            (None, Some(merge)) if merge.offset > 0 => Some((merge.file, merge.job)),
            (Some(flush), None) if flush.offset > 0 => Some((flush.file, flush.job)),
            _ => None,
        };
        let runs = store.runs.len();
        let before = volume.counts.get();
        if let Some(grain) = probed {
            CLOCK.set(Some(Clock::new(grain)));
        }
        compares();
        taken();
        let start = Instant::now();
        let more = store.maintain().unwrap();
        let whole = start.elapsed().as_nanos() as u64;
        let (ordered, [_, summed]) = (compares(), taken());
        let clock = CLOCK.take().map(|mut clock| {
            clock.enter(0);
            clock
        });
        let start = Instant::now();
        let pace = store.written();
        let pace = (start.elapsed().as_nanos() as u64, pace.owes).0;
        let after = volume.counts.get();
        let plain = after.written_bytes - before.written_bytes == slice
            && after.flushes == before.flushes
            && [&store.rewrite, &store.merge]
                .iter()
                .any(|flying| flying.as_ref().map(|flying| flying.file) == job.map(|job| job.0));
        if let Some((_, job)) = job.filter(|_| plain) {
            let kind = match (job.to - job.from, job.to == runs) {
                (0, _) => 3,
                (3, _) => 0,
                (2, false) => 1,
                (2, true) => 2,
                other => panic!("a merge of {other:?}"),
            };
            found[kind].push(Call {
                whole,
                pace,
                calls: [
                    after.reads - before.reads,
                    after.writes - before.writes,
                    after.lengths - before.lengths,
                ],
                parts: clock.as_ref().map_or([0; PARTS], |clock| clock.nanos),
                counts: clock.as_ref().map_or([0; PARTS], |clock| clock.counts),
                ordered,
                summed,
                spans: clock.map_or(0, |clock| clock.spans),
            });
        }
        if !more {
            return volume.serve(store);
        }
    }
}

/// The history over entries of `shape` that take the bytes of the first table's rows. The
/// log's bounds in entries are lifted, so the jobs are the same at any shape.
fn history(probed: Option<Grain>, shape: Shape) -> ([Vec<Call>; 4], Volume) {
    let volume = Volume::new();
    let options = Options {
        level_ratio: NonZeroU64::new(2).unwrap(),
        freeze_entries: u64::MAX,
        replay_entries: u64::MAX,
        ..Options::default()
    };
    // Sixty-four commits, as the first table's: each fourth leaves the log empty.
    let step = shape.entries(1_000);
    let rows = step * (ROWS / 1_000);
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(Path::new(""), 1).unwrap();
    let mut found: [Vec<Call>; 4] = Default::default();
    for start in (0..rows).step_by(step as usize) {
        let batch = puts(start..rows.min(start + step), 0, shape);
        store.commit(&batch, Durability::Relaxed).unwrap();
        rest(&volume, &mut store, None, &mut Default::default());
    }
    for round in 0..6 {
        let rows = (0..rows).filter(|row| row % 7 == round);
        store
            .commit(&puts(rows, 1 + round as u8, shape), Durability::Strict)
            .unwrap();
        rest(&volume, &mut store, probed, &mut found);
    }
    drop(store);
    (found, volume)
}

/// What one span costs the clocked thread, in nanoseconds.
fn span_cost() -> f64 {
    CLOCK.set(Some(Clock::new(Grain::Entries)));
    let start = Instant::now();
    (0..1_000_000).for_each(|_| drop(span(Part::Other)));
    CLOCK.take();
    start.elapsed().as_nanos() as f64 / 1_000_000.0
}

fn at(sorted: &[u64], part: usize) -> f64 {
    sorted[(sorted.len() * part / 100).min(sorted.len() - 1)] as f64 / 1_000.0
}

fn sorted(calls: &[Call], field: impl Fn(&Call) -> u64) -> Vec<u64> {
    let mut values: Vec<u64> = calls.iter().map(field).collect();
    values.sort_unstable();
    values
}

/// The table: for each kind the whole call with no clock, then each part's share with it.
#[test]
#[ignore = "an instrument: a table of one plain maintenance call by part, natively"]
fn call_parts() {
    let (plain, volume) = history(None, ROW);
    if let Some(dir) = std::env::var_os("EXACT_STORE_PARTS_DUMP") {
        for (file, bytes) in volume.bytes.borrow().iter() {
            std::fs::write(Path::new(&dir).join(file.to_string()), bytes).unwrap();
        }
    }
    let (probed, _) = history(Some(Grain::Parts), ROW);
    let cost = span_cost();
    println!("native, one plain call of maintenance by part, in microseconds ({ROWS} rows)");
    for kind in 0..4 {
        let (plain, probed) = (&plain[kind], &probed[kind]);
        assert!(
            plain.len() >= CALLS && probed.len() >= CALLS,
            "{}: {} plain calls",
            KINDS[kind],
            plain.len()
        );
        let (plain, probed) = (&plain[..CALLS], &probed[..CALLS]);
        let whole = sorted(plain, |call| call.whole);
        let pace = sorted(plain, |call| call.pace);
        let calls = |at: usize| sorted(plain, |call| call.calls[at])[CALLS / 2];
        println!(
            "{}: {CALLS} calls, whole {:.1} at the median and {:.1} at the 95th; {} reads, {} \
             writes and {} lengths; the pace behind it {:.2} and {:.2}",
            KINDS[kind],
            at(&whole, 50),
            at(&whole, 95),
            calls(0),
            calls(1),
            calls(2),
            at(&pace, 50),
            at(&pace, 95),
        );
        let sum: u64 = probed.iter().flat_map(|call| call.parts).sum();
        for (part, name) in NAMES.iter().enumerate().take(Part::Compare as usize) {
            let values = sorted(probed, |call| call.parts[part]);
            let share = values.iter().sum::<u64>() as f64 * 100.0 / sum as f64;
            println!(
                "  {name:9} {:7.1} {:7.1}   {share:5.1} in 100",
                at(&values, 50),
                at(&values, 95)
            );
        }
        let spans = sorted(probed, |call| call.spans)[CALLS / 2];
        let clocked = sorted(probed, |call| call.whole);
        println!(
            "  with the clock {:.1} and {:.1}: {spans} spans a call at {cost:.0} ns each",
            at(&clocked, 50),
            at(&clocked, 95)
        );
    }
}
