//! The edit the marks' harness commits (LLP 1172.026.004 §3 and §5): seven puts and two
//! deletes, whose outbox is a queue. Each commit puts the outbox entry of its sequence and
//! deletes the one before it, so the outbox's deletes lie one after another, and no run
//! older than the one that takes them holds their keys.
//!
//! The keys, each a tuple written as fixed-width text so that it orders as the tuple
//! does: the row `m(thread, time, id)`, 40 bytes under 300; its lookup entry `k(id)`,
//! 16 bytes under the row's key; three index entries of 40 bytes and no value,
//! `a(bucket, thread, time, id)`, which an edit moves to the next of ten buckets, and `b` and
//! `c`, which scatter and stand; the source entry `s("trial")`, one key put again by
//! every edit; and the outbox entry `o(sequence)`, 16 bytes under the row's key, where the
//! sequence is the rows filled and the edit's number.
use super::*;

mod drain;

fn message(at: u64) -> Vec<u8> {
    format!("m{:08}{at:016}{at:015}", at / 100).into_bytes()
}

fn lookup(at: u64) -> Vec<u8> {
    format!("k{at:015}").into_bytes()
}

fn bucket(at: u64, version: u32) -> Vec<u8> {
    let bucket = (at + u64::from(version)) % 10;
    format!("a{bucket}{:07}{at:016}{at:015}", at / 100).into_bytes()
}

fn index(name: char, at: u64) -> Vec<u8> {
    let hash = (at << 8 | name as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    format!("{name}{hash:020}{at:019}").into_bytes()
}

fn outbox(sequence: u64) -> Vec<u8> {
    format!("o{sequence:015}").into_bytes()
}

fn source(sequence: u64) -> Operation {
    Operation::Put(b"strial".to_vec(), sequence.to_be_bytes().to_vec())
}

/// The files of a store of `rows` rows of the harness, at rest in one run, with the
/// outbox entry of the last sequence before the edits.
pub(super) fn filled(rows: u64) -> Files {
    let empty = Volume::new().bytes.take();
    let mut rig = Rig::new(&empty, never_frozen(), RULE);
    let row = |at: u64| {
        [
            Operation::Put(message(at), vec![at as u8; 300]),
            Operation::Put(lookup(at), message(at)),
            Operation::Put(bucket(at, 0), Vec::new()),
            Operation::Put(index('b', at), Vec::new()),
            Operation::Put(index('c', at), Vec::new()),
        ]
    };
    let mut commit = |edits: Vec<Operation>| {
        let batch = Batch::new(edits).unwrap();
        rig.store.commit(&batch, Durability::Relaxed).unwrap();
    };
    for from in (0..rows).step_by(4_000) {
        commit((from..rows.min(from + 4_000)).flat_map(row).collect());
    }
    let last = Operation::Put(outbox(rows - 1), message(rows - 1));
    commit(vec![source(rows - 1), last]);
    assert!(rig.store.choose_job(Chosen::Flush(0)));
    rig.rest();
    assert_eq!(rig.store.runs.len(), 1);
    drop(rig.store);
    rig.volume.bytes.take()
}

/// The harness's edit of row `at`, the `edit`th over a store filled with `rows`.
fn edited(rows: u64, at: u64, version: u32, edit: u64) -> Vec<Operation> {
    let sequence = rows + edit;
    vec![
        Operation::Put(message(at), vec![edit as u8; 300]),
        Operation::Put(lookup(at), message(at)),
        Operation::Put(bucket(at, version + 1), Vec::new()),
        Operation::Put(index('b', at), Vec::new()),
        Operation::Put(index('c', at), Vec::new()),
        source(sequence),
        Operation::Put(outbox(sequence), message(at)),
        Operation::Delete(bucket(at, version)),
        Operation::Delete(outbox(sequence - 1)),
    ]
}

/// `edits` of the harness over the filled store, each of a scattered row. The window is
/// the last 198 rows, the outbox entry and the source entry: between the last row and
/// the outbox entry it passes every outbox key that is stored as a delete.
pub(super) fn arrive(files: &Files, rows: u64, edits: u64, options: Options, rule: Rule) -> Cost {
    arrive_behind(files, rows, edits, options, rule, u64::MAX)
}

/// That arrival with the handle closed and opened again behind each `open` edits, so
/// that its runs hold their roots alone.
fn arrive_behind(
    files: &Files,
    rows: u64,
    edits: u64,
    options: Options,
    rule: Rule,
    open: u64,
) -> Cost {
    let mut rig = Rig::new(files, options, rule);
    rig.cost.retained = rig.store.runs.iter().map(|run| run.file.length).sum();
    rig.cost.rows = rig.store.runs.iter().map(|run| run.rows).sum();
    let mut versions = vec![0u32; rows as usize];
    let mut keys = [message(rows - (WINDOW - 2)), outbox(0), outbox(rows - 1)];
    for edit in 0..edits {
        let at = ((edit.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) * rows) >> 32;
        let version = &mut versions[at as usize];
        rig.commit(edited(rows, at, *version, edit));
        *version += 1;
        if (edit + 1) % open == 0 {
            rig.reopen();
        }
        keys[1..].clone_from_slice(&[outbox(rows + edit - 1), outbox(rows + edit)]);
        if rig.commits % 1_000 == 0 {
            rig.sample(&keys);
        }
    }
    rig.finish(&keys)
}

/// The store of 8,000 rows of the harness that the checks of every build share.
fn small() -> &'static Files {
    static FILES: std::sync::OnceLock<Files> = std::sync::OnceLock::new();
    FILES.get_or_init(|| filled(8_000))
}

