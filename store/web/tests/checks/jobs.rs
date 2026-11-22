//! A list of runs (LLP 1172.026.004.000 §6 and §7, LLP 1172.026.004 §5): a job of each
//! kind crashed at every cut with the independent reader beside the store, the read law's
//! counts through one, two and four runs, and the list's refusals at open.
use super::crash_schedules::View;
use super::run_law::key_bytes;
use super::{churn::Volume, *};
use exact_store_api::{Bound, Operation};
use exact_store_faults::Image;
use exact_store_reader::{read, Outcome};

mod cuts;
mod long_keys;
mod policy_cuts;
mod spared;

const DIR: &str = "";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Start,
    Rewrite,
    Publish,
    Reclaim,
}

#[derive(Debug, Eq, PartialEq)]
enum What {
    Open,
    List,
    Range,
    Point,
    Reader,
    Settle,
}

type Finding = (Phase, What);

fn put(number: u32, byte: u8, bytes: usize) -> Operation {
    Operation::Put(key_bytes(number).to_vec(), vec![byte; bytes])
}

fn delete(number: u32) -> Operation {
    Operation::Delete(key_bytes(number).to_vec())
}

/// Commits the edits strictly and applies them to the rows a reader must then see.
fn commit(store: &mut impl Store, rows: &mut View, edits: Vec<Operation>) {
    for edit in &edits {
        match edit {
            Operation::Put(key, value) => rows.insert(key.clone(), value.clone()),
            Operation::Delete(key) => rows.remove(key),
        };
    }
    store
        .commit(&Batch::new(edits).unwrap(), Durability::Strict)
        .unwrap();
}

fn settle(disk: &Files, store: &mut WebStore<CountedFiles>) -> Result<(), Refusal> {
    for _ in 0..4_096 {
        serve(disk, store, true);
        if !store.maintain()? {
            serve(disk, store, true);
            return Ok(());
        }
    }
    panic!("maintenance did not settle");
}

/// Keys 1 to 40 are every key the schedule touches.
const UNIVERSE: std::ops::RangeInclusive<u32> = 1..=40;

/// Three runs, the newer two with deletes of keys the oldest holds, a put above a delete
/// and an empty value beside one, and the rows they read as. Above them `extra` runs
/// more, each with a delete of a key the oldest holds, an empty value and a put.
fn source(extra: u32) -> (Image, View) {
    let mut driver = Driver::new(TestHost::default());
    driver.inner.options.slice_bytes = 1_200;
    let disk = driver.prepare(Path::new(DIR));
    let mut store = driver.inner.open(Path::new(DIR), 1).unwrap();
    let mut rows = View::new();
    let mut layers = vec![
        (1..=24).map(|n| put(n, 1, 300)).collect::<Vec<_>>(),
        vec![
            delete(3),
            delete(6),
            delete(9),
            put(2, 2, 300),
            put(4, 2, 0),
            put(30, 2, 300),
        ],
        vec![
            delete(4),
            delete(12),
            put(6, 3, 300),
            put(9, 3, 0),
            put(31, 3, 300),
        ],
    ];
    for run in 0..extra {
        let (byte, key) = (4 + run as u8, 14 + 2 * run);
        layers.push(vec![
            delete(key),
            put(key + 1, byte, 0),
            put(34 + run, byte, 300),
        ]);
    }
    for edits in layers {
        commit(&mut store, &mut rows, edits);
        assert!(store.choose_job(Chosen::Flush(0)));
        settle(&disk, &mut store).unwrap();
    }
    let deletes: Vec<_> = store.runs.iter().map(|run| run.deletes).collect();
    let (above, below) = deletes.split_at(extra as usize);
    assert!(above.iter().all(|&deletes| deletes == 1), "{deletes:?}");
    assert_eq!(
        below,
        [2, 3, 0],
        "deletes in the newer two runs of the three"
    );
    let oldest = store.runs.last().unwrap();
    assert!(oldest.blocks(&mut *store.files.borrow_mut()).len() >= 2);
    (disk.crash().resolve("-").unwrap(), rows)
}

/// What one image of a crash must be: a store that opens on a list a manifest named, reads
/// the accepted rows by range, by get and by one batched get of every key, agrees with the
/// independent reader, and keeps those rows through maintenance to idle.
fn verify(
    image: &Image,
    rows: &View,
    lists: &[Vec<FileNumber>],
    defect: Defect,
) -> Result<(), What> {
    let disk = Files::from_image(image.clone());
    let driver = directory(TestHost::with_disk(disk.clone()), defect);
    let mut store = driver.open(Path::new(DIR), 1).map_err(|_| What::Open)?;
    let listed = store.listed();
    if !lists.contains(&listed) {
        return Err(What::List);
    }
    let read_rows = |store: &WebStore<CountedFiles>, what: What| {
        let mut found = View::new();
        let visit =
            &mut |key: &[u8], value: &[u8]| found.insert(key.to_vec(), value.to_vec()).is_none();
        if store.range(ALL, visit) != Ok(()) || found != *rows {
            return Err(what);
        }
        Ok(())
    };
    read_rows(&store, What::Range)?;
    let keys: Vec<_> = UNIVERSE.map(key_bytes).collect();
    let wanted: Vec<_> = keys.iter().map(|key| rows.get(&key[..]).cloned()).collect();
    let asked: Vec<&[u8]> = keys.iter().map(|key| &key[..]).collect();
    let single: Result<Vec<_>, _> = asked.iter().map(|key| store.get(key)).collect();
    if single.as_ref() != Ok(&wanted) || store.get_many(&asked) != Ok(wanted) {
        return Err(What::Point);
    }
    let plain = image.iter().map(|(file, bytes)| (*file, bytes.to_vec()));
    let reader = match read(&plain.collect()) {
        Outcome::Store(reader) => reader,
        _ => return Err(What::Reader),
    };
    let same = reader
        .rows
        .iter()
        .map(|(key, value)| (key, value))
        .eq(rows.iter());
    if !same || reader.runs != listed {
        return Err(What::Reader);
    }
    let job = [
        Defect::MergeDropsDelete,
        Defect::AsksPastTheRunBehind,
        Defect::AsksAMovedPlaceTwice,
    ];
    if job.contains(&defect) {
        // That seed is judged on the job the schedule chose, not on those settling starts.
        store.defect = Defect::None;
    }
    settle(&disk, &mut store).map_err(|_| What::Settle)?;
    read_rows(&store, What::Settle)
}

