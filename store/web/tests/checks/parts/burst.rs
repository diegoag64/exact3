//! The mark's burst by job (LLP 1172.026.004 §3 and §5): an instrument, not a check. Over
//! a store of the marks' rows at rest, 300 strict batches of 100 appended rows, each row
//! with three scattered index entries and an outbox entry, three times over. Read with
//! `cargo test --release -p exact-store-web burst_parts -- --ignored --nocapture`.
//!
//! Two tables. The blocks of each job's inputs that no key of another input falls in,
//! by table and by job, with the entries and the bytes they hold: such a block could
//! be carried into the output unread. And the calls that flush a file, by kind: the
//! flushes each makes and the bytes written to the file since its last flush.
//!
//! The pace here is the engine's alone: behind each batch, calls while work is owed, at
//! most `CALLS`. The worker's debt is the host's, so the flushing calls on one waiting
//! batch's path are read in its model (`store/web-host/tests/pool/burst.rs`).
use super::super::churn::FlushTrace;
use super::*;
use crate::format::decode_entry;
use exact_store_api::Bound;
use std::collections::BTreeMap;

const CALLS: usize = 32;
const BATCHES: u64 = 300;

/// A batch of 100 rows of the marks from `from`, as the host's model commits them.
fn batch(from: u64) -> Batch {
    let row = |row: u64| {
        let index = move |index: u8| {
            let scattered = (3 * row + u64::from(index) + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let key = [
                &[b'i' + index][..],
                &scattered.to_be_bytes(),
                &row.to_be_bytes(),
            ];
            Operation::Put(key.concat(), Vec::new())
        };
        let outbox = [&b"o"[..], &row.to_be_bytes()].concat();
        [Operation::Put(
            format!("{row:040}").into_bytes(),
            vec![row as u8; 300],
        )]
        .into_iter()
        .chain((0..3).map(index))
        .chain([Operation::Put(outbox, Vec::new())])
    };
    Batch::new((from..from + 100).flat_map(row)).unwrap()
}

/// A job's kind, from its inputs in the list as it begins.
fn kind(store: &WebStore<Volume>, job: Job) -> &'static str {
    let inputs = &store.runs[job.from..job.to];
    match (job.frozen, inputs.len(), job.to == store.runs.len()) {
        (true, 0, _) => "a flush to a run of its own",
        (true, _, _) => "a flush that takes runs with it",
        (false, _, _) if inputs.iter().all(|run| store.level(run) == 0) => "a join",
        (false, _, true) => "a rewrite of the oldest run",
        (false, _, false) => "a merge between levels",
    }
}

/// One input's keys in order, in one buffer, and its blocks: the first and last key's
/// places, the entries, the bytes and whether one is a delete.
#[derive(Default)]
struct Input {
    keys: Vec<u8>,
    ends: Vec<usize>,
    blocks: Vec<(usize, usize, u64, bool)>,
}

impl Input {
    fn key(&self, at: usize) -> &[u8] {
        let from = at.checked_sub(1).map_or(0, |before| self.ends[before]);
        &self.keys[from..self.ends[at]]
    }

    /// Whether a key of this input lies from `low` to `high`.
    fn holds(&self, low: &[u8], high: &[u8]) -> bool {
        let (mut from, mut to) = (0, self.ends.len());
        while from < to {
            let middle = (from + to) / 2;
            if self.key(middle) < low {
                from = middle + 1;
            } else {
                to = middle;
            }
        }
        from < self.ends.len() && self.key(from) <= high
    }

    fn push(&mut self, key: &[u8]) {
        self.keys.extend(key);
        self.ends.push(self.keys.len());
    }
}

/// The blocks of a kind of job and of a table: all of them and those that could be
/// carried, each as blocks, entries and bytes.
type Share = [[u64; 3]; 2];

fn table(key: &[u8]) -> &'static str {
    match key[0] {
        b'0' => "rows",
        b'o' => "outbox",
        _ => "index",
    }
}