/// The write law on the harness's edit (W10), at an eighth of the marks' sizes: the
/// oldest run is written once for each time the run above it fills its level or its
/// share in deletes that hide a row, and not for the outbox's deletes, which hide none.
/// The seed is a writer that keeps every delete while a run is listed behind its
/// output: each third flush then holds more outbox deletes one after another than a run
/// may keep, and the oldest run is written for them.
#[test]
fn the_harness_edit_writes_the_oldest_run_for_its_level_and_its_share_alone() {
    let options = eighth();
    for (defect, law, oldest) in [
        (Defect::None, Ok(()), 1),
        (Defect::DeletesKeptToOldest, Err(WRITTEN), 5),
    ] {
        let rule = rule(defect, options);
        let cost = arrive(small(), 8_000, 2_000, options, rule);
        println!("{}", line(8_000, rule, &cost));
        assert_eq!(write_law(&cost, options), law);
        assert_eq!(read_law(&cost, options, super::edits(2_000, true)), Ok(()));
        assert_eq!(cost.oldest, oldest, "{cost:?}");
    }
}

fn line(rows: u64, rule: Rule, cost: &Cost) -> String {
    let [met, spared, asked] = cost.spared;
    let stretch = cost.runs.iter().map(|run| run.1).max().unwrap_or(0);
    format!(
        "{} | writers met {met} deletes over older runs, wrote {} and asked {asked} runs; \
         the longest stretch a run holds at rest {stretch}; maintenance took {:?}; the \
         arrival made {} file reads of {} B",
        super::line(rows, Arrival::Queue(cost.deletes / 2), rule, cost),
        met - spared,
        cost.spent,
        cost.read.0,
        cost.read.1
    )
}

