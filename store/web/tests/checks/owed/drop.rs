//! What a drop of adjacent rows costs by the size of its commits (LLP 1172.026.004 §5),
//! as a reading. A replica that is dropped and a range that is evicted delete rows one
//! after another by the row's key, each with its lookup entry and its three index
//! entries, of which two scatter. From a store of the harness's rows at rest, a tenth
//! of the rows are deleted from a quarter of the way in, at the pace of the write-law
//! checks: relaxed commits with every twentieth strict, at most eight maintenance calls
//! behind each, and a commit answered `Busy` sent again behind one call.
//!
//! Counted: the bytes committed and the bytes maintenance wrote; each publication, as a
//! flush, a join of the newest level or a merge between levels, and for a merge the
//! rule that owed it; the bytes in files over live bytes at the most and at rest; and a
//! window of 50 rows from the first deleted key through a handle opened for it, over a
//! copy of the files, behind the last commit and at rest.
use super::*;

/// The five keys of the harness's row `at`, as `harness.rs` fills them.
fn keys(at: u64) -> [Vec<u8>; 5] {
    let hash = |name: char| (at << 8 | name as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    [
        format!("m{:08}{at:016}{at:015}", at / 100).into_bytes(),
        format!("k{at:015}").into_bytes(),
        format!("a{}{:07}{at:016}{at:015}", at % 10, at / 100).into_bytes(),
        format!("b{:020}{at:019}", hash('b')).into_bytes(),
        format!("c{:020}{at:019}", hash('c')).into_bytes(),
    ]
}

/// The rows of the largest batch of such deletes: 4 MiB over five keys of 176 bytes,
/// each charged six bytes more (LLP 1172.026.004 §2).
const LIMIT: u64 = (4 << 20) / (176 + 5 * 6);

/// What a window read: the rows returned, the entries passed and not returned, the
/// blocks and the index pages read, and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cold {
    rows: u64,
    passed: u64,
    blocks: u64,
    pages: u64,
    bytes: u64,
}

/// A publication between runs: whether its inputs were all of the newest level, whether
/// it replaced the oldest run, the bytes of its output, and the rules that owed it.
#[derive(Clone, Debug)]
struct Merge {
    join: bool,
    oldest: bool,
    bytes: u64,
    owed: String,
}

#[derive(Clone, Debug, Default)]
struct Tally {
    commits: u64,
    busy: u64,
    /// Flushes published, and those that took runs with them.
    flushes: (u64, u64),
    merges: Vec<Merge>,
    /// The merge due or in flight, by its inputs' first file, with the rules that owe it.
    due: Option<(FileNumber, String)>,
    /// The most bytes in files with the live bytes then, the most of the one over the
    /// other in thousandths, and the most runs listed.
    peak: (u64, u64),
    ratio: u64,
    most: usize,
    live: u64,
}

/// The rules that owe the merge of the run at `from` with the one after it.
fn owed(store: &WebStore<Volume>, from: usize) -> String {
    let (run, next) = (&store.runs[from], &store.runs[from + 1]);
    let options = &store.options;
    let rules = [
        (store.level(run) >= store.level(next), "its level"),
        (run.adjacent.get() > options.level_deletes, "the stretch"),
        (run.deletes > share(next.rows, *options), "the count"),
    ];
    let held: Vec<&str> = rules
        .iter()
        .filter(|rule| rule.0)
        .map(|rule| rule.1)
        .collect();
    [held.join(" and "), "the join".into()][usize::from(held.is_empty())].clone()
}