/// Reads the inputs of the job that has just begun and adds their blocks to `shares`.
fn inputs(
    store: &mut WebStore<Volume>,
    volume: &Volume,
    job: Job,
    shares: &mut BTreeMap<(&'static str, &'static str), Share>,
) {
    let name = kind(store, job);
    let oldest = !job.frozen && job.to == store.runs.len();
    let mut inputs = Vec::new();
    if job.frozen {
        let mut input = Input::default();
        let edits = store.frozen.range(Bound::Unbounded, Bound::Unbounded);
        edits.for_each(|(key, _)| input.push(key));
        inputs.push(input);
    }
    for run in &store.runs[job.from..job.to] {
        let (mut input, mut at) = (Input::default(), 16);
        let bytes = volume.bytes.borrow();
        let file = &bytes[&run.file.number];
        for (_, length) in run.blocks(store.files.get_mut()) {
            let block = &file[at..at + length as usize];
            let (mut left, first) = (&block[..block.len() - 4], input.ends.len());
            let mut delete = false;
            while let Some((key, value)) = decode_entry(&mut left) {
                input.push(key);
                delete |= value.is_none();
            }
            input
                .blocks
                .push((first, input.ends.len() - 1, u64::from(length), delete));
            at += length as usize;
        }
        inputs.push(input);
    }
    for (at, input) in inputs.iter().enumerate() {
        for &(first, last, bytes, delete) in &input.blocks {
            let (low, high) = (input.key(first), input.key(last));
            let other = |(other, input): (usize, &Input)| other != at && input.holds(low, high);
            let carried = !inputs.iter().enumerate().any(other) && !(oldest && delete);
            let share = shares.entry((name, table(low))).or_default();
            let block = [1, (last - first + 1) as u64, bytes];
            for whole in share.iter_mut().take(1 + usize::from(carried)) {
                (0..3).for_each(|field| whole[field] += block[field]);
            }
        }
    }
    // A frozen memtable has no blocks: its entries are the job's, and none is carried.
    if job.frozen && job.to > job.from {
        let edits = store.frozen.range(Bound::Unbounded, Bound::Unbounded);
        for (key, value) in edits {
            let share = shares.entry((name, table(key))).or_default();
            share[0][1] += 1;
            share[0][2] += (6 + key.len() + value.map_or(0, <[u8]>::len)) as u64;
        }
    }
}

/// The calls of a kind that flushed: how many, their flushes of a manifest slot and of
/// a log or a run, and the bytes each such flush covered, summed and at the most.
#[derive(Default)]
struct Flushes {
    calls: u64,
    slots: u64,
    files: u64,
    bytes: u64,
    most: u64,
}

struct Burst {
    volume: Volume,
    store: WebStore<Volume>,
    trace: Rc<RefCell<FlushTrace>>,
    /// The output files of the jobs seen, each with its kind.
    seen: BTreeMap<FileNumber, &'static str>,
    shares: BTreeMap<(&'static str, &'static str), Share>,
    flushes: BTreeMap<String, Flushes>,
    /// The maintenance calls and those that flushed, and the same behind each batch.
    calls: [u64; 2],
    gaps: Vec<[u64; 2]>,
    counted: bool,
}

impl Burst {
    fn new() -> Self {
        let volume = Volume::new();
        let directory = WebDirectory::with_options(volume.clone(), Options::default()).unwrap();
        let mut store = directory.open(Path::new(""), 1).unwrap();
        let trace = Rc::new(RefCell::new(FlushTrace::default()));
        store.files.get_mut().flush_trace = Some(trace.clone());
        Self {
            volume,
            store,
            trace,
            seen: BTreeMap::new(),
            shares: BTreeMap::new(),
            flushes: BTreeMap::new(),
            calls: [0; 2],
            gaps: Vec::new(),
            counted: false,
        }
    }

    fn flushed(&mut self, name: String) -> bool {
        let flushed = std::mem::take(&mut self.trace.borrow_mut().flushed);
        if flushed.is_empty() || !self.counted {
            return false;
        }
        let kind = self.flushes.entry(name).or_default();
        kind.calls += 1;
        for (file, bytes) in flushed {
            kind.slots += u64::from(file < 2);
            kind.files += u64::from(file >= 2);
            kind.bytes += bytes;
            kind.most = kind.most.max(bytes);
        }
        true
    }