/// Runs one chosen job over the source, crashing before every file call of every
/// maintenance call and after each, with a strict commit while the job is under way.
/// Answers the images verified and the calls the job took.
fn explore(
    (extra, chosen): (u32, Chosen),
    defect: Defect,
    search: (usize, usize),
) -> Result<(usize, usize), Finding> {
    let (image, mut rows) = source(extra);
    let disk = Files::from_image(image);
    let mut driver = directory(TestHost::with_disk(disk.clone()), defect);
    driver.inner.options.slice_bytes = 1_200;
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    let before = store.listed();
    // Deletes of a key only the oldest run holds and of one the newest holds, beside puts.
    let edits = vec![delete(5), delete(31), put(7, 4, 40), put(32, 4, 300)];
    commit(&mut store, &mut rows, edits);
    assert!(store.choose_job(chosen), "{chosen:?}");
    let (mut checked, mut calls, mut interleaved) = (BTreeSet::new(), 0, false);
    let mut job = None;
    loop {
        serve(&disk, &store, false);
        let phase = match store.rewrite.as_ref().or(store.merge.as_ref()) {
            _ if store.retired.is_some() => Phase::Reclaim,
            Some(rewrite) if rewrite.ready().is_some() => Phase::Publish,
            Some(_) => Phase::Rewrite,
            None => Phase::Start,
        };
        driver.host.trace.replace(Some(Vec::new()));
        let more = store.maintain().unwrap();
        let mut cuts = driver.host.trace.take().unwrap();
        cuts.push(disk.crash());
        if let Some(rewrite) = store.rewrite.as_ref().or(store.merge.as_ref()) {
            job = Some((rewrite.job, rewrite.file));
        }
        // The lists a manifest named: the one before the job, and the one its publish leaves.
        let mut lists = vec![before.clone()];
        if let Some((job, output)) = job {
            let mut after = before.clone();
            after.splice(job.from..job.to, [output]);
            lists.push(after);
        }
        for crash in cuts {
            for image in crash.states(17, search.0, search.1).images.into_keys() {
                if checked.insert((image.clone(), rows.clone())) {
                    verify(&image, &rows, &lists, defect).map_err(|what| (phase, what))?;
                }
            }
        }
        calls += 1;
        serve(&disk, &store, true);
        if phase == Phase::Rewrite && !interleaved {
            // A delete of a key an input run may hold, acknowledged while the job runs.
            commit(&mut store, &mut rows, vec![delete(8), put(33, 5, 300)]);
            interleaved = true;
        }
        if !more {
            break;
        }
    }
    assert!(interleaved && store.rewrite.is_none() && store.merge.is_none());
    let (job, output) = job.unwrap();
    assert_eq!(store.listed().len(), before.len() + 1 - (job.to - job.from));
    assert!(store.listed().contains(&output));
    Ok((checked.len(), calls))
}

/// A merge of two runs with a flush that the policy starts after `after` of the merge's
/// calls and runs ahead of it: on top of the list where the merge holds the newest run,
/// and with the newest run where it does not. Crashes before every file call of every
/// call and after each. Answers the images verified and whether both jobs were in flight.
fn explore_pair(
    (extra, merge): (u32, Chosen),
    after: usize,
    defect: Defect,
    pressed: bool,
    search: (usize, usize),
) -> Result<(usize, bool), Finding> {
    let (image, mut rows) = source(extra);
    let disk = Files::from_image(image);
    let mut driver = directory(TestHost::with_disk(disk.clone()), defect);
    driver.inner.options.slice_bytes = 1_200;
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    assert!(store.choose_job(merge), "{merge:?}");
    // Every list a manifest has named so far.
    let mut lists = vec![store.listed()];
    let (mut checked, mut calls, mut both) = (BTreeSet::new(), 0, false);
    loop {
        serve(&disk, &store, false);
        if calls == after {
            let edits = vec![delete(5), delete(31), put(7, 4, 40), put(32, 4, 300)];
            commit(&mut store, &mut rows, edits);
            store.options.freeze_bytes = 0;
            store.pressed = pressed;
        }
        let phase = match (&store.rewrite, &store.merge) {
            _ if store.retired.is_some() => Phase::Reclaim,
            (Some(job), _) | (None, Some(job)) if job.ready().is_some() => Phase::Publish,
            (None, None) => Phase::Start,
            _ => Phase::Rewrite,
        };
        driver.host.trace.replace(Some(Vec::new()));
        let more = store.maintain().map_err(|_| (phase, What::Settle))?;
        let mut cuts = driver.host.trace.take().unwrap();
        cuts.push(disk.crash());
        both |= store.rewrite.is_some() && store.merge.is_some();
        if !lists.contains(&store.listed()) {
            lists.push(store.listed());
        }
        for crash in cuts {
            for image in crash.states(17, search.0, search.1).images.into_keys() {
                if checked.insert((image.clone(), rows.clone())) {
                    verify(&image, &rows, &lists, defect).map_err(|what| (phase, what))?;
                }
            }
        }
        calls += 1;
        serve(&disk, &store, true);
        if !more {
            break;
        }
    }
    Ok((checked.len(), both))
}

/// The merges of two runs over the three, and over five runs the join of the three newest
/// and the merge of the two oldest, where the flush's run is the list's sixth: each with
/// the flush begun after each of the merge's calls in `steps`.
const PAIRS: [(u32, Chosen); 4] = [
    (0, Chosen::Newest),
    (0, Chosen::Oldest),
    (2, Chosen::Join(3)),
    (2, Chosen::Oldest),
];

fn every_pair(steps: impl Iterator<Item = usize> + Clone, search: (usize, usize), floor: usize) {
    let start = std::time::Instant::now();
    for merge in PAIRS {
        let (mut images, mut pairs) = (0, 0);
        for after in steps.clone() {
            let (checked, both) = explore_pair(merge, after, Defect::None, false, search).unwrap();
            images += checked;
            pairs += usize::from(both);
        }
        println!("a flush ahead of {merge:?}: {images} crash images, both jobs in flight in {pairs} schedules");
        assert!(
            images >= floor && pairs >= 1,
            "{merge:?}: {images} images, {pairs} schedules"
        );
    }
    println!("pairs: {:?}", start.elapsed());
}

#[test]
#[ignore = "hourly: every cut of a flush ahead of a merge"]
fn a_flush_ahead_of_a_merge_recovers_at_every_cut() {
    every_pair([1].into_iter(), (12, 3), 40);
}

#[test]
#[ignore = "hourly: the flush begun after every call of each merge, with a wider search"]
fn hourly_a_flush_ahead_of_a_merge_recovers_at_every_cut() {
    every_pair(0..12, (96, 16), 400);
}

/// A flush into the run a merge holds leaves that merge reading a run its inputs are
/// not, and its publication loses what the flush put there. A flush takes such a run
/// only where it takes every run, as after a commit refused for room: that flush gives
/// the merge up, at every cut, and the seed does not: its merge goes on over a list
/// that no longer holds its inputs, which the explorer stops at as a panic.
#[test]
#[ignore = "hourly: seeded flushes into a sealed run"]
fn seeded_flush_into_a_sealed_run_is_refused() {
    let pair = |merge, defect, pressed| explore_pair(merge, 1, defect, pressed, (12, 3));
    for merge in [
        (0, Chosen::Newest),
        (0, Chosen::Oldest),
        (2, Chosen::Join(3)),
    ] {
        let found = std::panic::catch_unwind(|| pair(merge, Defect::FlushIntoSealed, true));
        println!("a flush into the runs of {merge:?}: {found:?}");
        assert!(!matches!(found, Ok(Ok(_))), "{found:?}");
        let honest = pair(merge, Defect::None, true);
        assert!(honest.is_ok(), "{honest:?}");
        assert!(pair(merge, Defect::FlushIntoSealed, false).is_ok());
    }
}

