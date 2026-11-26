//! What deletes make maintenance write and a range pass (LLP 1172.026.004 §5): the rule
//! that owes a run's merge down, read on a store of the marks' shape under six arrivals.
//!
//! A row is a 300-byte value under a 40-byte key, with an entry in an index that follows
//! the rows' order and an entry in one that scatters; an index entry is a 40-byte key with
//! no value. The arrivals: single edits that each move the row's scattered entry, which is
//! a delete and a put; the same edits with no move; one thread deleted, its rows and their
//! entries, 100 rows a commit; a queue of 200 rows, a row put at its top and one deleted
//! at its bottom in each commit; scattered rows replaced, each deleted with a key of
//! no value put beside it, so that no two of the deletes are adjacent in their run and
//! each hides a row; and the same rows deleted with nothing put. Commits are relaxed
//! with every twentieth strict, and each is followed by at most eight maintenance calls.
use super::churn::Volume;
use super::*;
use exact_store_api::{Bound, Operation};
use std::sync::atomic::{AtomicUsize, Ordering};

mod drop;
mod harness;
mod queue;

const DIR: &str = "";
/// The maintenance calls behind a commit, the rows a range returns and a queue holds.
const CALLS: usize = 8;
const WINDOW: u64 = 200;

type Files = BTreeMap<FileNumber, Vec<u8>>;

fn name(index: char, at: u64) -> Vec<u8> {
    format!("{index}{at:039}").into_bytes()
}