/// What a writer's asks cost (W10). The workload is the deletes a job meets and the runs
/// behind its output; an ask is one test of a filter of 16 bytes in a leaf entry of that
/// run's index. Asked in rising order with no page held, the keys read each index page
/// they reach once and no block; with the pages held they read nothing. A key the run
/// holds is never answered no. A key it does not hold is answered yes where the filter of
/// the block it would lie in has its six bits: under 2 times in 100 in a block of eleven
/// rows, and most times in a block of 85 index entries, whose keys fill the filter.
/// Returns the keys asked of each kind, the reads with no page held and with every page
/// held, and the keys the run does not hold that it answered yes for, beside rows, in
/// the outbox and among index entries.
fn asks(files: &Files, rows: u64, defect: Defect) -> Result<[u64; 6], &'static str> {
    let rig = Rig::new(files, never_frozen(), rule(defect, never_frozen()));
    let (store, run) = (&rig.store, &rig.store.runs[0]);
    let mut keys = Vec::new();
    for at in (0..rows).step_by(7) {
        let beside = [message(at), b"a".to_vec()].concat();
        keys.push((bucket(at, 0), 0));
        keys.extend([(beside, 1), (outbox(rows + at), 2), (bucket(at, 1), 3)]);
    }
    keys.sort();
    let pass = |limit: usize| {
        run.keep(limit);
        rig.volume.read_trace.replace(Some(Vec::new()));
        let (mut path, mut yes) = (crate::run::Path::default(), [0; 4]);
        for (key, kind) in &keys {
            let files = &mut *store.files.borrow_mut();
            let may = run.may_hold(files, &mut path, key, store.defect).unwrap();
            yes[*kind] += u64::from(may);
        }
        (rig.volume.read_trace.take().unwrap(), yes)
    };
    let (cold, yes) = pass(0);
    pass(store.options.index_cache_bytes);
    let (warm, _) = pass(store.options.index_cache_bytes);
    let pages: BTreeSet<u64> = cold.iter().map(|read| read.1).collect();
    let block = cold.iter().any(|read| read.1 < 16 + run.data_bytes());
    let each = keys.len() as u64 / 4;
    if yes[0] != each {
        return Err("a run answered no for a key it holds");
    } else if block || cold.len() != pages.len() || !warm.is_empty() {
        return Err("an ask read a block, a page twice or a page the run held");
    }
    Ok([
        each,
        cold.len() as u64,
        warm.len() as u64,
        yes[1],
        yes[2],
        yes[3],
    ])
}

/// The asks' law at one size, with the seed that reads a page twice.
fn asked(files: &Files, rows: u64) {
    let [each, cold, warm, rows_yes, outbox_yes, index_yes] =
        asks(files, rows, Defect::None).unwrap();
    println!(
        "{rows} rows: {each} keys of each kind asked of one run read {cold} index pages \
         with none held and {warm} with all held; of the keys it does not hold it \
         answered yes for {rows_yes} beside rows, {outbox_yes} in the outbox and \
         {index_yes} among index entries"
    );
    assert!(each >= rows / 7 && rows_yes * 50 <= each, "{rows_yes}");
    assert!(cold <= rows / 100 + 2, "{cold} pages");
    let twice = asks(files, rows, Defect::PageTwice);
    assert_eq!(
        twice,
        Err("an ask read a block, a page twice or a page the run held")
    );
}

#[test]
fn a_writers_asks_read_each_index_page_once_and_no_block() {
    asked(&filled(1_000), 1_000);
}

#[test]
#[ignore = "hourly: the asks' law at 8,000 rows"]
fn hourly_a_writers_asks_read_each_index_page_once_and_no_block() {
    asked(small(), 8_000);
}