/// Over the three runs: the frozen memtable on top as a run of its own, over the newest
/// run, over every run, and the two newest and the two oldest runs alone. Over five runs
/// the join of the three newest, and over six, a full list, the frozen memtable with the
/// two newest. Each is the count of runs above the three, and the job.
const KINDS: [(u32, Chosen); 7] = [
    (0, Chosen::Flush(0)),
    (0, Chosen::Flush(1)),
    (0, Chosen::Flush(3)),
    (0, Chosen::Newest),
    (0, Chosen::Oldest),
    (2, Chosen::Join(3)),
    (3, Chosen::Flush(2)),
];

fn every_job(search: (usize, usize), floor: usize) {
    let start = std::time::Instant::now();
    for chosen in KINDS {
        let (images, calls) = explore(chosen, Defect::None, search).unwrap();
        println!("job {chosen:?}: {images} distinct crash images over {calls} maintenance calls");
        assert!(
            images >= floor,
            "{chosen:?} was verified on {images} images"
        );
    }
    println!("jobs: {:?}", start.elapsed());
}

#[test]
#[ignore = "hourly: every cut of a job of each kind"]
fn a_job_of_each_kind_recovers_at_every_cut() {
    every_job((12, 3), 40);
}

#[test]
#[ignore = "a wider search of each cut"]
fn hourly_a_job_of_each_kind_recovers_at_every_cut() {
    every_job((96, 16), 40);
}

/// A merge that is not into the oldest run and drops a delete shows the key again from an
/// older run once its publish survives. A get that reads past a delete and a range that
/// shows a hidden entry are refused on the first image. The reference refuses the three
/// seeds in every build (`seeded_jobs_differ_from_the_reference`), in live reads, and
/// the first case below in every build on the image a crash at its publish leaves.
#[test]
fn a_seeded_merge_that_loses_a_delete_is_refused_on_a_recovered_publish_image() {
    let found = explore((0, Chosen::Newest), Defect::MergeDropsDelete, (12, 3)).map(drop);
    assert_eq!(found, Err((Phase::Publish, What::Range)));
}

#[test]
#[ignore = "hourly: the seeded lists at every cut, as the law they break is read"]
fn seeded_lists_that_lose_a_delete_are_refused() {
    let found = |chosen, defect| explore((0, chosen), defect, (12, 3)).map(drop);
    assert_eq!(
        found(Chosen::Flush(1), Defect::MergeDropsDelete),
        Err((Phase::Publish, What::Range))
    );
    // The join of three runs above two more keeps its deletes, and so does a flush that
    // takes the two newest runs of a full list.
    for kind in [(2, Chosen::Join(3)), (3, Chosen::Flush(2))] {
        assert_eq!(
            explore(kind, Defect::MergeDropsDelete, (12, 3)).map(drop),
            Err((Phase::Publish, What::Range)),
            "{kind:?}"
        );
    }
    // Into the oldest run a delete is dropped by the rule, so the seed changes nothing.
    assert_eq!(found(Chosen::Oldest, Defect::MergeDropsDelete), Ok(()));
    assert_eq!(
        found(Chosen::Newest, Defect::ReadPastDelete),
        Err((Phase::Start, What::Point))
    );
    assert_eq!(
        found(Chosen::Newest, Defect::RangePastDelete),
        Err((Phase::Start, What::Range))
    );
}

const VALUE: usize = 300;
const READS: &str = "a read through the list read a block or a page the law does not give it";
const ANSWERS: &str = "a read through the list answered other rows";

/// A settled store of `runs` runs under the laws' keys. Row `n` is put by the run
/// `n % runs` levels above the oldest, and each run above the oldest deletes every eighth
/// row of the run below it.
pub(super) fn layered(
    runs: u32,
    each: u32,
    options: Options,
    defect: Defect,
) -> (Volume, WebStore<Volume>) {
    let volume = Volume::new();
    let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    directory.defect = defect;
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    for level in 0..runs {
        let rows = (0..each).map(|row| row * runs + level);
        let below = rows
            .clone()
            .filter(|row| level > 0 && deleted(row - 1, runs));
        let mut edits: Vec<_> = rows.map(|row| put(row, level as u8 + 1, VALUE)).collect();
        edits.extend(below.map(|row| delete(row - 1)));
        for batch in edits.chunks(1_000) {
            let batch = Batch::new(batch.iter().cloned()).unwrap();
            store.commit(&batch, Durability::Relaxed).unwrap();
        }
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        while {
            volume.serve(&store);
            store.maintain().unwrap()
        } {}
        volume.serve(&store);
    }
    assert_eq!(store.runs.len(), runs as usize);
    (volume, store)
}

/// Whether the run above the one that puts `row` deletes it.
fn deleted(row: u32, runs: u32) -> bool {
    row % runs + 1 < runs && (row / runs) % 8 == 7
}

/// The place in the list, newest first, of the run that answers `row`, and its answer.
fn answer(row: u32, runs: u32) -> (usize, Option<Vec<u8>>) {
    let level = row % runs;
    if deleted(row, runs) {
        return ((runs - level - 2) as usize, None);
    }
    (
        (runs - level - 1) as usize,
        Some(vec![level as u8 + 1; VALUE]),
    )
}

/// The data blocks and the pages of the index one operation read from each run, and
/// whether it read any place twice.
fn traced(
    volume: &Volume,
    store: &WebStore<Volume>,
    operation: impl FnOnce(),
) -> (Vec<(u64, u64)>, bool) {
    volume.read_trace.replace(Some(Vec::new()));
    operation();
    let mut reads = volume.read_trace.take().unwrap();
    let mut counts = vec![(0, 0); store.runs.len()];
    for &(file, at, _) in &reads {
        let run = store.runs.iter().position(|run| run.file.number == file);
        let run = run.expect("a read of a file that is not a listed run");
        if at >= 16 + store.runs[run].data_bytes() {
            counts[run].1 += 1;
        } else {
            counts[run].0 += 1;
        }
    }
    reads.sort_unstable();
    (counts, reads.windows(2).any(|pair| pair[0] == pair[1]))
}

#[derive(Debug, Default)]
struct ReadCounts {
    gets: u64,
    /// The runs above the answering one that gets passed, and the blocks read from them.
    passed: u64,
    false_positives: u64,
    misses: u64,
    miss_blocks: u64,
    range_blocks: u64,
}