fn scattered(row: u64, version: u32) -> Vec<u8> {
    let hash = (row << 20 | u64::from(version)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    format!("s{hash:020}{row:019}").into_bytes()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Arrival {
    /// This many single edits, each moving a scattered index entry or none, in a handle
    /// opened again after each `reopen` edits.
    Edits {
        edits: u64,
        moves: bool,
        reopen: u64,
    },
    /// The rows of one thread, from a quarter of the way in.
    Thread(u64),
    /// This many rows through a queue.
    Queue(u64),
    /// This many scattered rows replaced by a key of no value beside each.
    Replaced(u64),
    /// This many scattered rows deleted, and nothing put.
    Deleted(u64),
    /// This many rows of one thread deleted in key order but for each thousandth, which
    /// is put again beside them, so that no run holds 1,000 deletes with no put of its own
    /// between them; then each thousandth deleted, in one commit.
    Joined(u64),
}

/// A rule under study: the engine's own or one of its switches, the deletes it allows
/// and the rows of the run below for each delete more.
#[derive(Clone, Copy, Debug)]
struct Rule {
    name: &'static str,
    defect: Defect,
    deletes: u64,
    share: u64,
    /// The store writes the oldest run once more than its rule owes, after the arrival.
    extra: bool,
}

/// What an arrival cost. `passed` are the entries a range stepped over and did not return.
#[derive(Clone, Copy, Debug, Default)]
struct Window {
    passed: u64,
    /// The most entries stepped over between two rows the range returned.
    most: u64,
    blocks: u64,
    calls: u64,
    /// The file calls of a get of a deleted key and of a live one.
    gets: [u64; 2],
}

#[derive(Clone, Debug, Default)]
struct Cost {
    committed: u64,
    /// The entries and the deletes committed, and the bytes and the entries retained
    /// before the arrival.
    entries: u64,
    deletes: u64,
    retained: u64,
    rows: u64,
    written: u64,
    /// The times a publication replaced the oldest run, and the bytes of those runs.
    oldest: u64,
    down: u64,
    /// The entries the logs held at rest, where the runs were listed.
    logged: u64,
    /// Bytes in files over live bytes, in thousandths, at rest.
    ratio: u64,
    rest: Window,
    /// The same range again, once maintenance owes nothing after the first.
    again: Window,
    /// The window that passed the most on the way, and the commit it followed.
    worst: (Window, u64),
    /// At rest, each listed run's deletes, the most it knows to be adjacent and its entries.
    runs: Vec<(u64, u64, u64)>,
    /// The deletes the last handle's jobs met with a run behind their output, those of
    /// them they did not write and the runs they asked; and the time in maintenance.
    spared: [u64; 3],
    spent: std::time::Duration,
    /// The maintenance calls made.
    calls: u64,
    /// The file reads of the arrival and their bytes, the instrument's ranges included.
    read: (u64, u64),
}

struct Rig {
    volume: Volume,
    directory: WebDirectory<Volume>,
    store: WebStore<Volume>,
    cost: Cost,
    oldest: FileNumber,
    commits: u64,
}

impl Rig {
    /// A store over a copy of `files`, under `rule`.
    fn new(files: &Files, options: Options, rule: Rule) -> Self {
        let volume = Volume::from_files(files.clone());
        let options = Options {
            level_deletes: rule.deletes,
            level_deletes_share: rule.share.try_into().unwrap(),
            ..options
        };
        let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
        directory.defect = rule.defect;
        let store = directory.open(Path::new(DIR), 1).unwrap();
        let oldest = store.runs.last().map_or(0, |run| run.file.number);
        Self {
            volume,
            directory,
            store,
            cost: Cost::default(),
            oldest,
            commits: 0,
        }
    }

    fn call(&mut self) -> bool {
        self.volume.serve(&self.store);
        let began = std::time::Instant::now();
        let more = self.store.maintain().unwrap();
        self.cost.spent += began.elapsed();
        self.cost.calls += 1;
        let last = self.store.runs.last();
        let (oldest, length) = last.map_or((0, 0), |run| (run.file.number, run.file.length));
        if oldest != self.oldest {
            self.cost.oldest += 1;
            self.cost.down += length;
        }
        self.oldest = oldest;
        more
    }

    /// Maintenance calls until one owes nothing. A slice writes 32 KiB or ends a job, and
    /// a rest writes each level into the next at most, so a store that takes more calls
    /// than eight for each slice of its files, and 256, does not rest.
    fn rest(&mut self) {
        let disk: usize = self.volume.bytes.borrow().values().map(Vec::len).sum();
        let most = 256 + 8 * disk / self.store.options.slice_bytes;
        let rested = (0..most).any(|_| !self.call());
        assert!(rested, "{RESTLESS}: {most} maintenance calls");
        self.volume.serve(&self.store);
    }

    fn commit(&mut self, edits: Vec<Operation>) {
        let batch = Batch::new(edits).unwrap();
        let bytes = |(key, value): (&[u8], Option<&[u8]>)| key.len() + value.map_or(0, <[u8]>::len);
        self.cost.committed += batch.entries().map(bytes).sum::<usize>() as u64;
        self.cost.entries += batch.entries().count() as u64;
        self.cost.deletes += batch.entries().filter(|edit| edit.1.is_none()).count() as u64;
        self.commits += 1;
        let modes = [Durability::Relaxed, Durability::Strict];
        while let Err(refusal) = self
            .store
            .commit(&batch, modes[usize::from(self.commits.is_multiple_of(20))])
        {
            assert_eq!(refusal, Refusal::Busy);
            self.call();
        }
        for _ in 0..CALLS {
            if !self.call() {
                break;
            }
        }
    }

    fn reopen(&mut self) {
        self.cost.written += self.store.written().maintained;
        self.store = self.directory.open(Path::new(DIR), 1).unwrap();
    }

    /// A range of `WINDOW` rows upward from `low`, and a get of `dead` and of `live`.
    fn window(&self, low: &[u8], dead: &[u8], live: &[u8]) -> Window {
        let store = &self.store;
        let range = Range {
            lo: Bound::Included(low),
            limit: WINDOW as usize,
            ..ALL
        };
        let (before, mut rows) = (store.stepped.get(), 0);
        let (mut last, mut most) = (before, 0);
        self.volume.read_trace.replace(Some(Vec::new()));
        let mut visit = |_: &[u8], _: &[u8]| {
            // The steps since the row before, less that row's own.
            let now = store.stepped.get();
            most = most.max((now - last).saturating_sub(usize::from(rows > 0)));
            (last, rows) = (now, rows + 1);
            true
        };
        store.range(range, &mut visit).unwrap();
        let reads = self.volume.read_trace.take().unwrap();
        assert_eq!(rows, WINDOW, "the window is of live rows");
        let block = |&&(file, at, _): &&(FileNumber, u64, usize)| {
            let run = store.runs.iter().find(|run| run.file.number == file);
            at < 16 + run.unwrap().data_bytes()
        };
        let get = |key: &[u8], held: bool| {
            let before = self.volume.counts.get().total();
            assert_eq!(store.get(key).unwrap().is_some(), held);
            self.volume.counts.get().total() - before
        };
        Window {
            passed: (store.stepped.get() - before) as u64 - rows,
            most: most as u64,
            blocks: reads.iter().filter(block).count() as u64,
            calls: reads.len() as u64,
            gets: [get(dead, false), get(live, true)],
        }
    }

    fn sample(&mut self, keys: &[Vec<u8>; 3]) {
        let window = self.window(&keys[0], &keys[1], &keys[2]);
        if window.passed >= self.cost.worst.0.passed {
            self.cost.worst = (window, self.commits);
        }
    }

    /// The store at rest: each run's deletes and the logs' entries, listed before any
    /// range of the instrument's own; then the window, a rest and the window again; then
    /// the ratio of the files at the first rest to the live bytes.
    fn finish(mut self, keys: &[Vec<u8>; 3]) -> Cost {
        self.rest();
        let mut cost = std::mem::take(&mut self.cost);
        cost.runs = listed(&self.store);
        cost.logged = self.store.replay().1;
        let files = self.volume.bytes.borrow();
        let disk = files.values().map(Vec::len).sum::<usize>();
        drop(files);
        cost.rest = self.window(&keys[0], &keys[1], &keys[2]);
        self.rest();
        cost.again = self.window(&keys[0], &keys[1], &keys[2]);
        // What the rest behind the measuring range wrote is the arrival's.
        cost.written += self.store.written().maintained;
        (cost.oldest, cost.down) = (cost.oldest + self.cost.oldest, cost.down + self.cost.down);
        (cost.spared, cost.spent) = (self.store.spared, cost.spent + self.cost.spent);
        cost.calls += self.cost.calls;
        let calls = self.volume.counts.get();
        cost.read = (calls.reads, calls.read_bytes);
        let mut live = 0;
        let mut count =
            |key: &[u8], value: &[u8]| (live += (key.len() + value.len()) as u64, true).1;
        self.store.range(ALL, &mut count).unwrap();
        cost.ratio = disk as u64 * 1000 / live;
        cost
    }
}

fn queued(at: u64) -> Operation {
    Operation::Put(name('q', at), vec![at as u8; 300])
}

/// The files of a store of `rows` rows and a queue of `WINDOW`, at rest in one run,
/// which the hook writes from one memtable.
fn fill(rows: u64) -> Files {
    let empty = Volume::new().bytes.take();
    let mut rig = Rig::new(&empty, never_frozen(), RULE);
    let filled = |at: u64| {
        [
            Operation::Put(name('r', at), vec![at as u8; 300]),
            Operation::Put(name('t', at), Vec::new()),
            Operation::Put(scattered(at, 0), Vec::new()),
        ]
    };
    let mut commit = |edits: Vec<Operation>| {
        let batch = Batch::new(edits).unwrap();
        rig.store.commit(&batch, Durability::Relaxed).unwrap();
    };
    for from in (0..rows).step_by(8_000) {
        commit((from..from + 8_000).flat_map(filled).collect());
    }
    commit((0..WINDOW).map(queued).collect());
    assert!(rig.store.choose_job(Chosen::Flush(0)));
    rig.rest();
    assert_eq!(rig.store.runs.len(), 1);
    drop(rig.store);
    rig.volume.bytes.take()
}

/// Opens the filled store, runs the arrival with a window after each `every` commits,
/// rests, reads the window, rests and reads it again. The window starts at the worst key
/// the arrival has: for a thread and a queue the lowest deleted key, so that every
/// deleted key is between it and the rows returned; for edits the scattered entry the
/// last edit deleted.
fn arrive(
    files: &Files,
    rows: u64,
    arrival: Arrival,
    options: Options,
    rule: Rule,
    every: u64,
) -> Cost {
    let mut rig = Rig::new(files, options, rule);
    rig.cost.retained = rig.store.runs.iter().map(|run| run.file.length).sum();
    rig.cost.rows = rig.store.runs.iter().map(|run| run.rows).sum();
    let (base, mut keys) = (rows / 4, [Vec::new(), Vec::new(), Vec::new()]);
    match arrival {
        Arrival::Edits {
            edits,
            moves,
            reopen,
        } => {
            let mut versions = vec![0u32; rows as usize];
            for edit in 0..edits {
                let at = ((edit.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) * rows) >> 32;
                let version = &mut versions[at as usize];
                let mut edits = vec![
                    Operation::Put(name('r', at), vec![edit as u8; 300]),
                    Operation::Put(format!("o{edit:015}").into_bytes(), name('r', at)),
                ];
                keys = [name('r', at), name('p', 0), name('r', at)];
                if moves {
                    edits.push(Operation::Delete(scattered(at, *version)));
                    edits.push(Operation::Put(scattered(at, *version + 1), Vec::new()));
                    keys = [
                        scattered(at, *version),
                        scattered(at, *version),
                        name('r', at),
                    ];
                }
                *version += 1;
                rig.commit(edits);
                if rig.commits.is_multiple_of(reopen) {
                    rig.reopen();
                }
                if rig.commits.is_multiple_of(every) {
                    rig.sample(&keys);
                }
            }
        }
        Arrival::Thread(thread) => {
            keys = [name('r', base), name('r', base), name('r', base + thread)];
            let deleted =
                |at: u64| [name('r', at), name('t', at), scattered(at, 0)].map(Operation::Delete);
            for from in (base..base + thread).step_by(100) {
                rig.commit((from..from + 100).flat_map(deleted).collect());
                if rig.commits.is_multiple_of(every) {
                    rig.sample(&keys);
                }
            }
        }
        Arrival::Queue(turns) => {
            for turn in 0..turns {
                keys = [name('q', 0), name('q', turn), name('q', turn + 1)];
                let edits = vec![queued(WINDOW + turn), Operation::Delete(name('q', turn))];
                rig.commit(edits);
                if rig.commits.is_multiple_of(every) {
                    rig.sample(&keys);
                }
            }
        }
        Arrival::Replaced(replaced) => {
            // The multiplier is prime, so each row is taken once.
            for turn in 0..replaced {
                let at = turn * 2_654_435_761 % rows;
                let beside = [name('r', at), b"a".to_vec()].concat();
                keys = [name('r', at), name('r', at), beside.clone()];
                let edits = vec![
                    Operation::Delete(name('r', at)),
                    Operation::Put(beside, Vec::new()),
                ];
                rig.commit(edits);
                if rig.commits.is_multiple_of(every) {
                    rig.sample(&keys);
                }
            }
        }
        Arrival::Joined(thread) => {
            keys = [name('r', base), name('r', base), name('r', base + thread)];
            let edit = |at: u64| match at % 1_000 {
                999 => Operation::Put(name('r', at), vec![9; 300]),
                _ => Operation::Delete(name('r', at)),
            };
            for from in (base..base + thread).step_by(100) {
                rig.commit((from..from + 100).map(edit).collect());
                if rig.commits.is_multiple_of(every) {
                    rig.sample(&keys);
                }
            }
            let posts = (base..base + thread).filter(|at| at % 1_000 == 999);
            rig.commit(posts.map(|at| Operation::Delete(name('r', at))).collect());
        }
        Arrival::Deleted(deleted) => {
            let row = |turn: u64| name('r', turn * 2_654_435_761 % rows);
            for turn in 0..deleted {
                keys = [row(turn), row(turn), row(deleted)];
                rig.commit(vec![Operation::Delete(row(turn))]);
                if rig.commits.is_multiple_of(every) {
                    rig.sample(&keys);
                }
            }
        }
    }
    if rule.extra {
        // The two oldest runs merged, or the log flushed into the only run, unowed.
        rig.rest();
        let only = Chosen::Flush(rig.store.runs.len());
        assert!(rig.store.choose_job(Chosen::Oldest) || rig.store.choose_job(only));
    }
    rig.finish(&keys)
}

fn line(rows: u64, arrival: Arrival, rule: Rule, cost: &Cost) -> String {
    let window = |window: &Window| {
        format!(
            "passed {} entries, {} blocks, {} file calls, gets {:?}",
            window.passed, window.blocks, window.calls, window.gets
        )
    };
    format!(
        "{rows} rows | {arrival:?} | {} ({}, 1 in {}): maintenance wrote {} B for {} B committed, \
         {:.1} for a byte; the oldest run was written {} times; ratio {}.{:03}; at rest a \
         range {}, and again {}; at worst, after commit {}, {}; runs' (deletes, adjacent, entries) {:?}",
        rule.name,
        rule.deletes,
        rule.share,
        cost.written,
        cost.committed,
        cost.written as f64 / cost.committed as f64,
        cost.oldest,
        cost.ratio / 1000,
        cost.ratio % 1000,
        window(&cost.rest),
        window(&cost.again),
        cost.worst.1,
        window(&cost.worst.0),
        cost.runs
    )
}

/// The store of 8,000 rows that the checks of every build share, filled once.
fn small() -> &'static Files {
    static FILES: std::sync::OnceLock<Files> = std::sync::OnceLock::new();
    FILES.get_or_init(|| fill(8_000))
}

/// The marks' sizes at an eighth, as the space mark's small store has them.
fn eighth() -> Options {
    Options {
        level_bytes: 1 << 20,
        level_deletes: 256,
        freeze_bytes: 128 << 10,
        freeze_entries: 1_024,
        freeze_extent: 512 << 10,
        ..Options::default()
    }
}

const RULE: Rule = Rule {
    name: "the stretch or the count in proportion",
    defect: Defect::None,
    deletes: 0,
    share: 16,
    extra: false,
};

fn rule(defect: Defect, options: Options) -> Rule {
    Rule {
        defect,
        deletes: options.level_deletes,
        ..RULE
    }
}

/// A rule under which the count owes nothing in a store whose runs each hold fewer
/// deletes than the run below holds entries, so that the stretch is read alone.
fn stretch(defect: Defect, options: Options) -> Rule {
    Rule {
        share: 1,
        ..rule(defect, options)
    }
}

const WRITTEN: &str = "maintenance wrote more than the edits' flushes and their level's merges";
const RESTLESS: &str = "the store did not rest: it owes work that no call finishes";
const PASSED: &str = "a range at rest passed more than the stretches a run may keep and the logs";
const SPACE: &str = "the store at rest is over 1.5 times its live bytes";
const HIDDEN: &str = "a run above the oldest holds more deletes than its share of the run below";

/// The most deletes a run may hold, however they lie, over a run of `below` entries.
fn share(below: u64, options: Options) -> u64 {
    (options.level_deletes).max(below / options.level_deletes_share)
}

/// The write law of single edits of one size (W10). The workload is the bytes, the
/// entries and the deletes committed, and the bytes and the entries the store retained
/// before them. Counted: the times the oldest run is written, and the bytes maintenance
/// writes above it.
///
/// The oldest run is written when the run above it reaches its level or holds more
/// deletes than its share of the oldest run's entries; either leaves that run empty, and
/// edits of one size fill both figures in step, so it is written once for each time the
/// larger of the two is filled: no more, so one write besides is refused.
///
/// Above the oldest run a committed byte is written once by its flush, and by each join
/// of the newest level's runs while its run is of that level: a join for each two
/// flushes, so at most half the flushes that fill the level, and half of those and the
/// join it arrives in on average. Where the oldest run is of the third level, a run that left the newest
/// level lies between, and it is written again each time the newest run holds more
/// deletes than its share of that run's entries, which the deletes committed after the
/// first level's bytes can fill so many times. A sixteenth is allowed for checksums,
/// index pages and manifests.
fn write_law(cost: &Cost, options: Options) -> Result<(), &'static str> {
    let (first, ratio) = (options.level_bytes, options.level_ratio.get());
    // What a run holds of the committed entries, and of one freeze of them at least.
    let held = cost.committed + exact_store_api::ENTRY_HEADER_BYTES as u64 * cost.entries;
    let freezes = (cost.entries.div_ceil(options.freeze_entries))
        .max(held.div_ceil(options.freeze_bytes))
        .max(1);
    let third = cost.retained >= first * ratio;
    let level = [first, first * ratio][usize::from(third)];
    let downs = (held / level).max(cost.deletes / (share(cost.rows, options) + 1));
    let stays = first.div_ceil(held / freezes) + 1;
    let flushed = held + held * (stays.div_ceil(2) + 1) / 2;
    let between = if third && held > first {
        let (entries, after) = (first * cost.entries / held, held - first);
        (cost.deletes * after / held / (share(entries, options) + 1)) * held
    } else {
        0
    };
    let above = (flushed + between) * 17 / 16;
    let bound = above + downs * (cost.retained + held);
    let (oldest, written, read) = (cost.oldest, cost.written, cost.written - cost.down);
    println!("the write law | the oldest run: bound {downs}, read {oldest} | above it: bound {above} B, read {read} B | in all: bound {bound} B, read {written} B");
    if oldest > downs || read > above || written > bound {
        return Err(WRITTEN);
    }
    space_law(cost, options)
}