/// One size of the table: each arrival under the writer that keeps every delete while a
/// run is behind its output, which is the rule before, and under the engine's.
fn table(rows: u64, edits: u64) {
    let options = Options::default();
    let rules = [Defect::DeletesKeptToOldest, Defect::None].map(|defect| Rule {
        name: ["a delete written wherever a run is behind", "the engine's"]
            [usize::from(defect == Defect::None)],
        ..rule(defect, options)
    });
    let (harness, marks) = (filled(rows), fill(rows));
    let never = u64::MAX;
    let moves = super::edits(edits, true);
    type Case<'a> = (&'a str, Box<dyn Fn(Rule) -> Cost + Sync + 'a>);
    let cases: Vec<Case> = vec![
        (
            "the harness's edit",
            Box::new(|rule| arrive(&harness, rows, edits, options, rule)),
        ),
        (
            "an edit that moves an index entry, its outbox entry left",
            Box::new(|rule| super::arrive(&marks, rows, moves, options, rule, never)),
        ),
        (
            "a queue of 200 rows alone",
            Box::new(|rule| {
                super::arrive(&marks, rows, Arrival::Queue(edits), options, rule, never)
            }),
        ),
        (
            "a thread of 3,000 rows deleted",
            Box::new(|rule| {
                super::arrive(&marks, rows, Arrival::Thread(3_000), options, rule, never)
            }),
        ),
        (
            "3,000 rows deleted and put again, ten times",
            Box::new(|rule| undone(&marks, rows, options, rule)),
        ),
        (
            "a fill in batches of 100 rows",
            Box::new(|rule| refilled(rows, options, rule)),
        ),
    ];
    let jobs: Vec<_> = (0..cases.len() * 2).collect();
    let (next, lines) = (AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| loop {
                let Some(&at) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else {
                    break;
                };
                let (case, rule) = (&cases[at / 2], rules[at % 2]);
                let cost = (case.1)(rule);
                let text = format!("{} | {}", case.0, line(rows, rule, &cost));
                lines.lock().unwrap().push((at, text, cost));
            });
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort_by_key(|line| line.0);
    println!("\nthe table at {rows} rows, {edits} edits:");
    for (at, text, cost) in &lines {
        println!("{text}");
        if at % 2 == 1 {
            assert_eq!(space_law(cost, options), Ok(()), "{text}");
            assert_eq!(
                read_law(cost, options, super::edits(edits, true)),
                Ok(()),
                "{text}"
            );
        }
    }
    let cost = |at: usize| &lines[at].2;
    // The harness's edit keeps the write law under the engine's rule and not before.
    assert_eq!(write_law(cost(1), options), Ok(()));
    assert_eq!(write_law(cost(0), options), Err(WRITTEN));
    // A thread's deletes are of rows the oldest run holds: every one is written, and
    // they owe by the stretch as before. A fill has no delete and is written the same.
    assert_eq!((cost(7).spared[1], cost(7).oldest), (0, cost(6).oldest));
    assert_eq!(
        (cost(11).written, cost(11).spared),
        (cost(10).written, [0; 3])
    );
}

/// 3,000 rows of the marks' store deleted one after another in commits of 100, with their
/// index entries, and put again, ten times over.
fn undone(files: &Files, rows: u64, options: Options, rule: Rule) -> Cost {
    let mut rig = Rig::new(files, options, rule);
    rig.cost.retained = rig.store.runs.iter().map(|run| run.file.length).sum();
    rig.cost.rows = rig.store.runs.iter().map(|run| run.file.length).sum();
    let base = rows / 4;
    let keys = |at: u64| [name('r', at), name('t', at), scattered(at, 0)];
    for _ in 0..10 {
        for from in (base..base + 3_000).step_by(100) {
            let deleted = |at: u64| keys(at).map(Operation::Delete);
            rig.commit((from..from + 100).flat_map(deleted).collect());
        }
        for from in (base..base + 3_000).step_by(100) {
            let put = |at: u64| {
                let [row, thread, index] = keys(at);
                let row = Operation::Put(row, vec![at as u8; 300]);
                [
                    row,
                    Operation::Put(thread, Vec::new()),
                    Operation::Put(index, Vec::new()),
                ]
            };
            rig.commit((from..from + 100).flat_map(put).collect());
        }
    }
    rig.finish(&[name('r', base), name('p', 0), name('r', base)])
}

/// The marks' rows committed 100 a batch into an empty store, with no delete.
fn refilled(rows: u64, options: Options, rule: Rule) -> Cost {
    let empty = Volume::new().bytes.take();
    let mut rig = Rig::new(&empty, options, rule);
    for from in (0..rows).step_by(100) {
        let row = |at: u64| {
            let row = Operation::Put(name('r', at), vec![at as u8; 300]);
            let thread = Operation::Put(name('t', at), Vec::new());
            [row, thread, Operation::Put(scattered(at, 0), Vec::new())]
        };
        rig.commit((from..from + 100).flat_map(row).collect());
    }
    rig.finish(&[name('r', 0), name('p', 0), name('r', 0)])
}