/// The read law (LLP 1172.026.004 §5) through a list: a get reads one block of the run
/// that answers, none of an older run, and of each newer run a block only where its filter
/// passes a key it does not hold, under 2 in 100. A key no run holds reads a block only so.
/// A batched get and a range read each block and page once.
fn list_law(runs: u32, each: u32, defect: Defect) -> Result<ReadCounts, &'static str> {
    let (volume, store) = layered(runs, each, super::tree_law::options(), defect);
    let depth: Vec<_> = store
        .runs
        .iter()
        .map(|run| run.depth() as u64 - 1)
        .collect();
    let mut counts = ReadCounts::default();
    let total = runs * each;
    for warm in [false, true] {
        for row in (0..total).step_by(3) {
            let (place, wanted) = answer(row, runs);
            let key = key_bytes(row);
            let (reads, twice) = traced(&volume, &store, || {
                assert_eq!(store.get(&key), Ok(wanted.clone()), "row {row}");
            });
            let above: u64 = reads[..place].iter().map(|read| read.0).sum();
            let pages =
                |range: std::ops::Range<usize>| -> u64 { range.map(|at| reads[at].1).sum() };
            if twice
                || reads[place].0 != 1
                || reads[..place].iter().any(|read| read.0 > 1)
                || reads[place + 1..].iter().any(|&read| read != (0, 0))
                || pages(0..place + 1) > depth[..place + 1].iter().sum()
                || (warm && pages(0..place + 1) != 0)
            {
                println!("{runs} runs, row {row}, answered by run {place}: {reads:?}");
                return Err(READS);
            }
            if !warm {
                counts.gets += 1;
                counts.passed += place as u64;
                counts.false_positives += above;
            }
        }
    }
    // Keys between the rows, which no run holds: every run is passed.
    for row in (0..total).step_by(3) {
        let mut key = key_bytes(row);
        key[39] = 1;
        let (reads, twice) = traced(&volume, &store, || assert_eq!(store.get(&key), Ok(None)));
        if twice || reads.iter().any(|read| read.0 > 1 || read.1 != 0) {
            return Err(READS);
        }
        counts.misses += runs as u64;
        counts.miss_blocks += reads.iter().map(|read| read.0).sum::<u64>();
    }
    if 50 * counts.false_positives > counts.passed || 50 * counts.miss_blocks > counts.misses {
        return Err(READS);
    }
    // A batched get of rows across every run, with keys no run holds between them.
    let asked: Vec<_> = (0..64u32)
        .map(|i| {
            let mut key = key_bytes(i.wrapping_mul(2_654_435_761) % total);
            key[39] = (i % 4 == 3) as u8;
            key
        })
        .collect();
    let wanted: Vec<_> = asked
        .iter()
        .map(|key| {
            let row = u32::from_be_bytes(key[..4].try_into().unwrap());
            answer(row, runs).1.filter(|_| key[39] == 0)
        })
        .collect();
    let keys: Vec<&[u8]> = asked.iter().map(|key| &key[..]).collect();
    let (many, twice) = traced(&volume, &store, || {
        assert_eq!(store.get_many(&keys).as_ref(), Ok(&wanted));
    });
    if twice || many.iter().any(|read| read.0 > 64) {
        return Err(READS);
    }
    // A range of every row reads every block of every run once, and a window of 50 rows
    // from either end of a bound reads each block it passes once.
    let mut expected = View::new();
    for row in 0..total {
        if let Some(value) = answer(row, runs).1 {
            expected.insert(key_bytes(row).to_vec(), value);
        }
    }
    let mut found = View::new();
    let (all, twice) = traced(&volume, &store, || {
        let visit =
            &mut |key: &[u8], value: &[u8]| found.insert(key.to_vec(), value.to_vec()).is_none();
        store.range(ALL, visit).unwrap();
    });
    if found != expected {
        return Err(ANSWERS);
    }
    let blocks: Vec<_> = (store.runs.iter())
        .map(|run| run.blocks(&mut volume.clone()).len() as u64)
        .collect();
    counts.range_blocks = all.iter().map(|read| read.0).sum();
    if twice || all.iter().map(|read| read.0).ne(blocks.iter().copied()) {
        println!("{runs} runs: a range of every row read {all:?} of {blocks:?} blocks");
        return Err(READS);
    }
    let low = key_bytes(total / 3);
    for reverse in [false, true] {
        let (lo, hi) = if reverse {
            (Bound::Unbounded, Bound::Included(&low[..]))
        } else {
            (Bound::Included(&low[..]), Bound::Unbounded)
        };
        let range = Range {
            lo,
            hi,
            limit: 50,
            reverse,
        };
        let mut seen = Vec::new();
        let (window, twice) = traced(&volume, &store, || {
            let visit = &mut |key: &[u8], _: &[u8]| {
                seen.push(key.to_vec());
                true
            };
            store.range(range, visit).unwrap();
        });
        let wanted: Vec<_> = if reverse {
            expected
                .range(..=low.to_vec())
                .rev()
                .take(50)
                .map(|row| row.0.clone())
                .collect()
        } else {
            expected
                .range(low.to_vec()..)
                .take(50)
                .map(|row| row.0.clone())
                .collect()
        };
        if seen != wanted {
            return Err(ANSWERS);
        }
        // Fifty rows and the deletes among them are at most seven blocks of each run.
        if twice || window.iter().any(|read| read.0 > 7) {
            println!("{runs} runs: a window read {window:?}");
            return Err(READS);
        }
    }
    println!("{runs} runs of {each} rows: {counts:?}, depths below the roots {depth:?}, a batch of 64 read {many:?}");
    Ok(counts)
}

/// The law at one, two, four and six runs, at two sizes eightfold apart, the larger
/// hourly: a get asks at most the six runs of the list, newest first, and the newest
/// that holds the key answers.
#[test]
fn a_read_through_the_list_reads_what_the_law_gives_it() {
    for runs in [1, 2, 4, 6] {
        list_law(runs, 250, Defect::None).unwrap();
    }
}

#[test]
#[ignore = "hourly: the read law through one, two, four and six runs of 2,000 rows"]
fn hourly_a_read_through_the_list_of_runs_of_2_000_rows_reads_what_the_law_gives_it() {
    for runs in [1, 2, 4, 6] {
        list_law(runs, 2_000, Defect::None).unwrap();
    }
}

#[test]
#[ignore = "the read law through four and six runs of 64,000 rows"]
fn hourly_a_read_through_the_list_reads_what_the_law_gives_it() {
    for runs in [1, 4, 6] {
        list_law(runs, 64_000, Defect::None).unwrap();
    }
}

#[test]
fn seeded_reads_through_the_list_are_refused() {
    // Without the filter a get reads a block of every run above the one that answers.
    assert_eq!(list_law(2, 250, Defect::NoFilter).map(drop), Err(READS));
    assert_eq!(
        list_law(4, 250, Defect::ExtraPointBlock).map(drop),
        Err(READS)
    );
    assert_eq!(
        list_law(4, 250, Defect::ExtraRangeBlock).map(drop),
        Err(READS)
    );
    // Through six runs a get that reads past a delete answers the row under it, and one
    // with no filter reads a block of each of the five runs above the oldest.
    assert_eq!(list_law(6, 250, Defect::NoFilter).map(drop), Err(READS));
}