/// The same reading with the bytes written above the oldest run counted twice.
fn twice(cost: &Cost) -> Cost {
    Cost {
        written: 2 * cost.written - cost.down,
        ..cost.clone()
    }
}

/// The space law of deletes (W10), at any store size and on any arrival. At rest each
/// run above the oldest holds at most the larger of `level_deletes` and its share of the
/// entries of the run below it, so the rows the oldest run keeps under a delete above it
/// are at most the sum of those figures and the entries of the logs. It is a count of
/// rows: it bounds bytes only where rows are of a size, as the marks' are, and there the
/// space mark (LLP 1172.026.004 §3) is read on the files' lengths beside it.
fn space_law(cost: &Cost, options: Options) -> Result<(), &'static str> {
    let over = |pair: &[(u64, u64, u64)]| pair[0].0 > share(pair[1].2, options);
    if cost.runs.windows(2).any(over) {
        return Err(HIDDEN);
    } else if cost.ratio > 1500 {
        return Err(SPACE);
    }
    Ok(())
}

/// The read law of adjacent deletes (W10), at any store size, stated from what the rule
/// promises and from no figure a run records. Between two rows it returns, a range at
/// rest passes at most `level_deletes` deletes of each run above the oldest that this
/// handle wrote, an entry of each run below under each, the `freeze_entries` entries the
/// logs may hold at rest with an entry of each run under each, and the older entries
/// under one row. The first range over runs a handle found is held to each run's share
/// of the run below in place of `level_deletes`, and the first over deletes that newer
/// deletes join into one stretch is held to nothing: each passes them once and leaves
/// the run owing. The range after the rest that follows is held to the bound itself.
/// The recorded figures are asserted beside it: at rest no run above the oldest is known
/// to hold more than `level_deletes` one after another.
fn read_law(cost: &Cost, options: Options, arrival: Arrival) -> Result<(), &'static str> {
    let depth = cost.runs.len() as u64;
    let logs = options.freeze_entries * (depth + 1) + depth + 1;
    let above = 0..cost.runs.len().saturating_sub(1);
    let sum = |may: &dyn Fn(usize) -> u64| -> u64 {
        let passed = |at: usize| may(at).saturating_mul(depth - at as u64);
        above.clone().map(passed).fold(logs, u64::saturating_add)
    };
    let bound = sum(&|_| options.level_deletes);
    let first = match arrival {
        Arrival::Edits { reopen, .. } if reopen != u64::MAX => {
            sum(&|at| share(cost.runs[at + 1].2, options))
        }
        Arrival::Joined(_) => u64::MAX,
        _ => bound,
    };
    let (rest, again) = (cost.rest.most, cost.again.most);
    println!("the read law | between two rows: bound {first} and {bound} after a rest, read {rest} and {again} | runs' (deletes, adjacent, entries) {:?}, {} entries in the logs", cost.runs, cost.logged);
    let kept = above.map(|at| cost.runs[at].1).max().unwrap_or(0);
    if rest > first || again > bound || kept > options.level_deletes {
        return Err(PASSED);
    }
    Ok(())
}