    /// One maintenance call, named by what it did where it flushed.
    fn call(&mut self) -> bool {
        self.volume.serve(&self.store);
        let jobs = |store: &WebStore<Volume>| {
            [&store.rewrite, &store.merge].map(|job| job.as_ref().map(|job| job.file))
        };
        let (before, frozen) = (jobs(&self.store), self.store.state.frozen);
        let more = self.store.maintain().unwrap();
        let after = jobs(&self.store);
        let flying = [&self.store.rewrite, &self.store.merge]
            .map(|job| job.as_ref().map(|job| (job.file, job.job)));
        for (file, job) in flying.into_iter().flatten() {
            if !self.seen.contains_key(&file) {
                let name = kind(&self.store, job);
                self.seen.insert(file, name);
                if self.counted {
                    inputs(&mut self.store, &self.volume, job, &mut self.shares);
                }
            }
        }
        let ended = (0..2).find_map(|at| before[at].filter(|_| after[at].is_none()));
        let name = match (ended, self.store.state.frozen) {
            (_, Some(log)) if frozen != Some(log) => "a freeze".into(),
            (Some(file), _) => format!("the publication of {}", self.seen[&file]),
            _ => "a run's own flush".into(),
        };
        self.calls[0] += 1;
        self.calls[1] += u64::from(self.flushed(name));
        more
    }

    fn commit(&mut self, from: u64) {
        let before = self.calls;
        let batch = batch(from);
        while let Err(refusal) = self.store.commit(&batch, Durability::Strict) {
            assert_eq!(refusal, Refusal::Busy);
            self.call();
        }
        self.flushed("a strict commit".into());
        for _ in 0..CALLS {
            if !self.store.written().owes || !self.call() {
                break;
            }
        }
        self.gaps
            .push([self.calls[0] - before[0], self.calls[1] - before[1]]);
    }

    fn rest(&mut self) {
        while self.call() {}
    }
}

fn spread(gaps: &[[u64; 2]], field: usize) -> String {
    let mut values: Vec<u64> = gaps.iter().map(|gap| gap[field]).collect();
    values.sort_unstable();
    let at = |part: usize| values[(values.len() * part / 100).min(values.len() - 1)];
    format!("{} / {} / {}", at(50), at(95), at(100))
}

fn printed(rows: u64) {
    let began = std::time::Instant::now();
    let mut burst = Burst::new();
    for from in (0..rows).step_by(100) {
        burst.commit(from);
    }
    burst.rest();
    let lengths: Vec<u64> = burst.store.runs.iter().map(|run| run.file.length).collect();
    (burst.counted, burst.gaps) = (true, Vec::new());
    for from in (rows..rows + 3 * BATCHES * 100).step_by(100) {
        burst.commit(from);
    }
    println!(
        "{rows} rows, runs at rest {lengths:?}; three bursts of {BATCHES} batches in {:?}: calls behind a \
         batch {} and those that flush {} (median / 95th / most, at most {CALLS} calls a batch)",
        began.elapsed(),
        spread(&burst.gaps, 0),
        spread(&burst.gaps, 1),
    );
    println!("| job | table | blocks | no key of another input falls in | of the job's entries | of the job's bytes |");
    let mut jobs = BTreeMap::<&str, [u64; 2]>::new();
    for ((job, _), share) in &burst.shares {
        let whole = jobs.entry(job).or_default();
        (whole[0], whole[1]) = (whole[0] + share[0][1], whole[1] + share[0][2]);
    }
    for ((job, table), [all, carried]) in &burst.shares {
        let whole = jobs[job];
        let part = |some: u64, all: u64| some as f64 * 100.0 / all.max(1) as f64;
        println!(
            "| {job} | {table} | {} | {} ({:.1} in 100) | {:.1} in 100 | {:.1} in 100 |",
            all[0],
            carried[0],
            part(carried[0], all[0]),
            part(carried[1], whole[0]),
            part(carried[2], whole[1]),
        );
    }
    let count = |name: &str| burst.seen.values().filter(|kind| **kind == name).count();
    let kinds: std::collections::BTreeSet<&str> = burst.seen.values().copied().collect();
    let jobs: Vec<String> = (kinds
        .iter()
        .map(|kind| format!("{} of {kind}", count(kind))))
    .collect();
    println!("jobs since the store was empty: {}", jobs.join(", "));
    println!("| a call that flushes | calls | flushes of a manifest slot | of a log or a run | bytes a flush covers, mean | most |");
    for (name, kind) in &burst.flushes {
        println!(
            "| {name} | {} | {} | {} | {} | {} |",
            kind.calls,
            kind.slots,
            kind.files,
            kind.bytes / (kind.slots + kind.files).max(1),
            kind.most
        );
    }
}

#[test]
#[ignore = "an instrument: the blocks a job could carry unread and the calls that flush, in the mark's burst"]
fn burst_parts() {
    let rows = std::env::var("EXACT_STORE_BURST_ROWS");
    let rows = rows.map_or(vec![64_000, 512_000], |rows| vec![rows.parse().unwrap()]);
    for rows in rows {
        printed(rows);
    }
}