#[test]
#[should_panic(expected = "row")]
fn seeded_get_past_a_delete_through_six_runs_is_refused() {
    let _ = list_law(6, 250, Defect::ReadPastDelete);
}

/// A page read twice through four runs is refused in every build. The list's law is
/// what refuses a page that one run's share of the cache dropped for another run's and
/// a read then fetched again, which the tree law of one run (`tree_law.rs`) cannot; the
/// seed reads each page twice.
#[test]
fn seeded_page_read_twice_through_four_runs_is_refused() {
    assert_eq!(list_law(4, 2_000, Defect::PageTwice).map(drop), Err(READS));
}

/// The other seed at four runs of 2,000 rows.
#[test]
#[ignore = "hourly: the seeded reads through four runs of 2,000 rows"]
fn hourly_seeded_reads_through_the_list_are_refused() {
    assert_eq!(list_law(4, 2_000, Defect::NoFilter).map(drop), Err(READS));
}

/// The selected manifest of a store of two runs, rewritten with `edit` under the next
/// generation, and what the next open answers.
fn relisted(
    defect: Defect,
    edit: impl FnOnce(&mut Manifest),
) -> (Volume, Result<Vec<FileNumber>, Refusal>) {
    let (volume, store) = layered(2, 20, Options::default(), Defect::None);
    drop(store);
    let mut files = volume.clone();
    let (slot, mut state) = manifest::latest(&mut files, Defect::None).unwrap().unwrap();
    state.generation += 1;
    edit(&mut state);
    manifest::write(&mut files, 1 - slot, state).unwrap();
    let mut directory = WebDirectory::new(volume.clone());
    directory.defect = defect;
    let opened = directory
        .open(Path::new(DIR), 1)
        .map(|store| store.listed());
    (volume, opened)
}

#[test]
fn a_list_out_of_order_or_with_deletes_in_its_oldest_run_is_refused() {
    let refused = |reason: &str| Err(Refusal::CannotRecover(reason.into()));
    let (_, swapped) = relisted(Defect::None, |state| state.runs.swap(0, 1));
    let unmatched = "run footer disagrees with its manifest's first commit";
    assert_eq!(swapped, refused(unmatched));
    // The newer run alone is in order, and holds the deletes of rows the other put.
    let (_, alone) = relisted(Defect::None, |state| state.runs[1] = None);
    assert_eq!(alone, refused("the oldest run holds deletes"));
    // Two entries that name one file are a slot that states what no manifest does: the
    // open takes the other slot, with the list as it was.
    let (_, twice) = relisted(Defect::None, |state| state.runs[1] = state.runs[0]);
    assert_eq!(twice.map(|list| list.len()), Ok(2));
    let (volume, kept) = relisted(Defect::None, |_| {});
    assert_eq!(kept.map(|list| list.len()), Ok(2));
    // The seed: an open that does not check the order reads the older run's rows first.
    let (seeded, opened) = relisted(Defect::UnorderedList, |state| state.runs.swap(0, 1));
    assert!(
        opened.is_ok(),
        "the seed did not open the list out of order"
    );
    let mut directory = WebDirectory::new(seeded);
    directory.defect = Defect::UnorderedList;
    let wrong = directory.open(Path::new(DIR), 1).unwrap();
    let right = WebDirectory::new(volume).open(Path::new(DIR), 1).unwrap();
    let row = key_bytes(14);
    assert!(deleted(14, 2));
    assert_eq!(right.get(&row), Ok(None));
    assert_eq!(wrong.get(&row), Ok(Some(vec![1; VALUE])));
}

/// A run whose first block's filter lacks a bit of a key the block holds, under
/// checksums that hold from the leaf to the manifest.
fn unfiltered(defect: Defect) -> Result<(Option<Value>, Result<(), Refusal>), Refusal> {
    use format::{checksum, u32_at};
    let (volume, store) = layered(1, 20, Options::default(), Defect::None);
    let run = store.state.runs[0].unwrap();
    drop(store);
    let mut bytes = volume.bytes.borrow()[&run.number].clone();
    let footer = bytes.len() - 40;
    let root = footer - u16::from_le_bytes([bytes[footer + 4], bytes[footer + 5]]) as usize;
    // The root is the one leaf page: its first entry's filter follows 14 bytes.
    let filter = root + 14;
    let key = key_bytes(0);
    assert!(crate::checks::run::filter_of(&[&key])
        .iter()
        .zip(&bytes[filter..filter + 16])
        .all(|(key, block)| key & !block == 0));
    let bit = crate::checks::run::filter_of(&[&key])
        .iter()
        .position(|byte| *byte != 0)
        .unwrap();
    bytes[filter + bit] &= !crate::checks::run::filter_of(&[&key])[bit];
    let mut seal = |at: usize, from: usize| {
        let sum = checksum(&[&bytes[from..at]]).to_le_bytes();
        bytes[at..at + 4].copy_from_slice(&sum);
        sum
    };
    let sum = seal(footer - 4, root);
    bytes[footer + 8..footer + 12].copy_from_slice(&sum);
    let sum = checksum(&[&bytes[footer..footer + 36]]);
    bytes[footer + 36..].copy_from_slice(&sum.to_le_bytes());
    assert_eq!(u32_at(&bytes, footer + 36), Some(sum));
    volume.bytes.borrow_mut().insert(run.number, bytes);
    let mut files = volume.clone();
    let (slot, mut state) = manifest::latest(&mut files, Defect::None).unwrap().unwrap();
    state.generation += 1;
    state.runs[0] = Some(crate::run::File {
        checksum: sum,
        ..run
    });
    manifest::write(&mut files, 1 - slot, state).unwrap();
    let mut directory = WebDirectory::new(volume);
    directory.defect = defect;
    let store = directory.open(Path::new(DIR), 1)?;
    let point = store.get(&key)?;
    Ok((point, store.range(ALL, &mut |_, _| true)))
}

/// A filter that omits a key its block holds answers that key as absent from the leaf, and
/// the read that reaches the block refuses it (LLP 1172.026.004.000 §7).
#[test]
fn a_filter_that_omits_a_key_refuses_its_block() {
    let damage = "run block is empty or its filter is not its keys'";
    let refused = Err(Refusal::CannotRecover(damage.into()));
    assert_eq!(unfiltered(Defect::None), Ok((None, refused)));
    assert_eq!(unfiltered(Defect::UncheckedFilter), Ok((None, Ok(()))));
}