fn edits(edits: u64, moves: bool) -> Arrival {
    Arrival::Edits {
        edits,
        moves,
        reopen: u64::MAX,
    }
}

/// At 8,000 rows blocking; the tables assert the same laws at 64,000 and 512,000.
#[test]
fn edits_that_move_an_index_entry_owe_no_merge_down() {
    let (options, never) = (eighth(), u64::MAX);
    let (files, arrival) = (small(), edits(2_000, true));
    let own = rule(Defect::None, options);
    let cost = arrive(files, 8_000, arrival, options, own, never);
    println!("{}", line(8_000, arrival, own, &cost));
    assert_eq!(write_law(&cost, options), Ok(()));
    assert_eq!(read_law(&cost, options, arrival), Ok(()));
    // Twice the bytes of the flushes are refused. The oldest run is written once, for
    // the count, and a range passes a few of the deletes, which lie apart.
    assert_eq!(write_law(&twice(&cost), options), Err(WRITTEN));
    assert!(cost.oldest == 1 && cost.rest.passed < WINDOW, "{cost:?}");
}

#[test]
#[ignore = "hourly: the seeded store that writes the oldest run once more at 8,000 rows"]
fn hourly_seeded_store_that_writes_the_oldest_run_once_more_is_refused() {
    let (options, never) = (eighth(), u64::MAX);
    let (files, arrival) = (small(), edits(2_000, true));
    let more = Rule {
        extra: true,
        ..rule(Defect::None, options)
    };
    let cost = arrive(files, 8_000, arrival, options, more, never);
    println!("{}", line(8_000, arrival, more, &cost));
    assert_eq!(write_law(&cost, options), Err(WRITTEN));
    assert_eq!(cost.oldest, 2, "{cost:?}");
}

/// A stretch under the count's floor: 1,000 rows deleted in key order, flushed as a run
/// over the oldest run of 24,200 entries, where a run may keep 256 deletes one after
/// another and 1,512 however they lie. Returns the deletes the run above the oldest
/// holds at rest, and what a range at rest passes between two rows.
fn kept(defect: Defect) -> (u64, u64) {
    let options = eighth();
    let mut rig = Rig::new(small(), options, rule(defect, options));
    let deleted = (2_000..3_000).map(|at| Operation::Delete(name('r', at)));
    // The puts beside them take the log past its freeze.
    let beside = (0..100).map(|at| Operation::Put(name('p', at), Vec::new()));
    rig.commit(deleted.chain(beside).collect());
    rig.rest();
    let runs = listed(&rig.store);
    let above = runs.len().checked_sub(2).map_or(0, |at| runs[at].0);
    let keys = [name('r', 2_000), name('r', 2_000), name('r', 3_000)];
    (above, rig.window(&keys[0], &keys[1], &keys[2]).most)
}