#[test]
#[ignore = "hourly: each arrival before the rule and under it at 64,000 rows"]
fn hourly_a_delete_no_older_run_can_hold_on_each_arrival_at_64_000_rows() {
    table(64_000, 30_000);
}

/// 10,000 edits of the harness before the rule and under it, as a reading.
fn read_at(rows: u64) {
    let (options, files) = (Options::default(), filled(rows));
    for defect in [Defect::DeletesKeptToOldest, Defect::None] {
        let rule = rule(defect, options);
        let cost = arrive(&files, rows, 10_000, options, rule);
        println!("10,000 edits of the harness | {}", line(rows, rule, &cost));
    }
}

#[test]
#[ignore = "hourly: each arrival before the rule and under it at 512,000 rows"]
fn hourly_a_delete_no_older_run_can_hold_on_each_arrival_at_512_000_rows() {
    table(512_000, 30_000);
    read_at(512_000);
}

#[test]
#[ignore = "hourly: the harness's edit before the rule and under it at 1,000,000 rows"]
fn hourly_the_harness_edit_at_1_000_000_rows() {
    read_at(1_000_000);
}

/// What the charge of a slice's asks costs the harness's edit, as a reading: 30,000 edits
/// with the pages held and with the handle opened again behind each 500, under a writer
/// whose slices are charged nothing for the pages its asks read and under the engine's.
fn charged(rows: u64) {
    let (options, files) = (Options::default(), filled(rows));
    let cases = [
        (u64::MAX, false),
        (u64::MAX, true),
        (500, false),
        (500, true),
    ];
    let lines = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for (at, (open, charged)) in cases.into_iter().enumerate() {
            let (files, lines) = (&files, &lines);
            scope.spawn(move || {
                let defect = [Defect::AsksUncharged, Defect::None][usize::from(charged)];
                let cost = arrive_behind(files, rows, 30_000, options, rule(defect, options), open);
                lines.lock().unwrap().push((at, open, charged, cost));
            });
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort_by_key(|line| line.0);
    for (_, open, charged, cost) in &lines {
        println!(
            "{rows} rows, 30,000 edits of the harness, {}, asks {}: {} maintenance calls in \
             {:?}, {} B written by maintenance, the oldest run written {} times",
            ["the pages held", "an open behind each 500"][usize::from(*open != u64::MAX)],
            ["uncharged", "charged"][usize::from(*charged)],
            cost.calls,
            cost.spent,
            cost.written,
            cost.oldest
        );
    }
    // The charge changes no byte written while the handle is kept. An open cuts the job
    // in flight, which the next handle writes again from its start, and the charge moves
    // where a join or a merge stands at an open: behind an open at each 500 edits the
    // bytes written are within 1 in 100. A run holds no page of its index when it is
    // published or found, so the asks behind a publication are charged the pages they
    // read once: under 1 call in 1,000 more with the handle kept, and under 2 in 100
    // behind an open at each 500 edits.
    for (at, most) in [(0, 1_001), (2, 1_020)] {
        let (uncharged, charged) = (&lines[at].3, &lines[at + 1].3);
        let apart = uncharged.written.abs_diff(charged.written);
        assert!(
            apart * 100 <= uncharged.written * u64::from(at == 2),
            "{apart}"
        );
        assert!(charged.calls >= uncharged.calls);
        assert!(charged.calls * 1_000 <= uncharged.calls * most);
    }
}

#[test]
#[ignore = "hourly: what the charge of a slice's asks costs the harness's edit at 64,000 rows"]
fn hourly_the_charge_of_asks_on_the_harness_edit_at_64_000_rows() {
    charged(64_000);
}

#[test]
#[ignore = "hourly: what the charge of a slice's asks costs the harness's edit at 512,000 rows"]
fn hourly_the_charge_of_asks_on_the_harness_edit_at_512_000_rows() {
    charged(512_000);
}