/// A reading: how often a key a run of 64,000 rows does not hold passes the filter of the
/// block that would hold it, and what the index costs with the filter in it.
#[test]
#[ignore = "prints the filter's false-positive rate and the index's bytes at 64,000 rows"]
fn reading_of_the_filter_at_64_000_rows() {
    for rows in [8_000u32, 64_000] {
        let (volume, store) = layered(1, rows, super::tree_law::options(), Defect::None);
        let run = &store.runs[0];
        let (blocks, index) = (
            run.blocks(&mut volume.clone()).len(),
            run.file.length - 16 - run.data_bytes() - 40,
        );
        let mut passed = 0u64;
        for row in 0..rows {
            let mut key = key_bytes(row);
            key[39] = 1;
            let (reads, _) = traced(&volume, &store, || assert_eq!(store.get(&key), Ok(None)));
            passed += reads[0].0;
        }
        println!(
            "{rows} rows in {blocks} blocks | index {index} B, of which filters {} B | {passed} of {rows} absent keys read a block: {:.3} in 100",
            16 * blocks,
            100.0 * passed as f64 / rows as f64
        );
        assert!(50 * passed < u64::from(rows));
    }
}

/// A reading: a cold window of 50 rows that starts inside 10,000 consecutive keys a newer
/// run deletes. The range passes every delete and every row it hides.
#[test]
#[ignore = "prints the cost of a window that starts inside 10,000 deleted keys"]
fn reading_of_a_window_inside_deleted_keys() {
    let volume = Volume::new();
    let options = super::tree_law::options();
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let flush = |store: &mut WebStore<Volume>| {
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        while {
            volume.serve(store);
            store.maintain().unwrap()
        } {}
        volume.serve(store);
    };
    for start in (0..64_000u32).step_by(1_000) {
        let batch = Batch::new((start..start + 1_000).map(|row| put(row, 1, VALUE))).unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
    }
    flush(&mut store);
    for start in (20_000..30_000u32).step_by(1_000) {
        let batch = Batch::new((start..start + 1_000).map(delete)).unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
    }
    flush(&mut store);
    assert_eq!(
        store.runs.iter().map(|run| run.deletes).collect::<Vec<_>>(),
        [10_000, 0]
    );
    drop(store);
    let mut times = Vec::new();
    let mut reading = None;
    for _ in 0..11 {
        let store = directory.open(Path::new(DIR), 1).unwrap();
        let low = key_bytes(20_000);
        let range = Range {
            lo: Bound::Included(&low),
            limit: 50,
            ..ALL
        };
        let mut seen = Vec::new();
        volume.counts.set(Calls::default());
        let time = std::time::Instant::now();
        let (reads, twice) = traced(&volume, &store, || {
            let visit = &mut |key: &[u8], _: &[u8]| {
                seen.push(key.to_vec());
                true
            };
            store.range(range, visit).unwrap();
        });
        times.push(time.elapsed());
        assert!(!twice);
        assert_eq!(seen.len(), 50);
        assert_eq!(seen[0], key_bytes(30_000));
        reading = Some((reads, volume.counts.get().read_bytes));
    }
    times.sort();
    let (reads, bytes) = reading.unwrap();
    println!(
        "a cold 50-row window inside 10,000 deleted keys: (blocks, pages) read from the run of deletes and the run of rows {reads:?}, {bytes} B, median {:?} of 11",
        times[5]
    );
    // Each block of deletes and each block of hidden rows once, and the window's own.
    assert!(reads[0].0 <= 10_000 / 88 + 2 && reads[1].0 <= 10_050 / 11 + 2);
}

/// What a window through deletes costs under the policy: the deletes each listed run
/// holds, the entries of the logs, the blocks and pages a cold window of 50 rows read
/// from each run, the bytes it read, its median time and the bytes the deletes wrote.
#[derive(Debug)]
struct Window {
    deletes: Vec<u64>,
    logged: u64,
    reads: Vec<(u64, u64)>,
    bytes: u64,
    time: std::time::Duration,
    written: u64,
}

/// A store of `rows` rows written through the policy, then `deleted` adjacent keys
/// deleted in batches of 100, every twentieth strict, at one maintenance call a commit,
/// from a quarter of the way in, and maintenance run to idle after them if `settled`.
/// The window starts at the first deleted key and is read in a store just opened.
fn window_through_deletes(rows: u32, deleted: u32, settled: bool, defect: Defect) -> Window {
    let volume = Volume::new();
    let mut directory = WebDirectory::new(volume.clone());
    directory.defect = defect;
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let call = |store: &mut WebStore<Volume>| {
        volume.serve(store);
        store.maintain().unwrap()
    };
    let commit = |store: &mut WebStore<Volume>, edits: Vec<Operation>, strict: bool| {
        let (batch, modes) = (
            Batch::new(edits).unwrap(),
            [Durability::Relaxed, Durability::Strict],
        );
        while let Err(refusal) = store.commit(&batch, modes[usize::from(strict)]) {
            assert_eq!(refusal, Refusal::Busy);
            call(store);
        }
        call(store);
    };
    for start in (0..rows).step_by(100) {
        commit(
            &mut store,
            (start..start + 100).map(|row| put(row, 1, VALUE)).collect(),
            false,
        );
    }
    while call(&mut store) {}
    let before = volume.counts.get().written_bytes;
    for (batch, start) in (rows / 4..rows / 4 + deleted).step_by(100).enumerate() {
        commit(
            &mut store,
            (start..start + 100).map(delete).collect(),
            batch % 20 == 19,
        );
    }
    while settled && call(&mut store) {}
    let written = volume.counts.get().written_bytes - before;
    let deletes = store.runs.iter().map(|run| run.deletes).collect();
    let logged = store.replay().1;
    drop(store);
    let (reads, bytes, time) = cold_window(&directory, &volume, rows / 4, rows / 4 + deleted);
    Window {
        deletes,
        logged,
        reads,
        bytes,
        time,
        written,
    }
}

/// A window of 50 rows from `low`, read in a store just opened, the median of five: the
/// blocks and pages read from each run, the bytes read and the time. Its first row is `first`.
fn cold_window(
    directory: &WebDirectory<Volume>,
    volume: &Volume,
    low: u32,
    first: u32,
) -> (Vec<(u64, u64)>, u64, std::time::Duration) {
    let (mut times, mut reading) = (Vec::new(), None);
    for _ in 0..5 {
        let store = directory.open(Path::new(DIR), 1).unwrap();
        let low = key_bytes(low);
        let range = Range {
            lo: Bound::Included(&low),
            limit: 50,
            ..ALL
        };
        let mut seen = Vec::new();
        volume.counts.set(Calls::default());
        let time = std::time::Instant::now();
        let (reads, twice) = traced(volume, &store, || {
            let visit = &mut |key: &[u8], _: &[u8]| {
                seen.push(key.to_vec());
                true
            };
            store.range(range, visit).unwrap();
        });
        times.push(time.elapsed());
        assert!(!twice && seen.len() == 50 && seen[0] == key_bytes(first));
        reading = Some((reads, volume.counts.get().read_bytes));
    }
    times.sort();
    let (reads, bytes) = reading.unwrap();
    (reads, bytes, times[2])
}

const WINDOW: &str = "a window read more blocks than the deletes above the oldest run allow";