/// In every build: the writer's count of a stretch is what owes its merge down where
/// the count of deletes owes nothing.
#[test]
fn a_stretch_under_the_counts_floor_is_merged_down_by_the_writers_count() {
    assert_eq!(kept(Defect::None), (0, 0));
    // A writer that counts no stretch leaves the run at rest, and a range passes the
    // 1,000 deletes and the oldest run's entry under each.
    assert_eq!(kept(Defect::WriterCountsNoStretch), (1_000, 2_000));
}

#[test]
#[ignore = "hourly: the seeded rule of the count alone at 8,000 rows"]
fn hourly_seeded_count_alone_writes_the_oldest_run_again() {
    // A store that owes a merge down by the count of a run's deletes alone, with no
    // share of the run below, writes the oldest run again where the rule writes it
    // once: a run that owes joins the newer runs above it first, so not for each 256.
    let (options, never) = (eighth(), u64::MAX);
    let (files, arrival) = (small(), edits(2_000, true));
    let counts = Rule {
        share: u64::MAX,
        ..rule(Defect::OwesByCount, options)
    };
    let cost = arrive(files, 8_000, arrival, options, counts, never);
    println!("{}", line(8_000, arrival, counts, &cost));
    assert_eq!(write_law(&cost, options), Err(WRITTEN));
    assert!(cost.oldest >= 2, "{cost:?}");
}

#[test]
fn a_range_at_rest_passes_a_bounded_stretch_of_deleted_keys() {
    let (options, never) = (eighth(), u64::MAX);
    let (files, arrival) = (small(), Arrival::Thread(2_000));
    let own = rule(Defect::None, options);
    let cost = arrive(files, 8_000, arrival, options, own, never);
    println!("{}", line(8_000, arrival, own, &cost));
    assert_eq!(read_law(&cost, options, arrival), Ok(()));
    assert_eq!(space_law(&cost, options), Ok(()));
}

#[test]
#[ignore = "hourly: the seeded writer that counts no stretch at 8,000 rows"]
fn hourly_seeded_writer_that_counts_no_stretch_leaves_a_range_to_pass_it() {
    // A store whose writer counts no stretch, read where the count owes nothing: a range
    // must pass the thread's deleted keys before the run owes anything, and the next
    // range passes what is left.
    let (options, never) = (eighth(), u64::MAX);
    let (files, arrival) = (small(), Arrival::Thread(2_000));
    let own = stretch(Defect::None, options);
    let cost = arrive(files, 8_000, arrival, options, own, never);
    assert_eq!(read_law(&cost, options, arrival), Ok(()));
    let reads = stretch(Defect::WriterCountsNoStretch, options);
    let cost = arrive(files, 8_000, arrival, options, reads, never);
    println!("{}", line(8_000, arrival, reads, &cost));
    assert_eq!(read_law(&cost, options, arrival), Err(PASSED));
    assert!(cost.again.passed < cost.rest.passed / 4);
}

/// The space law at 8,000 rows, where a run above the oldest may hold 1,512 deletes:
/// 2,000 scattered rows replaced. The count writes the oldest run once, at the third
/// flush of 512 deletes that lie apart.
#[test]
fn deletes_that_lie_apart_hide_a_bounded_share_of_the_oldest_run() {
    let (options, files) = (eighth(), small());
    let (own, arrival) = (rule(Defect::None, options), Arrival::Replaced(2_000));
    let cost = arrive(files, 8_000, arrival, options, own, u64::MAX);
    println!("{}", line(8_000, arrival, own, &cost));
    assert_eq!(space_law(&cost, options), Ok(()));
    assert_eq!(
        (read_law(&cost, options, arrival), cost.oldest),
        (Ok(()), 1)
    );
}

#[test]
#[ignore = "hourly: the seeded rule of the stretch alone at 8,000 rows"]
fn hourly_seeded_stretch_alone_keeps_the_rows_scattered_deletes_hide() {
    // Under the stretch alone 4,000 deletes that lie apart wait above the oldest run,
    // which keeps the 4,000 rows; with the count beside it at most 1,512 do.
    let (options, files) = (eighth(), small());
    let arrival = Arrival::Replaced(4_000);
    let own = rule(Defect::None, options);
    let cost = arrive(files, 8_000, arrival, options, own, u64::MAX);
    println!("{}", line(8_000, arrival, own, &cost));
    assert_eq!(space_law(&cost, options), Ok(()));
    let alone = rule(Defect::StretchAlone, options);
    let cost = arrive(files, 8_000, arrival, options, alone, u64::MAX);
    println!("{}", line(8_000, arrival, alone, &cost));
    assert_eq!(space_law(&cost, options), Err(HIDDEN));
    assert!(cost.ratio > 1500 && cost.oldest == 0, "{cost:?}");
}

/// A run an earlier handle left unmerged: that handle deletes `stretch` rows one after
/// another, writes them as a run and closes before the merge down it owes. The next
/// handle finds the run with no stretch known. Returns what its first range at rest
/// passed, the deletes that run then held, and what a range passed after a further rest.
fn found(defect: Defect, stretch: u64) -> (u64, u64, u64) {
    let (options, files) = (eighth(), small());
    let mut rig = Rig::new(files, never_frozen(), RULE);
    let deleted = (2_000..2_000 + stretch).map(|at| Operation::Delete(name('r', at)));
    rig.commit(deleted.collect());
    assert!(rig.store.choose_job(Chosen::Flush(0)));
    rig.rest();
    assert_eq!(rig.store.runs[0].deletes, stretch);
    drop(rig.store);
    let mut rig = Rig::new(&rig.volume.bytes.take(), options, rule(defect, options));
    assert_eq!(rig.store.runs[0].adjacent.get(), 0);
    rig.rest();
    let keys = [
        name('r', 2_000),
        name('r', 2_000),
        name('r', 2_000 + stretch),
    ];
    let first = rig.window(&keys[0], &keys[1], &keys[2]);
    let held = listed(&rig.store)[0].0;
    rig.rest();
    let again = rig.window(&keys[0], &keys[1], &keys[2]);
    (first.passed, held, again.passed)
}