/// One call into the store, a maintenance call or a commit, which runs a slice of its
/// own where the logs are over a bound, with what it published.
fn watched<T>(rig: &mut Rig, tally: &mut Tally, call: impl FnOnce(&mut Rig) -> T) -> T {
    let store = &rig.store;
    let job = (store.merge.as_ref().map(|merge| merge.job)).or_else(|| store.merge_job());
    if let Some(job) = job {
        let first = store.runs[job.from].file.number;
        if tally.due.as_ref().is_none_or(|due| due.0 != first) {
            tally.due = Some((first, owed(store, job.from)));
        }
    }
    let merging = store.merge.as_ref().map(|merge| merge.job);
    let flushing = store.rewrite.as_ref().map(|flush| flush.job);
    let small = |run: &crate::run::Run| store.level(run) == 0;
    let join = merging.is_some_and(|job| store.runs[job.from..job.to].iter().all(small));
    let before: Vec<FileNumber> = store.runs.iter().map(|run| run.file.number).collect();
    let answer = call(rig);
    let store = &rig.store;
    let after: Vec<FileNumber> = store.runs.iter().map(|run| run.file.number).collect();
    if after != before {
        let merged = merging.filter(|_| store.merge.is_none());
        let every = |job: &crate::maintenance::Job| job.to == before.len() && job.to > job.from;
        match (merged, flushing) {
            (Some(job), _) => tally.merges.push(Merge {
                join,
                oldest: every(&job),
                bytes: store.runs[job.from].file.length,
                owed: tally.due.take().map_or("unknown".into(), |due| due.1),
            }),
            (None, Some(job)) => {
                tally.flushes.0 += 1;
                tally.flushes.1 += u64::from(job.to > job.from);
                if every(&job) {
                    tally.merges.push(Merge {
                        join: false,
                        oldest: true,
                        bytes: store.runs[0].file.length,
                        owed: "a flush that took every run".into(),
                    });
                }
            }
            (None, None) => panic!("a publication of no job: {before:?} to {after:?}"),
        }
    }
    answer
}

fn step(rig: &mut Rig, tally: &mut Tally) -> bool {
    let more = watched(rig, tally, Rig::call);
    sample(rig, tally);
    more
}

fn sample(rig: &Rig, tally: &mut Tally) {
    let disk = rig
        .volume
        .bytes
        .borrow()
        .values()
        .map(Vec::len)
        .sum::<usize>() as u64;
    if disk > tally.peak.0 {
        tally.peak = (disk, tally.live);
    }
    tally.ratio = tally.ratio.max(disk * 1000 / tally.live);
    tally.most = tally.most.max(rig.store.runs.len());
}

/// A commit at the checks' pace (`Rig::commit`), each call counted. The `freed` live
/// bytes its deletes take are gone once it is accepted: a sample behind a refusal, and
/// behind the call that follows one, pairs the files with the rows the store still holds.
fn commit(rig: &mut Rig, tally: &mut Tally, edits: Vec<Operation>, freed: u64) {
    let batch = Batch::new(edits).unwrap();
    rig.cost.committed += batch.entries().map(|edit| edit.0.len()).sum::<usize>() as u64;
    rig.cost.deletes += batch.entries().count() as u64;
    rig.commits += 1;
    let modes = [Durability::Relaxed, Durability::Strict];
    let mode = modes[usize::from(rig.commits.is_multiple_of(20))];
    loop {
        let answer = watched(rig, tally, |rig| rig.store.commit(&batch, mode));
        tally.live -= [0, freed][usize::from(answer.is_ok())];
        sample(rig, tally);
        match answer {
            Ok(()) => break,
            Err(refusal) => assert_eq!(refusal, Refusal::Busy),
        }
        tally.busy += 1;
        step(rig, tally);
    }
    tally.commits += 1;
    for _ in 0..CALLS {
        if !step(rig, tally) {
            break;
        }
    }
}

/// A window of 50 rows from `low`, through a handle opened for it over a copy of the
/// files as they stand.
fn cold(rig: &Rig, low: &[u8]) -> Cold {
    let files = rig.volume.bytes.borrow().clone();
    let copy = Rig::new(
        &files,
        rig.store.options,
        rule(Defect::None, rig.store.options),
    );
    let range = Range {
        lo: Bound::Included(low),
        limit: 50,
        ..ALL
    };
    let (store, mut read) = (&copy.store, Cold::default());
    copy.volume.read_trace.replace(Some(Vec::new()));
    let before = store.stepped.get();
    store
        .range(range, &mut |_, _| (read.rows += 1, true).1)
        .unwrap();
    read.passed = (store.stepped.get() - before) as u64 - read.rows;
    for (file, at, bytes) in copy.volume.read_trace.take().unwrap() {
        let run = store.runs.iter().find(|run| run.file.number == file);
        let block = run.is_some_and(|run| at < 16 + run.data_bytes());
        *[&mut read.pages, &mut read.blocks][usize::from(block)] += 1;
        read.bytes += bytes as u64;
    }
    read
}