/// The law of a window through deletes (W10). With maintenance idle, a run above the
/// oldest holds at most `level_deletes` deletes one after another, since more owe its
/// merge down, and here every delete of a run is beside the next; the logs hold at most
/// the entries a freeze is owed at. A cold window of 50 rows that starts
/// inside adjacent deleted keys reads a block for each 11 rows those deletes hide, a
/// block for each 88 deletes a run holds, and eight more.
fn window_law(
    rows: u32,
    deleted: u32,
    settled: bool,
    defect: Defect,
) -> Result<Window, &'static str> {
    let window = window_through_deletes(rows, deleted, settled, defect);
    window_holds(window, rows, deleted, settled)
}

fn window_holds(
    window: Window,
    rows: u32,
    deleted: u32,
    settled: bool,
) -> Result<Window, &'static str> {
    let options = Options::default();
    let above = &window.deletes[..window.deletes.len() - 1];
    let held: u64 = above.iter().sum();
    let blocks: u64 = window.reads.iter().map(|read| read.0).sum();
    let hidden = window.logged.min(u64::from(deleted)) + held;
    println!("a cold 50-row window inside {deleted} deleted keys of {rows} rows, settled {settled}: {blocks} blocks, {} B, {:?} | deletes in the listed runs {:?}, {} entries in the logs, {} B written by the deletes",
        window.bytes, window.time, window.deletes, window.logged, window.written);
    let idle = !settled
        || above
            .iter()
            .all(|&deletes| deletes <= options.level_deletes);
    if !idle || blocks > (hidden + 50) / 11 + held / 88 + 8 {
        return Err(WINDOW);
    }
    Ok(window)
}

#[test]
#[ignore = "hourly: windows through deletes at 64,000 rows"]
fn a_window_through_deletes_reads_what_the_policy_leaves_above_the_oldest_run() {
    // Stopped half way and at the end, the deletes are in the logs or in the run a flush
    // wrote of them above the oldest run: a freeze is owed at 8,192 entries.
    let half = window_law(64_000, 5_000, false, Defect::None).unwrap();
    let whole = window_law(64_000, 10_000, false, Defect::None).unwrap();
    let above = |window: &Window| {
        let runs = &window.deletes[..window.deletes.len() - 1];
        window.logged + runs.iter().sum::<u64>()
    };
    assert!(above(&half) >= 5_000 && above(&whole) >= 10_000);
    // At rest the run of deletes has been merged down.
    let rest = window_law(64_000, 10_000, true, Defect::None).unwrap();
    assert!(rest.deletes.iter().all(|&deletes| deletes == 0) && rest.logged <= 8_192);
    // A store of an eighth the rows keeps its deletes in the log, under the freeze's
    // bound, and no run of it holds one.
    let small = window_law(8_000, 1_000, true, Defect::None).unwrap();
    assert!(small.deletes.iter().all(|&deletes| deletes == 0) && small.logged >= 1_000);
    // A store whose deletes stay in the newer run is refused, and writes less.
    assert_eq!(
        window_law(64_000, 10_000, true, Defect::DeletesStay).err(),
        Some(WINDOW)
    );
}

/// The window law from a full list. Six runs are written through the hook, 6,000 rows,
/// 400, and four of 10, under a level target of 64 KiB: the oldest, one of the level
/// above it and four of the newest level. The policy has the store from there:
/// `deleted` adjacent keys of the oldest run are deleted in batches of 100 at one
/// maintenance call a commit, a freeze owed at 256 entries, and maintenance runs to idle.
/// Also returns the most runs listed while the deletes were committed and the most
/// deletes the newest run of a full list held.
fn window_from_a_full_list(deleted: u32, defect: Defect) -> (Window, usize, u64) {
    let options = Options {
        level_bytes: 64 << 10,
        freeze_entries: 256,
        ..Options::default()
    };
    let volume = Volume::new();
    let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    directory.defect = defect;
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let call = |store: &mut WebStore<Volume>| {
        volume.serve(store);
        store.maintain().unwrap()
    };
    let mut from = 0;
    for rows in [6_000, 400, 10, 10, 10, 10] {
        for start in (from..from + rows).step_by(1_000) {
            let rows = start..(start + 1_000).min(from + rows);
            let batch = Batch::new(rows.map(|row| put(row, 1, VALUE))).unwrap();
            store.commit(&batch, Durability::Relaxed).unwrap();
        }
        assert!(store.choose_job(Chosen::Flush(0)));
        while call(&mut store) {}
        from += rows;
    }
    let levels: Vec<_> = store.runs.iter().map(|run| store.level(run)).collect();
    assert_eq!(levels, [0, 0, 0, 0, 1, 2]);
    store.chosen = false;
    let before = volume.counts.get().written_bytes;
    let (mut listed, mut newest) = (0, 0);
    for start in (1_000..1_000 + deleted).step_by(100) {
        let batch = Batch::new((start..start + 100).map(delete)).unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
        call(&mut store);
        listed = listed.max(store.runs.len());
        if store.runs.len() == manifest::MAX_RUNS {
            newest = newest.max(store.runs[0].deletes);
        }
    }
    while call(&mut store) {}
    volume.serve(&store);
    let written = volume.counts.get().written_bytes - before;
    let deletes = store.runs.iter().map(|run| run.deletes).collect();
    let logged = store.replay().1;
    drop(store);
    let (reads, bytes, time) = cold_window(&directory, &volume, 1_000, 1_000 + deleted);
    let window = Window {
        deletes,
        logged,
        reads,
        bytes,
        time,
        written,
    };
    (window, listed, newest)
}

/// With maintenance idle no run above the oldest holds more adjacent deletes than the
/// bound, from a full list as from a short one: the flushes of a full list take its
/// leading runs with them, and the run they leave owes its merge down as any does.
#[test]
fn a_full_list_merges_its_newest_run_down() {
    let (window, listed, newest) = window_from_a_full_list(3_000, Defect::None);
    println!("from a full list: at most {listed} runs listed while 3,000 keys were deleted, at most {newest} deletes in the newest of six, {} runs at rest", window.deletes.len());
    assert_eq!(listed, manifest::MAX_RUNS);
    let window = window_holds(window, 6_440, 3_000, true).unwrap();
    assert!(window.deletes.len() <= 4);
    // A store whose runs never owe for their deletes keeps every delete its flushes
    // wrote in a run above the oldest.
    let (window, _, _) = window_from_a_full_list(3_000, Defect::DeletesStay);
    let held = window.deletes.iter().sum::<u64>();
    assert!(
        held > Options::default().level_deletes,
        "{:?}",
        window.deletes
    );
    assert_eq!(window_holds(window, 6_440, 3_000, true).err(), Some(WINDOW));
}