/// The first range after an open (LLP 1172.026.004 §5). A run a handle finds and does
/// not owe holds at most its share of the run below in deletes, 1,512 here, so a range
/// passes at most that many entries of it and the oldest run's entry under each, once.
#[test]
fn the_first_range_over_a_run_an_earlier_handle_left_passes_its_share_once() {
    let bound = share(3 * 8_000 + WINDOW, eighth());
    // A stretch under the share stays, and the first range passes it and leaves the run
    // owing; a stretch over the share is merged down by the count before any range.
    assert_eq!(
        (bound, found(Defect::None, 1_500)),
        (1_512, (3_000, 1_500, 0))
    );
    assert_eq!(found(Defect::None, 3_000), (0, 0, 0));
}

#[test]
#[ignore = "hourly: the seeded rule of the stretch alone over a run found at an open"]
fn hourly_seeded_stretch_alone_leaves_a_found_run_of_any_length_to_the_first_range() {
    let (first, held, again) = found(Defect::StretchAlone, 3_000);
    assert!(first > 2 * share(3 * 8_000 + WINDOW, eighth()), "{first}");
    assert_eq!((first, held, again), (6_000, 3_000, 0));
}

/// Each listed run's deletes, the most it knows to be adjacent and its entries. A run
/// knows of no more deletes than it holds.
fn listed(store: &WebStore<Volume>) -> Vec<(u64, u64, u64)> {
    let listed = unchecked(store);
    let known = |run: &(u64, u64, u64)| run.1 <= run.0;
    assert!(listed.iter().all(known), "adjacent <= deletes: {listed:?}");
    listed
}

fn unchecked(store: &WebStore<Volume>) -> Vec<(u64, u64, u64)> {
    let runs = store.runs.iter();
    runs.map(|run| (run.deletes, run.adjacent.get(), run.rows))
        .collect()
}

/// Deletes undone before their run is merged down: `stretch` rows deleted one after
/// another and flushed as a run, which owes its merge down for the stretch; before the
/// next maintenance call the same rows are put again, all of them or all but each
/// `kept`th, and the flush that is owed first merges the puts into that run. Three times
/// over. With `found` the handle is closed behind the run's publication, and the next
/// one learns the stretch from a range, so that the figure is a range's and not a
/// writer's. Returns the times the oldest run was written and the runs at rest.
fn undone(defect: Defect, stretch: u64, kept: u64, found: bool) -> (u64, Vec<(u64, u64, u64)>) {
    let options = eighth();
    let mut rig = Rig::new(small(), options, rule(defect, options));
    rig.rest();
    let rows = 2_000..2_000 + stretch;
    for turn in 0..3 {
        let deleted = rows.clone().map(|at| Operation::Delete(name('r', at)));
        let batch = Batch::new(deleted).unwrap();
        rig.store.commit(&batch, Durability::Relaxed).unwrap();
        // The flush publishes a run of the deletes, and no call follows it. It holds
        // the delete of each row an older run may still hold, which is every row unless
        // a seeded rule merged an earlier turn's deletes down.
        let held = |rig: &Rig| {
            let run = &rig.store.runs[0];
            rig.store.runs.len() == 2 && run.deletes > 0 && run.deletes == run.rows
        };
        for _ in 0..64 {
            if !held(&rig) {
                rig.call();
            }
        }
        assert!(held(&rig), "turn {turn}: {:?}", unchecked(&rig.store));
        if found {
            rig.reopen();
            assert_eq!(unchecked(&rig.store)[0].1, 0);
            let keys = [rows.start, rows.start, rows.end].map(|at| name('r', at));
            rig.window(&keys[0], &keys[1], &keys[2]);
        }
        let top = unchecked(&rig.store)[0];
        assert_eq!(top.1, top.0, "turn {turn}");
        let put = (rows.clone().filter(|at| kept == 0 || at % kept != 0))
            .map(|at| Operation::Put(name('r', at), vec![7; 30]));
        let batch = Batch::new(put).unwrap();
        rig.store.commit(&batch, Durability::Relaxed).unwrap();
        rig.rest();
    }
    (rig.cost.oldest, unchecked(&rig.store))
}

/// A published run's figure is at most the deletes it holds: a run whose deletes were
/// undone owes nothing for a stretch a range learned in them, and the oldest run is not
/// written.
#[test]
fn deletes_undone_before_their_merge_down_leave_the_oldest_run_unwritten() {
    let (oldest, runs) = undone(Defect::None, 1_100, 0, true);
    println!("deletes undone three times: the oldest run written {oldest} times, runs {runs:?}");
    assert!(
        runs.iter().all(|run| run.1 <= run.0),
        "adjacent <= deletes: {runs:?}"
    );
    assert_eq!((oldest, runs[0].0, runs.len()), (0, 0, 2), "{runs:?}");
}

/// A store that publishes the inputs' figure whole writes the oldest run each time, and
/// leaves the figure on an oldest run that holds no delete.
#[test]
#[ignore = "hourly: the seeded figure that is not capped at the run's deletes"]
fn hourly_seeded_figure_taken_whole_writes_the_oldest_run_for_each_undo() {
    let (oldest, runs) = undone(Defect::FigureUncapped, 1_100, 0, true);
    println!("seeded, the figure not capped: {oldest} times, runs {runs:?}");
    assert_eq!((oldest, &runs[..]), (3, &[(0, 1_100, 24_200)][..]));
}

/// A run inherits what a range learned and not what an earlier writer counted (LLP
/// 1172.026.004 §5). A stretch of 3,000 deletes, well over the 256 a run may keep, is
/// undone but for each tenth before its merge down: the 300 deletes that are left lie
/// nine puts apart and are under the run's share of 1,512, so the run owes nothing, and
/// its writer, which saw every entry it wrote, counts a stretch of 1.
#[test]
fn a_stretch_mostly_undone_owes_nothing_for_the_deletes_that_are_left() {
    let (oldest, runs) = undone(Defect::None, 3_000, 10, false);
    println!("a stretch of 3,000 undone but for 300, three times: the oldest run written {oldest} times, runs {runs:?}");
    assert_eq!(
        (oldest, &runs[..]),
        (0, &[(300, 1, 3_000), (0, 0, 24_200)][..])
    );
    // A run that takes its inputs' figure whatever its writer counted owes the merge
    // down for 300 deletes that form no stretch, and the oldest run is written. No run
    // holds those rows after it, so a later turn writes few of their deletes.
    let (oldest, runs) = undone(Defect::InheritsCount, 3_000, 10, false);
    println!("seeded, the writer's count inherited: {oldest} times, runs {runs:?}");
    assert!(oldest >= 1 && runs[runs.len() - 1].2 == 23_900, "{runs:?}");
}