/// What one drop cost.
#[derive(Clone, Debug)]
struct Dropped {
    tally: Tally,
    committed: u64,
    written: u64,
    calls: u64,
    behind: Cold,
    rest: Cold,
    /// At rest: the bytes in files over live bytes in thousandths, and each run's
    /// length, deletes, most known adjacent and entries.
    ratio: u64,
    runs: Vec<(u64, u64, u64, u64)>,
}

/// Deletes a tenth of `rows` rows from a quarter of the way in, `per` rows a commit,
/// and rests. `keeps` is the seed: a drop that leaves the rows' scattered entries.
fn dropped(files: &Files, rows: u64, per: u64, keeps: bool) -> Result<Dropped, String> {
    let options = Options::default();
    let mut rig = Rig::new(files, options, rule(Defect::None, options));
    let (base, count) = (rows / 4, rows / 10);
    let mut tally = Tally {
        live: 516 * rows + 70,
        ..Tally::default()
    };
    for from in (base..base + count).step_by(per as usize) {
        let to = (from + per).min(base + count);
        let taken = [5, 3][usize::from(keeps)];
        let deleted = |at: u64| keys(at).into_iter().take(taken).map(Operation::Delete);
        let edits = (from..to).flat_map(deleted).collect();
        commit(&mut rig, &mut tally, edits, 516 * (to - from));
    }
    let [low, ..] = keys(base);
    let behind = cold(&rig, &low);
    let most = 256 + 8 * tally.peak.0 as usize / options.slice_bytes;
    let rested = (0..most).any(|_| !step(&mut rig, &mut tally));
    assert!(rested, "{RESTLESS}: {most} maintenance calls");
    rig.volume.serve(&rig.store);
    let rest = cold(&rig, &low);
    // Read before the ranges below, which pass this handle's runs and move what each
    // knows of its adjacent deletes.
    let run = |run: &crate::run::Run| (run.file.length, run.deletes, run.adjacent.get(), run.rows);
    let runs: Vec<_> = rig.store.runs.iter().map(run).collect();
    let (mut entries, mut live) = (0, 0);
    let mut count_live = |key: &[u8], value: &[u8]| {
        (entries, live) = (entries + 1, live + (key.len() + value.len()) as u64);
        true
    };
    rig.store.range(ALL, &mut count_live).unwrap();
    let held = (5 * (rows - count) + 2, 516 * (rows - count) + 70);
    if (entries, live) != held {
        return Err(format!(
            "the drop left entries: the store at rest holds {entries} of {live} B, and the rows kept are {} of {} B",
            held.0, held.1
        ));
    }
    let [first, ..] = keys(base + count);
    let mut next = Vec::new();
    let one = Range {
        lo: Bound::Included(&low),
        limit: 1,
        ..ALL
    };
    rig.store
        .range(one, &mut |key, _| (next = key.to_vec(), true).1)
        .unwrap();
    if next != first || rest.rows != 50 || behind.rows != 50 {
        return Err("the window does not begin at the first row behind the drop".into());
    }
    let disk = rig
        .volume
        .bytes
        .borrow()
        .values()
        .map(Vec::len)
        .sum::<usize>() as u64;
    Ok(Dropped {
        committed: rig.cost.committed,
        written: rig.store.written().maintained,
        calls: rig.cost.calls,
        behind,
        rest,
        ratio: disk * 1000 / live,
        runs,
        tally,
    })
}