/// A key beside a long block of a newer run (LLP 1172.026.004.000 §7). The newer run
/// holds the key's neighbours, the lower under a value of 4,086 bytes, so that its block
/// is above 4,096 bytes and holds that one key. The index selects that block for the key,
/// and the run does not hold it: the block is not read, and the older run answers. A
/// get, a batched get and a range return the older run's value.
fn beside_a_long_block(defect: Defect) -> Result<(), &'static str> {
    let volume = Volume::new();
    let options = super::tree_law::options();
    let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    directory.defect = defect;
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let layers = [
        vec![put(4, 1, 10), put(5, 1, 10), put(6, 1, 10)],
        vec![put(4, 2, 4_086), put(6, 2, 10)],
    ];
    for edits in layers {
        let batch = Batch::new(edits).unwrap();
        store.commit(&batch, Durability::Strict).unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        while {
            volume.serve(&store);
            store.maintain().unwrap()
        } {}
    }
    assert_eq!(store.runs.len(), 2);
    let keys = [4, 5, 6].map(key_bytes);
    let wanted = [vec![2; 4_086], vec![1; 10], vec![2; 10]].map(Some);
    // The long block is read for its own key, and not for the key beside it.
    let long = |key: &[u8], wanted: &Option<Vec<u8>>| {
        volume.read_trace.replace(Some(Vec::new()));
        let got = store.get(key).unwrap();
        let reads = volume.read_trace.take().unwrap();
        let newer = reads.iter().filter(|read| read.0 == store.listed()[0]);
        (got == *wanted, newer.filter(|read| read.2 > 4_096).count())
    };
    let gets = [long(&keys[0], &wanted[0]), long(&keys[1], &wanted[1])];
    let batched = store.get_many(&[&keys[0], &keys[1], &keys[2]]).unwrap();
    let mut ranged = Vec::new();
    let visit = &mut |key: &[u8], value: &[u8]| {
        ranged.push((key.to_vec(), Some(value.to_vec())));
        true
    };
    store.range(ALL, visit).unwrap();
    let rows: Vec<_> = (keys.iter().map(|key| key.to_vec()))
        .zip(wanted.iter().cloned())
        .collect();
    if gets != [(true, 1), (true, 0)] || batched != wanted || ranged != rows {
        println!(
            "beside a long block: gets {gets:?}, batched lengths {:?}, {} rows ranged",
            batched
                .iter()
                .map(|value| value.as_ref().map(Vec::len))
                .collect::<Vec<_>>(),
            ranged.len()
        );
        return Err(ANSWERS);
    }
    Ok(())
}

#[test]
fn a_key_beside_a_long_block_of_a_newer_run_is_answered_by_the_older_run() {
    assert_eq!(beside_a_long_block(Defect::None), Ok(()));
    // A run that holds such a key as missing hides the older run's row.
    assert_eq!(beside_a_long_block(Defect::LongBlockHolds), Err(ANSWERS));
}

const CACHE: &str = "the listed runs held more index pages than the store's one bound";

/// The page cache's bound is the store's (LLP 1172.026.004 §5): after a get of every row
/// of four listed runs, and after a store just opened reads them again, the pages the
/// runs hold are together at most `index_cache_bytes`, each run at most its share by
/// length. The runs' leaf pages are several times the bound, so it binds. Returns the
/// bytes held and the bytes of the bound.
fn cache_law(each: u32, defect: Defect) -> Result<(usize, usize), &'static str> {
    let options = Options {
        index_cache_bytes: 32 << 10,
        ..super::tree_law::options()
    };
    let (volume, store) = layered(4, each, options, defect);
    let read = |store: &WebStore<Volume>| {
        for row in 0..4 * each {
            store.get(&key_bytes(row)).unwrap();
        }
        let total: u64 = store.runs.iter().map(|run| run.file.length).sum();
        let held: Vec<_> = store.runs.iter().map(|run| run.held().1).collect();
        let shares = store.runs.iter().zip(&held).all(|(run, &held)| {
            held as u64 <= options.index_cache_bytes as u64 * run.file.length / total
        });
        (held.iter().sum::<usize>(), shares)
    };
    let first = read(&store);
    drop(store);
    let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    directory.defect = defect;
    let again = read(&directory.open(Path::new(DIR), 1).unwrap());
    for (held, shares) in [first, again] {
        // Under half the bound held, the runs' pages did not fill it.
        assert!(held > options.index_cache_bytes / 2, "{held} B held");
        if held > options.index_cache_bytes || !shares {
            return Err(CACHE);
        }
    }
    Ok((first.0, options.index_cache_bytes))
}

fn cache_laws(sizes: &[u32]) {
    for &each in sizes {
        let (held, bound) = cache_law(each, Defect::None).unwrap();
        println!("four runs of {each} rows hold {held} B of index pages under the one bound of {bound} B");
    }
}

#[test]
#[ignore = "hourly: the cache bound across four runs"]
fn four_runs_hold_index_pages_within_the_one_bound() {
    cache_laws(&[2_000]);
    assert_eq!(cache_law(2_000, Defect::CachePerRun), Err(CACHE));
}

#[test]
#[ignore = "hourly: the one bound over four runs of 16,000 rows"]
fn hourly_four_runs_hold_index_pages_within_the_one_bound() {
    cache_laws(&[2_000, 16_000]);
}

const OPENS: &str = "an open of a list read or allocated what the law does not give it";

/// The open law's term for the runs (LLP 1172.026.004 §5): an open reads the header, the
/// footer and the root of each listed run, at most 4,152 bytes of each, and allocates at
/// most twice for each run after the first, the same at any size.
fn list_open_law(defect: Defect) -> Result<(), &'static str> {
    let mut costs = Vec::new();
    for each in [250, 2_000] {
        for runs in [1, 2, 4] {
            let options = super::tree_law::options();
            let (volume, store) = layered(runs, each, options, Defect::None);
            let listed = store.listed();
            drop(store);
            let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
            directory.defect = defect;
            volume.read_trace.replace(Some(Vec::new()));
            let (store, allocation, _) =
                crate::measure::measured(0, || directory.open(Path::new(DIR), 1).unwrap());
            let reads = volume.read_trace.take().unwrap();
            for run in &listed {
                let bytes: Vec<_> = (reads.iter().filter(|read| read.0 == *run))
                    .map(|read| read.2)
                    .collect();
                if bytes.len() != 3 || bytes.iter().sum::<usize>() > 4_152 {
                    return Err(OPENS);
                }
            }
            assert_eq!(store.listed(), listed);
            costs.push(allocation.calls as i64);
        }
    }
    println!("opens of 1, 2 and 4 runs at two sizes allocate {costs:?}");
    // A run after the first costs at most two allocations, and no size costs more.
    let more = |from: usize, runs: i64| (1..=2 * runs).contains(&(costs[from + 1] - costs[from]));
    if !more(0, 1) || !more(1, 2) || costs[3..] != costs[..3] {
        return Err(OPENS);
    }
    Ok(())
}

#[test]
fn an_open_reads_and_allocates_the_same_for_each_listed_run() {
    list_open_law(Defect::None).unwrap();
}

#[test]
fn seeded_open_of_a_list_that_reads_a_block_is_refused() {
    assert_eq!(list_open_law(Defect::ExtraRunReadOnOpen), Err(OPENS));
}