/// That stretch behind an open (LLP 1172.026.004 §5). A run a handle finds has no
/// writer's count, so the figure the first range raises on it is all a range's: the run
/// written from it inherits the figure, and owes one merge into the oldest run for 300
/// deletes that lie apart, where the handle that wrote the run owes none. Format 1 has no
/// place for the count.
#[test]
fn a_stretch_mostly_undone_behind_an_open_owes_one_merge_into_the_oldest_run() {
    let (oldest, runs) = undone(Defect::None, 3_000, 10, true);
    println!("a stretch of 3,000 undone but for 300, three times, each behind an open: the oldest run written {oldest} times, runs {runs:?}");
    assert_eq!((oldest, runs[runs.len() - 1].2), (1, 23_900), "{runs:?}");
}

/// A returned row over its own delete in an older run: a run of 100 rows, a run above it
/// that deletes `deleted` of them one after another, found at an open with no figure, and
/// the first of those rows put again in the log. Under a bound of 8 and a share of 1 a
/// range returns that row, passes the other deletes and returns the row behind them.
/// Returns what the run then knows of its deletes and the runs at rest.
fn behind_a_row(defect: Defect, deleted: u64) -> (u64, usize) {
    let options = Options {
        level_bytes: 16 << 10,
        level_deletes: 8,
        ..Options::default()
    };
    let empty = Volume::new().bytes.take();
    let mut rig = Rig::new(&empty, never_frozen(), RULE);
    let below = (0..100).map(|at| Operation::Put(name('r', at), vec![1; 300]));
    let above = (10..10 + deleted).map(|at| Operation::Delete(name('r', at)));
    for layer in [below.collect::<Vec<_>>(), above.collect()] {
        let batch = Batch::new(layer).unwrap();
        rig.store.commit(&batch, Durability::Strict).unwrap();
        assert!(rig.store.choose_job(Chosen::Flush(0)));
        rig.rest();
    }
    drop(rig.store);
    let mut rig = Rig::new(&rig.volume.bytes.take(), options, stretch(defect, options));
    rig.commit(vec![Operation::Put(name('r', 10), vec![2; 10])]);
    rig.rest();
    assert_eq!(unchecked(&rig.store)[0], (deleted, 0, deleted));
    let (low, mut rows) = (name('r', 10), Vec::new());
    let range = Range {
        lo: Bound::Included(&low),
        limit: 2,
        ..ALL
    };
    let mut visit = |key: &[u8], _: &[u8]| (rows.push(key.to_vec()), true).1;
    rig.store.range(range, &mut visit).unwrap();
    assert_eq!(rows, [name('r', 10), name('r', 10 + deleted)]);
    let known = unchecked(&rig.store)[0].1;
    rig.rest();
    (known, rig.store.runs.len())
}

/// A scan counts into a gap only the deletes inside it: the figure is the most deletes
/// of a run passed between two rows a range returns, as the option's text says.
#[test]
fn a_delete_under_a_returned_row_is_counted_into_no_gap() {
    // Eight deletes between two rows, behind a row the run also deletes: the bound.
    assert_eq!(behind_a_row(Defect::None, 9), (8, 2));
    // Nine between two rows are over it, and the run is merged down.
    assert_eq!(behind_a_row(Defect::None, 10), (9, 1));
    // A scan that counts the returned row's own delete into the gap behind it.
    assert_eq!(behind_a_row(Defect::GapCountsItsRow, 9), (9, 1));
}

/// Deletes that no run holds one after another and a range passes one after another: a
/// put between two stretches of a run, deleted by a newer run. The runs are written
/// through the hook under a bound of 8: the oldest holds 729 keys and 300 more; the next
/// deletes eight of each nine and puts the ninth, and each run of `steps` after it does
/// the same to the ninths the run before it put. No run above the oldest holds more than
/// 8 deletes one after another, and each fewer deletes than the run below has entries, so
/// under a share of 1 the count owes nothing. The policy then has the store.
/// Returns what the first range passed, what each run then knew, and the range at rest.
fn chained(defect: Defect, steps: &[u64]) -> (Window, Vec<u64>, Window) {
    let options = Options {
        level_bytes: 16 << 10,
        level_deletes: 8,
        level_deletes_share: 1.try_into().unwrap(),
        freeze_entries: 64,
        ..Options::default()
    };
    let written = Options {
        freeze_entries: u64::MAX,
        ..options
    };
    let empty = Volume::new().bytes.take();
    let mut rig = Rig::new(&empty, written, stretch(defect, options));
    let put = |at: u64, length: usize| Operation::Put(name('r', at), vec![1; length]);
    let mut layers = vec![(0..729 + 300).map(|at| put(at, 300)).collect::<Vec<_>>()];
    for &step in steps {
        let keys = (0..729 / step).map(|at| (at, at * step + step - 1));
        let edit = |(at, key): (u64, u64)| match at % 9 {
            8 => put(key, 10),
            _ => Operation::Delete(name('r', key)),
        };
        layers.push(keys.map(edit).collect());
    }
    for layer in layers {
        let batch = Batch::new(layer).unwrap();
        rig.store.commit(&batch, Durability::Strict).unwrap();
        assert!(rig.store.choose_job(Chosen::Flush(0)));
        rig.rest();
    }
    let keys = [name('r', 0), name('r', 0), name('r', 728)];
    let adjacent = |rig: &Rig| -> Vec<u64> { listed(&rig.store).iter().map(|run| run.1).collect() };
    assert!(adjacent(&rig).iter().all(|&adjacent| adjacent <= 8));
    let first = rig.window(&keys[0], &keys[1], &keys[2]);
    let known = adjacent(&rig);
    (rig.store.chosen, rig.store.options) = (false, options);
    rig.rest();
    (first, known, rig.window(&keys[0], &keys[1], &keys[2]))
}

#[test]
fn a_range_that_passes_a_stretch_no_run_holds_leaves_its_runs_owing() {
    // Through four runs the first 728 keys, nine cubed less one, are deleted, with 8 of
    // any run one after another: the range passes the 728 deletes, the oldest run's
    // entry under each, the 88 ninths deleted and three older values of the last key.
    let (first, known, _) = chained(Defect::None, &[1, 9, 81]);
    println!("deletes chained through four runs: the first range {first:?}, and each run then knew {known:?} adjacent");
    assert_eq!((first.passed, &known[..]), (1_547, &[8, 72, 648, 0][..]));
    // Through three runs, whose levels rise, so that the list is at rest: 80 keys are
    // deleted between two rows, 72 of them by one run, which a range leaves owing.
    let (first, known, rest) = chained(Defect::None, &[1, 9]);
    println!("through three runs: the first range {first:?}, each run then knew {known:?} adjacent, and at rest {rest:?}");
    assert_eq!((first.passed, &known[..]), (1_530, &[8, 72, 0][..]));
    assert!(rest.passed <= first.passed / 8, "{rest:?}");
    // A store whose ranges leave the runs as they were is at rest with those deletes.
    let (first, known, rest) = chained(Defect::RangeMarksNoRun, &[1, 9]);
    assert_eq!((first.passed, &known[..]), (1_530, &[8, 8, 0][..]));
    assert_eq!(rest.passed, first.passed);
}