fn line(rows: u64, per: u64, drop: &Dropped) -> String {
    let tally = &drop.tally;
    let window = |cold: &Cold| {
        format!(
            "passed {} entries and read {} blocks and {} pages, {} B",
            cold.passed, cold.blocks, cold.pages, cold.bytes
        )
    };
    let merges = |join: bool| tally.merges.iter().filter(move |merge| merge.join == join);
    let oldest: Vec<String> = merges(false)
        .filter(|merge| merge.oldest)
        .map(|merge| format!("{} B owed by {}", merge.bytes, merge.owed))
        .collect();
    let above: Vec<String> = merges(false)
        .filter(|merge| !merge.oldest)
        .map(|merge| format!("{} B owed by {}", merge.bytes, merge.owed))
        .collect();
    format!(
        "{rows} rows, {} deleted, {per} a commit: {} commits, {} answered `Busy`; {} B committed; maintenance wrote {} B in {} calls, \
         {:.1} for a byte committed; {} flushes published, {} of them with runs; {} joins of {} B; merges above the oldest {:?}; \
         the oldest run written {} times: {:?}; most runs listed {}; in files over live {} at the most ({} B over {} B) and {} at rest, \
         {} the space mark; runs at rest (length, deletes, adjacent, entries) {:?}; a cold window of 50 rows from the first deleted key \
         behind the last commit {}, and at rest {}",
        rows / 10,
        tally.commits,
        tally.busy,
        drop.committed,
        drop.written,
        drop.calls,
        drop.written as f64 / drop.committed as f64,
        tally.flushes.0,
        tally.flushes.1,
        merges(true).count(),
        merges(true).map(|merge| merge.bytes).sum::<u64>(),
        above,
        oldest.len(),
        oldest,
        tally.most,
        format_args!("{}.{:03}", tally.ratio / 1000, tally.ratio % 1000),
        tally.peak.0,
        tally.peak.1,
        format_args!("{}.{:03}", drop.ratio / 1000, drop.ratio % 1000),
        ["over", "under"][usize::from(drop.ratio <= 1500)],
        drop.runs,
        window(&drop.behind),
        window(&drop.rest)
    )
}

/// The drop at each size of `EXACT_DROP_ROWS`, in as few commits as the batch limit
/// admits, in commits of 100 rows and of one: each leaves the rows it kept and no
/// other entry, and a window from the first deleted key begins behind the drop.
#[test]
#[ignore = "hourly: a drop of adjacent rows at 8,000 rows, and at the sizes of EXACT_DROP_ROWS"]
fn hourly_a_drop_of_adjacent_rows_by_the_size_of_its_commits() {
    let stated = std::env::var("EXACT_DROP_ROWS").unwrap_or_else(|_| "8000".into());
    for rows in stated
        .split(',')
        .map(|size| size.trim().parse::<u64>().unwrap())
    {
        let files = harness::filled(rows);
        let lines = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for (at, per) in [LIMIT, 100, 1].into_iter().enumerate() {
                let (files, lines) = (&files, &lines);
                scope.spawn(move || {
                    let drop = dropped(files, rows, per, false).unwrap();
                    lines.lock().unwrap().push((at, line(rows, per, &drop)));
                });
            }
        });
        let mut lines = lines.into_inner().unwrap();
        lines.sort();
        for (_, text) in lines {
            println!("{text}");
        }
    }
}

/// The instrument's own check: a drop that leaves the rows' scattered entries is
/// refused, since the store at rest then holds entries of rows it does not hold.
#[test]
#[ignore = "hourly: the drop's instrument refuses a drop that leaves index entries"]
fn hourly_seeded_drop_that_leaves_index_entries_is_refused() {
    let files = harness::filled(8_000);
    let sound = dropped(&files, 8_000, 100, false).unwrap();
    println!("{}", line(8_000, 100, &sound));
    let refusal = dropped(&files, 8_000, 100, true).unwrap_err();
    assert!(refusal.starts_with("the drop left entries"), "{refusal}");
    println!("{refusal}");
}