/// The two seeds of the read law and the engine they are read beside: each under a share
/// of 1, so that the count owes nothing, and with no window before the rest, so that no
/// range has passed a stretch before the law's own.
const ALONE: &str = "the stretch read alone";
const WRITER: &str = "the writer alone marks a stretch";
const RANGE: &str = "a range alone marks a stretch";

/// Every rule on every arrival at one size, a window after each 1,000 commits.
fn table(rows: u64, threads: &[u64]) {
    let options = Options::default();
    let count = |name, part: u64, share: u64| Rule {
        name,
        defect: Defect::OwesByCount,
        deletes: options.level_deletes.max(3 * rows / part),
        share,
        extra: false,
    };
    let rules = [
        count("the count", u64::MAX, u64::MAX),
        count("the count, 1 in 16 of the oldest run", 16, u64::MAX),
        count("the count, 1 in 64 of the oldest run", 64, u64::MAX),
        count("the count, 1 in 16 of the run below", u64::MAX, 16),
        Rule {
            name: "the stretch alone",
            ..rule(Defect::StretchAlone, options)
        },
        Rule {
            name: "the stretch alone, a run found at an open by its count",
            ..stretch(Defect::OpenedByCount, options)
        },
        rule(Defect::None, options),
        Rule {
            deletes: 512,
            ..RULE
        },
        Rule {
            name: ALONE,
            ..stretch(Defect::None, options)
        },
        Rule {
            name: WRITER,
            ..stretch(Defect::RangeMarksNoRun, options)
        },
        Rule {
            name: RANGE,
            ..stretch(Defect::WriterCountsNoStretch, options)
        },
        Rule {
            name: "the oldest run written once more",
            extra: true,
            ..rule(Defect::None, options)
        },
    ];
    let reopened = Arrival::Edits {
        edits: 30_000,
        moves: true,
        reopen: 3_000,
    };
    let mut arrivals = vec![edits(30_000, true), edits(30_000, false), reopened];
    arrivals.extend(threads.iter().map(|&thread| Arrival::Thread(thread)));
    arrivals.push(Arrival::Queue(30_000));
    arrivals.push(Arrival::Replaced(30_000));
    arrivals.push(Arrival::Deleted(30_000));
    arrivals.push(Arrival::Joined(30_000));
    // The longest thread and the joined one are where the seeds are held to fail: the
    // three rules read alone run on those, and the joined thread under them and the
    // engine's own rule.
    let longest = Arrival::Thread(*threads.last().unwrap());
    let read = |rule: &Rule| [ALONE, WRITER, RANGE].contains(&rule.name);
    let held = |arrival: Arrival, rule: &Rule| match arrival {
        Arrival::Joined(_) => read(rule) || matches!(rule.defect, Defect::None),
        _ => !read(rule) || arrival == longest,
    };
    let cases: Vec<_> = (arrivals.iter())
        .flat_map(|arrival| rules.iter().map(move |rule| (*arrival, *rule)))
        .filter(|(arrival, rule)| held(*arrival, rule))
        .collect();
    let files = fill(rows);
    let (next, lines) = (AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(&(arrival, rule)) = cases.get(at) else {
                    break;
                };
                let began = std::time::Instant::now();
                // A window after each 1,000 commits, and after each 10 of a thread's.
                let thread = matches!(arrival, Arrival::Thread(_) | Arrival::Joined(_));
                let every = [[1_000, 10][usize::from(thread)], u64::MAX][usize::from(read(&rule))];
                let cost = arrive(&files, rows, arrival, options, rule, every);
                let text = format!(
                    "{} | {:?}",
                    line(rows, arrival, rule, &cost),
                    began.elapsed()
                );
                println!("{text}");
                // The write law is of single edits, and holds the space law.
                let edits = matches!(arrival, Arrival::Edits { .. });
                let written = if edits {
                    // Twice the bytes the engine's rule writes above the oldest run are
                    // refused. A seeded rule that owes less often writes less than that.
                    let doubled = write_law(&twice(&cost), options);
                    if rule.defect == Defect::None {
                        assert_eq!(doubled, Err(WRITTEN), "{text}");
                    }
                    write_law(&cost, options)
                } else {
                    space_law(&cost, options)
                };
                let laws = (written, read_law(&cost, options, arrival));
                lines.lock().unwrap().push((at, text, laws));
            });
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    println!("\nthe table at {rows} rows:");
    let mut failures = Vec::new();
    for (at, text, laws) in &lines {
        println!("{text} | laws {laws:?}");
        // The engine's rule keeps its laws on every arrival. The count alone keeps the
        // write law on no arrival that moves an entry, and the stretch alone the space
        // law on no arrival that replaces more rows than the count allows a run.
        let (arrival, rule) = cases[*at];
        let sound = matches!(rule.defect, Defect::None) && rule.deletes == options.level_deletes;
        let (own, more) = (sound && !rule.extra, sound && rule.extra);
        let more = more && matches!(arrival, Arrival::Edits { .. });
        let counts =
            rule.name == "the count" && matches!(arrival, Arrival::Edits { moves: true, .. });
        let alone = matches!(rule.defect, Defect::StretchAlone)
            && matches!(arrival, Arrival::Replaced(replaced) if replaced > share(3 * rows, options));
        // Read alone, the engine keeps the read law where each seed fails it: a writer
        // that counts no stretch on the longest thread, whose deletes a range must find,
        // and a range that marks no run on the joined thread, whose stretch no writer sees.
        let seeded = [(RANGE, longest), (WRITER, Arrival::Joined(30_000))];
        let seeded = seeded.contains(&(rule.name, arrival));
        let beside =
            rule.name == ALONE && (arrival == longest || arrival == Arrival::Joined(30_000));
        if (own && rule.name != ALONE && *laws != (Ok(()), Ok(())))
            || (beside && laws.1 != Ok(()))
            || (seeded && laws.1 != Err(PASSED))
            || (counts && laws.0 != Err(WRITTEN))
            || (more && laws.0 != Err(WRITTEN))
            || (alone && laws.0 != Err(HIDDEN))
        {
            failures.push(text);
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "hourly: each rule on each arrival at 64,000 rows"]
fn hourly_each_rule_of_the_merge_down_on_each_arrival_at_64_000_rows() {
    table(64_000, &[3_000, 30_000]);
}

#[test]
#[ignore = "hourly: each rule on each arrival at 512,000 rows"]
fn hourly_each_rule_of_the_merge_down_on_each_arrival_at_512_000_rows() {
    table(512_000, &[3_000, 30_000, 100_000]);
}
