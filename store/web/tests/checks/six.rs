//! The list of six runs (LLP 1172.026.004 §5): what a rest leaves listed, what a flush
//! writes, the join of the newest level's runs and an open's reads for each run.
use super::{churn::Volume, jobs::layered, run_law::key_bytes, *};
use exact_store_api::Operation;

const DIR: &str = "";
const REST: &str = "a rest left more runs listed than one of each level and one beside the newest";
const FLUSH: &str = "a flush with a place in the list wrote more than its frozen log";
const OPEN: &str = "an open read more for a run than its footer, its root and its filter";
const FIRST: &str = "a run that owes for its deletes was merged down ahead of the join above it";
const JOINED: &str = "the newest run that owes was merged with less than its level";
const ASKED: &str = "a writer kept or dropped a delete against the runs behind its output";

/// Levels an eighth and a sixty-fourth of the defaults' and a freeze at 16 KiB, so a
/// store of 2,000 rows passes the three levels, in slices of 8 KiB: four calls a commit
/// of 25 rows keep up with the flushes and their merges.
fn options() -> Options {
    Options {
        slice_bytes: 8 << 10,
        freeze_bytes: 16 << 10,
        level_bytes: 64 << 10,
        ..Options::default()
    }
}

struct Rig {
    volume: Volume,
    store: WebStore<Volume>,
}

impl Rig {
    fn new(options: Options, defect: Defect) -> Self {
        let volume = Volume::new();
        let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
        directory.defect = defect;
        let store = directory.open(Path::new(DIR), 1).unwrap();
        Self { volume, store }
    }

    fn call(&mut self) -> bool {
        self.volume.serve(&self.store);
        let more = self.store.maintain().unwrap();
        self.volume.serve(&self.store);
        more
    }

    /// A strict batch of these rows, sent again after a call where it is answered busy.
    fn commit(&mut self, rows: std::ops::Range<u32>, byte: u8) {
        self.commit_sized(rows, (40, 300), byte);
    }

    /// The same with keys of `key` bytes and values of `value`.
    fn commit_sized(&mut self, rows: std::ops::Range<u32>, (key, value): (usize, usize), byte: u8) {
        let long = |row| [&key_bytes(row)[..], &vec![7; key - 40]].concat();
        let put = |row| Operation::Put(long(row), vec![byte; value]);
        let batch = Batch::new(rows.map(put)).unwrap();
        while let Err(refusal) = self.store.commit(&batch, Durability::Strict) {
            assert_eq!(refusal, Refusal::Busy);
            self.call();
        }
    }

    fn length(&self, file: FileNumber) -> u64 {
        self.volume.bytes.borrow().get(&file).map_or(0, Vec::len) as u64
    }

    /// The runs of each level, newest level first.
    fn levels(&self) -> [usize; 3] {
        let mut levels = [0; 3];
        for run in &self.store.runs {
            levels[usize::from(self.store.level(run))] += 1;
        }
        levels
    }
}

/// What the rests of a fill and of a churn left listed: the rests, the most runs at a
/// rest and between two, and the most runs of the newest level at a rest.
#[derive(Debug, PartialEq)]
struct Rests {
    rests: u32,
    listed: usize,
    newest: usize,
    between: usize,
}

/// A fill of `rows` in batches of 25, four calls a commit, and the same rows put again:
/// a rest after each seven commits, where maintenance runs until it owes nothing.
fn rests(rows: u32, defect: Defect) -> Result<Rests, &'static str> {
    let mut rig = Rig::new(options(), defect);
    let mut found = Rests {
        rests: 0,
        listed: 0,
        newest: 0,
        between: 0,
    };
    for pass in 0..2 {
        for (commit, from) in (0..rows).step_by(25).enumerate() {
            rig.commit(from..from + 25, 41 + pass);
            for _ in 0..4 {
                rig.call();
                found.between = found.between.max(rig.store.runs.len());
            }
            if commit % 7 != 6 {
                continue;
            }
            while rig.call() {
                found.between = found.between.max(rig.store.runs.len());
            }
            let levels = rig.levels();
            found.rests += 1;
            found.listed = found.listed.max(rig.store.runs.len());
            found.newest = found.newest.max(levels[0]);
            if levels[0] > 2 || levels[1] > 1 || levels[2] > 1 {
                println!("{rows} rows: a rest left {levels:?} runs of the three levels");
                return Err(REST);
            }
        }
    }
    println!("{rows} rows: {found:?}");
    Ok(found)
}

/// At rest the list holds at most four runs: two of the newest level, which the join
/// takes once they are three, one of the next and the oldest. Between two rests it holds
/// at most six. Counted at 2,000 rows, and hourly at 16,000.
fn rest_law(rows: u32) {
    let found = rests(rows, Defect::None).unwrap();
    assert!(found.rests >= 22 && found.listed <= 4 && found.between <= manifest::MAX_RUNS);
    assert!(found.listed >= 3 && found.newest == 2, "{found:?}");
}

#[test]
fn a_rest_leaves_at_most_four_runs_listed() {
    rest_law(2_000);
}

#[test]
#[ignore = "hourly: the rest's bound at 16,000 rows"]
fn hourly_a_rest_leaves_at_most_four_runs_listed() {
    rest_law(16_000);
}

/// A join that waits for a fourth run leaves three of the newest level at a rest.
#[test]
fn seeded_join_at_four_is_refused_by_the_rest() {
    assert_eq!(rests(2_000, Defect::JoinsAtFour), Err(REST));
}

/// A slice's one write puts the bytes in the file that a write for each block put there
/// (format 1 is frozen): a fill of 2,000 rows and its rest, through flushes, joins and
/// merges between levels, leaves every file the same under both writers.
fn same_files(hourly: bool) {
    let files = |defect| {
        let mut rig = Rig::new(options(), defect);
        for from in (0..2_000).step_by(25) {
            rig.commit(from..from + 25, 41);
            (0..4).for_each(|_| _ = rig.call());
        }
        while rig.call() {}
        assert!(rig.store.runs.len() >= 2 && rig.levels()[2] == 1);
        rig.volume.bytes.take()
    };
    let (one, blocks) = (files(Defect::None), files(Defect::WritesByBlock));
    assert!(one.values().map(Vec::len).sum::<usize>() > 600_000 && one == blocks);
    // Hourly: the sixteen tables give each block and each page the sum a byte a step
    // gave it. Every point read checks a block and a page a byte a step besides.
    if hourly {
        assert!(one == files(Defect::PagesByteAStep) && one == files(Defect::BlocksByteAStep));
    }
}

#[test]
fn one_write_a_slice_leaves_the_files_a_write_a_block_leaves() {
    same_files(false);
}

#[test]
#[ignore = "hourly: the files of a fill under a job that sums a byte a step"]
fn hourly_the_tables_leave_the_files_a_byte_a_step_leaves() {
    same_files(true);
}

const AHEAD: &str = "a job read its inputs' blocks in more calls than a slice a read";

/// A job reads its inputs' blocks a slice a call (W10). The join of three runs of `each`
/// rows reads the D bytes of their blocks in at most D / (B - 4,096) reads and one for
/// each run, B the slice: a read begins at a block and ends inside one block at most,
/// which the next read begins at. Returns the reads and D.
fn read_ahead(each: u32, defect: Defect) -> Result<(u64, u64), &'static str> {
    let options = super::tree_law::options();
    let (volume, mut store) = layered(3, each, options, defect);
    let blocks = |run: &crate::run::Run| (run.file.number, 16 + run.data_bytes());
    let inputs: Vec<(FileNumber, u64)> = store.runs.iter().map(blocks).collect();
    let data: u64 = store.runs.iter().map(|run| run.data_bytes()).sum();
    assert!(store.choose_job(Chosen::Join(3)));
    volume.read_trace.replace(Some(Vec::new()));
    while {
        volume.serve(&store);
        store.maintain().unwrap()
    } {}
    let read = |read: &&(FileNumber, u64, usize)| {
        let block = |(file, index): &(FileNumber, u64)| read.0 == *file && read.1 < *index;
        inputs.iter().any(block)
    };
    let reads = volume
        .read_trace
        .take()
        .unwrap()
        .iter()
        .filter(read)
        .count() as u64;
    let slice = options.slice_bytes as u64;
    println!("three runs of {each} rows: {reads} reads of {data} B of blocks, a slice {slice} B");
    if reads > data / (slice - 4_096) + 3 {
        return Err(AHEAD);
    }
    Ok((reads, data))
}

#[test]
fn a_job_reads_its_inputs_blocks_a_slice_a_call() {
    let (small, large) = (
        read_ahead(250, Defect::None),
        read_ahead(2_000, Defect::None),
    );
    let ((small, _), (large, data)) = (small.unwrap(), large.unwrap());
    assert!(
        data > 2_000_000 && large >= 4 * small,
        "{small} and {large} reads"
    );
}

#[test]
fn seeded_job_that_reads_each_block_in_a_call_is_refused() {
    assert_eq!(read_ahead(250, Defect::ReadsByBlock), Err(AHEAD));
}

const STEPS: &str = "a job checksummed its blocks or hashed its keys a byte a step";

/// A job takes each block and each page of the index it reads and writes, and each key
/// for its filter, through the checksum's sixteen tables (W10): over a fill of `rows`
/// and its rest, the bytes taken sixteen a step are at least the runs' the rest leaves,
/// and those taken a byte a step, which are the footers, are under a sixteenth of them.
/// Returns both counts.
fn stepped(rows: u32, defect: Defect) -> Result<[u64; 2], &'static str> {
    stepped_sized(rows, (40, 300), defect)
}

/// The same under keys of `sizes.0` bytes and values of `sizes.1`. Under keys of 1,024
/// bytes a block holds three rows of small values and a leaf page three blocks, so a
/// quarter of what a job reads and writes is pages of the index.
fn stepped_sized(
    rows: u32,
    sizes: (usize, usize),
    defect: Defect,
) -> Result<[u64; 2], &'static str> {
    let mut rig = Rig::new(options(), defect);
    super::parts::taken();
    for from in (0..rows).step_by(25) {
        rig.commit_sized(from..from + 25, sizes, 41);
        (0..4).for_each(|_| _ = rig.call());
    }
    while rig.call() {}
    let [plain, wide] = super::parts::taken();
    let held: u64 = rig.store.runs.iter().map(|run| run.file.length).sum();
    let key = sizes.0;
    println!("{rows} rows under keys of {key} B: {plain} B a byte a step and {wide} B sixteen, runs of {held} B");
    if wide < held || 16 * plain > wide {
        return Err(STEPS);
    }
    Ok([plain, wide])
}

#[test]
fn a_job_takes_its_blocks_and_keys_sixteen_bytes_a_step() {
    let (small, large) = (stepped(1_000, Defect::None), stepped(8_000, Defect::None));
    assert!(large.unwrap()[1] >= 8 * small.unwrap()[1]);
}

/// The pages of the index are taken sixteen bytes a step as the blocks are, those a job
/// writes and those its cursors read: at keys of 1,024 bytes, where they are a quarter
/// of a run, at 500 and at 4,000 rows.
#[test]
#[ignore = "hourly: the pages of 1,024-byte keys at 500 and at 4,000 rows"]
fn hourly_a_job_takes_the_pages_of_long_keys_sixteen_bytes_a_step() {
    let small = stepped_sized(500, (1_024, 8), Defect::None).unwrap();
    let large = stepped_sized(4_000, (1_024, 8), Defect::None).unwrap();
    assert!(large[1] >= 8 * small[1]);
}

#[test]
fn seeded_job_that_takes_its_blocks_a_byte_a_step_is_refused() {
    assert_eq!(stepped(1_000, Defect::BlocksByteAStep), Err(STEPS));
}

/// A job that takes the pages of the index a byte a step is inside a sixteenth where
/// keys are 40 bytes and refused where they are 1,024, at 500 rows, where the sound
/// job takes its footers alone a byte a step.
#[test]
fn seeded_job_that_takes_its_pages_a_byte_a_step_is_refused_at_long_keys() {
    assert!(stepped(1_000, Defect::PagesByteAStep).is_ok());
    let long = stepped_sized(500, (1_024, 8), Defect::PagesByteAStep);
    assert_eq!(long, Err(STEPS));
    let [plain, _] = stepped_sized(500, (1_024, 8), Defect::None).unwrap();
    assert!(plain <= 36 * 16, "{plain} B a byte a step");
}

/// A flush with a place in the list writes its frozen log and no run (W10): over a store
/// of `rows` at rest, one batch of 100 rows is frozen and flushed, and its run is no
/// longer than the batch's records and a sixteenth, whatever the store holds. Returns
/// the run's length.
fn flushed(rows: u32, defect: Defect) -> Result<u64, &'static str> {
    let mut rig = Rig::new(options(), defect);
    for from in (0..rows).step_by(25) {
        rig.commit(from..from + 25, 41);
        (0..4).for_each(|_| _ = rig.call());
    }
    // A rest that leaves a run of the newest level on top, which a flush could take.
    for more in 0..3 {
        let from = (1 << 23) + 60 * more;
        rig.commit(from..from + 60, 41);
        while rig.call() {}
        if rig.levels()[0] > 0 {
            break;
        }
    }
    let before = rig.store.listed();
    assert!(rig.levels()[0] > 0 && before.len() < manifest::MAX_RUNS);
    rig.commit(1 << 24..(1 << 24) + 100, 42);
    let records = rig.store.log.record_bytes;
    assert!(rig.store.freeze_due());
    while rig.store.listed() == before {
        assert!(rig.call());
    }
    let (file, length) = (rig.store.runs[0].file.number, rig.store.runs[0].file.length);
    println!("{rows} rows: a flush of {records} B of records wrote a run of {length} B");
    if before.contains(&file) || length > records * 17 / 16 {
        return Err(FLUSH);
    }
    Ok(length)
}

#[test]
fn a_flush_writes_its_frozen_log_and_no_run() {
    assert!(flushed(2_000, Defect::None).is_ok());
}

#[test]
#[ignore = "hourly: a flush's run is the same length over 2,000 rows and over 16,000"]
fn hourly_a_flush_writes_its_frozen_log_and_no_run_at_any_size() {
    assert_eq!(flushed(2_000, Defect::None), flushed(16_000, Defect::None));
}

#[test]
fn seeded_flush_into_the_newest_run_is_refused() {
    assert_eq!(flushed(2_000, Defect::FlushIntoNewest), Err(FLUSH));
}

/// The reads an open makes of the runs of a store of `runs` runs of `each` rows.
fn opened(runs: u32, each: u32, defect: Defect) -> usize {
    let (volume, store) = layered(runs, each, super::tree_law::options(), defect);
    let listed = store.listed();
    drop(store);
    let mut directory = WebDirectory::with_options(volume.clone(), super::tree_law::options());
    directory.as_mut().unwrap().defect = defect;
    volume.read_trace.replace(Some(Vec::new()));
    let store = directory.unwrap().open(Path::new(DIR), 1).unwrap();
    let reads = volume.read_trace.take().unwrap();
    assert_eq!(store.listed(), listed);
    reads.iter().filter(|read| listed.contains(&read.0)).count()
}

/// An open reads the same for each run of the list at any size: three reads a run, so
/// fifteen more for six runs than for one, at 250 rows a run and at 2,000.
fn open_law(defect: Defect) -> Result<(), &'static str> {
    for each in [250, 2_000] {
        let (one, six) = (opened(1, each, defect), opened(6, each, defect));
        println!("{each} rows a run: an open read a run {one} times and six runs {six} times");
        if one > 3 || six != 6 * one {
            return Err(OPEN);
        }
    }
    Ok(())
}

#[test]
fn an_open_of_six_runs_reads_three_times_for_each() {
    open_law(Defect::None).unwrap();
}

#[test]
fn seeded_open_that_reads_a_run_once_more_is_refused() {
    assert_eq!(open_law(Defect::ExtraRunReadOnOpen), Err(OPEN));
}

/// A run of the newest level that owes for its deletes, with a newer run of that level
/// above it and a run of the next level below: the join of the two is the merge that is
/// due, it writes no more than the two hold, and the rest leaves no run that owes.
/// Returns the bytes the first merge wrote.
fn owing(defect: Defect) -> Result<u64, &'static str> {
    let options = Options {
        level_deletes: 8,
        ..options()
    };
    let mut rig = Rig::new(options, defect);
    let flush = |rig: &mut Rig| {
        assert!(rig.store.choose_job(Chosen::Flush(0)));
        while rig.call() {}
    };
    rig.commit(0..600, 41);
    flush(&mut rig);
    let deletes = (100..120).map(|row| Operation::Delete(key_bytes(row).to_vec()));
    let batch = Batch::new(deletes).unwrap();
    rig.store.commit(&batch, Durability::Strict).unwrap();
    flush(&mut rig);
    rig.commit(1_000..1_010, 42);
    flush(&mut rig);
    rig.store.chosen = false;
    assert_eq!(rig.levels(), [2, 1, 0]);
    assert!(rig.store.runs[1].adjacent.get() > options.level_deletes);
    let small: u64 = rig.store.runs[..2].iter().map(|run| run.file.length).sum();
    let job = rig.store.merge_job().unwrap();
    assert!(rig.call());
    let output = rig.store.merge.as_ref().unwrap().file;
    while rig
        .store
        .merge
        .as_ref()
        .is_some_and(|merge| merge.file == output)
    {
        rig.call();
    }
    let wrote = rig.length(output);
    println!(
        "the merge of runs {} to {} wrote {wrote} B where the two newest hold {small} B",
        job.from, job.to
    );
    if (job.from, job.to) != (0, 2) || wrote > small {
        return Err(FIRST);
    }
    while rig.call() {}
    let owes = |run: &crate::run::Run| run.adjacent.get() > options.level_deletes;
    let last = rig.store.runs.len() - 1;
    assert!(
        !rig.store.runs[..last].iter().any(owes),
        "a rest left a run owing"
    );
    assert_eq!(rig.store.get(&key_bytes(110)), Ok(None));
    assert_eq!(rig.store.get(&key_bytes(1_005)), Ok(Some(vec![42; 300])));
    Ok(wrote)
}

#[test]
fn a_run_that_owes_joins_the_newer_run_above_it_first() {
    owing(Defect::None).unwrap();
}

#[test]
fn seeded_merge_down_ahead_of_the_join_is_refused() {
    assert_eq!(owing(Defect::OwingMergesDownFirst), Err(FIRST));
}

const HELD: &str = "the join and the merge down wrote other rows, or more than their inputs held";

/// Every row the store holds, by a range over all of it.
fn held(store: &WebStore<Volume>) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut found = BTreeMap::new();
    let visit =
        &mut |key: &[u8], value: &[u8]| found.insert(key.to_vec(), value.to_vec()).is_none();
    store.range(ALL, visit).unwrap();
    found
}

/// The newest of `small` runs of the newest level owes for its deletes, over a run of
/// the next level: the merge that is due is the join of them all, and the rest writes
/// the newest level once and then the merge down. The whole store is read back when the
/// join has published and again at the rest, against the rows that were put and not
/// deleted, and the join's output is no longer than the runs it took, as the merge
/// down's is no longer than its two. `defect` is the engine from the first merge.
/// Returns the first merge, the merges to the rest and the bytes they wrote over the
/// bytes the newest level held.
fn newest_owes(small: u32, defect: Defect) -> Result<((usize, usize), u32, u64), &'static str> {
    let options = Options {
        level_deletes: 8,
        ..options()
    };
    let mut rig = Rig::new(options, Defect::None);
    let flush = |rig: &mut Rig| {
        assert!(rig.store.choose_job(Chosen::Flush(0)));
        while rig.call() {}
    };
    rig.commit(0..600, 41);
    flush(&mut rig);
    for run in 1..small {
        rig.commit(1_000 * run..1_000 * run + 10, 42);
        flush(&mut rig);
    }
    let deletes = (100..120).map(|row| Operation::Delete(key_bytes(row).to_vec()));
    let batch = Batch::new(deletes).unwrap();
    rig.store.commit(&batch, Durability::Strict).unwrap();
    flush(&mut rig);
    rig.store.chosen = false;
    rig.store.defect = defect;
    assert_eq!(rig.levels(), [small as usize, 1, 0]);
    assert!(rig.store.runs[0].adjacent.get() > options.level_deletes);
    let rows = self::held(&rig.store);
    assert_eq!(rows.len(), 580 + 10 * (small as usize - 1));
    let lengths: Vec<u64> = rig.store.runs.iter().map(|run| run.file.length).collect();
    let held: u64 = lengths[..small as usize].iter().sum();
    let first = rig.store.merge_job().map(|job| (job.from, job.to)).unwrap();
    let (before, mut merges, mut last) = (rig.store.written().maintained, 0, None);
    let mut joined = None;
    while rig.call() {
        let output = rig.store.merge.as_ref().map(|merge| merge.file);
        merges += u32::from(output.is_some() && output != last);
        last = output.or(last);
        // Between the join and the merge down: the join's output over the run below.
        if joined.is_none() && rig.store.runs.len() == 2 {
            joined = Some(rig.store.runs[0].file.length);
            if self::held(&rig.store) != rows || joined > Some(held) {
                return Err(HELD);
            }
        }
    }
    let wrote = rig.store.written().maintained - before;
    let all = joined.unwrap_or(held) + lengths[small as usize];
    if self::held(&rig.store) != rows || rig.store.runs[0].file.length > all {
        return Err(HELD);
    }
    println!(
        "the newest of {small} runs owes: runs {} to {} merged first, {merges} merges and \
         {wrote} B to the rest, the newest level held {held} B",
        first.0, first.1
    );
    assert_eq!(rig.store.get(&key_bytes(110)), Ok(None));
    assert_eq!(rig.store.runs.len(), 1);
    if first != (0, small as usize) || merges != 2 {
        return Err(JOINED);
    }
    Ok((first, merges, wrote))
}

/// With four runs of the newest level the newest owes and all four are joined, and with
/// two the two are: two merges to the rest, the join and the merge down.
#[test]
fn the_newest_run_that_owes_is_joined_with_every_run_of_its_level() {
    for small in [4, 2] {
        newest_owes(small, Defect::None).unwrap();
    }
}

/// An engine that pairs the newest run that owes with the run under it writes that
/// pair, then the pair's output with the next run, and so on down the level.
#[test]
fn seeded_pair_of_the_newest_run_that_owes_is_refused() {
    assert_eq!(newest_owes(4, Defect::NewestOwingPairs), Err(JOINED));
}

/// A join that drops the deletes it meets shows the deleted rows of the run below when
/// it has published, and one that keeps a deleted value writes more than it took.
#[test]
fn seeded_joins_that_lose_a_delete_are_refused_by_the_read_back() {
    for seed in [Defect::MergeDropsDelete, Defect::SkipResumedRow] {
        assert_eq!(newest_owes(4, seed), Err(HELD), "{seed:?}");
    }
}

/// A flush from a full list takes the newest run and has five runs behind its output. A
/// delete of a key the oldest of them holds is written, one of a key the run directly
/// behind holds is written, and one of a key none holds is not; the asks read no block
/// of a run behind. Returns the deletes the flush added to those of the run it took.
fn asked(defect: Defect) -> Result<i64, &'static str> {
    let (volume, mut store) = layered(6, 250, super::tree_law::options(), Defect::None);
    store.defect = defect;
    let mut none = key_bytes(6);
    none[39] = 1;
    // Row 6 is put by the oldest run alone and row 10 by the run behind the newest.
    let keys = [key_bytes(6), key_bytes(10), none];
    let deletes = keys.iter().map(|key| Operation::Delete(key.to_vec()));
    let before = store.runs[0].deletes;
    let behind: Vec<_> = store.runs[1..]
        .iter()
        .map(|run| (run.file.number, run.data_bytes()))
        .collect();
    store
        .commit(&Batch::new(deletes).unwrap(), Durability::Strict)
        .unwrap();
    assert!(store.choose_job(Chosen::Flush(1)));
    volume.read_trace.replace(Some(Vec::new()));
    while {
        volume.serve(&store);
        store.maintain().unwrap()
    } {}
    let reads = volume.read_trace.take().unwrap();
    let block = |read: &(FileNumber, u64, usize)| {
        behind
            .iter()
            .any(|&(file, data)| file == read.0 && read.1 >= 16 && read.1 < 16 + data)
    };
    let blocks = reads.iter().filter(|read| block(read)).count();
    let added = store.runs[0].deletes as i64 - before as i64;
    println!("a flush with five runs behind it wrote {added} of three deletes and read {blocks} blocks of them");
    if added != 2 || blocks != 0 || store.runs.len() != manifest::MAX_RUNS {
        return Err(ASKED);
    }
    for key in &keys {
        assert_eq!(store.get(key), Ok(None));
    }
    Ok(added)
}

#[test]
fn a_writer_asks_the_five_runs_behind_its_output() {
    asked(Defect::None).unwrap();
}

#[test]
fn seeded_writers_are_refused_by_the_five_runs_behind() {
    for defect in [Defect::DeletesKeptToOldest, Defect::AsksPastTheRunBehind] {
        assert_eq!(asked(defect), Err(ASKED), "{defect:?}");
    }
}

const CARRIED: &str = "a store that a list of four filled did not open, read and carry on";

/// A store filled under a list of four whose flush goes into the newest run, as the
/// build before the list of six filled one, stopped with a flush under way. This build
/// opens its files, reads its rows, takes 100 rows more, rests within its own bound and
/// reads them all. `defect` is the build that opens. Returns the runs it found listed.
fn carried(rows: u32, defect: Defect) -> Result<usize, &'static str> {
    let four = Options {
        list_runs: 4,
        ..options()
    };
    let mut rig = Rig::new(four, Defect::FlushIntoNewest);
    let mut wanted = BTreeMap::new();
    let put = |rig: &mut Rig, wanted: &mut BTreeMap<Vec<u8>, Vec<u8>>, from: u32, byte: u8| {
        rig.commit(from..from + 25, byte);
        for row in from..from + 25 {
            wanted.insert(key_bytes(row).to_vec(), vec![byte; 300]);
        }
    };
    for from in (0..rows).step_by(25) {
        put(&mut rig, &mut wanted, from, 41);
        (0..4).for_each(|_| _ = rig.call());
    }
    // Rows put again until a commit leaves a flush under way and a log beside it.
    let mut from = 0;
    while rig.store.rewrite.is_none() || rig.store.log.record_bytes == 0 {
        put(&mut rig, &mut wanted, from, 42);
        rig.call();
        from += 25;
    }
    assert!(rig.store.runs.len() <= 4 && rig.store.state.frozen.is_some());
    let image = rig.volume.bytes.borrow().clone();
    drop(rig);
    let volume = Volume::from_files(image);
    let mut directory = WebDirectory::with_options(volume.clone(), options()).unwrap();
    directory.defect = defect;
    let read = |store: &WebStore<Volume>| {
        let mut found = BTreeMap::new();
        let visit =
            &mut |key: &[u8], value: &[u8]| found.insert(key.to_vec(), value.to_vec()).is_none();
        store.range(ALL, visit).map(|()| found)
    };
    let Ok(store) = directory.open(Path::new(DIR), 2) else {
        return Err(CARRIED);
    };
    let listed = store.runs.len();
    if read(&store).as_ref() != Ok(&wanted) {
        return Err(CARRIED);
    }
    let mut rig = Rig { volume, store };
    for from in (1 << 24..(1 << 24) + 100).step_by(25) {
        put(&mut rig, &mut wanted, from, 43);
        rig.call();
    }
    while rig.call() {}
    let levels = rig.levels();
    println!(
        "{rows} rows: opened on {listed} runs with a flush under way, and rested on {levels:?}"
    );
    if read(&rig.store) != Ok(wanted) || levels[0] > 2 || levels[1] > 1 || levels[2] > 1 {
        return Err(CARRIED);
    }
    Ok(listed)
}

#[test]
fn a_store_that_a_list_of_four_filled_opens_and_carries_on() {
    assert!(carried(2_000, Defect::None).unwrap() <= 4);
}

#[test]
#[ignore = "hourly: a store that a list of four filled, at 16,000 rows"]
fn hourly_a_store_that_a_list_of_four_filled_opens_and_carries_on() {
    assert!(carried(16_000, Defect::None).unwrap() <= 4);
}

/// A build that drops the last edit of a record it replays loses a row of the logs.
#[test]
fn seeded_open_of_a_store_that_a_list_of_four_filled_is_refused() {
    assert_eq!(carried(2_000, Defect::DropLastEdit), Err(CARRIED));
}

const SEVEN: &str = "the list must be four to six runs: format 1 reserves a count of seven";

/// A list of seven is no option of a host: the options refuse it by name. Returns what
/// a store answered whose directory lists seven all the same, which only a check can
/// make: the runs it listed when its own writer check stopped it, and its refusals of
/// that call, of an open and of a destroy.
fn seven(defect: Defect) -> Result<(usize, [Refusal; 3]), &'static str> {
    let options = Options {
        list_runs: 7,
        ..options()
    };
    let refused = WebDirectory::<Volume>::admit(&options, defect).err();
    if refused != Some(Refusal::HostFailure(SEVEN.into())) {
        return Err(SEVEN);
    }
    assert!(WebDirectory::with_options(Volume::new(), options).is_err());
    let mut rig = Rig::new(self::options(), defect);
    rig.store.options.list_runs = 7;
    rig.store.chosen = true;
    let mut stopped = None;
    for row in 0..12 {
        let put = |row| Operation::Put(key_bytes(row).to_vec(), vec![41; 300]);
        let batch = Batch::new((100 * row..100 * row + 60).map(put)).unwrap();
        stopped = rig.store.commit(&batch, Durability::Strict).err();
        while stopped.is_none() && rig.store.owes_work() {
            rig.volume.serve(&rig.store);
            stopped = rig.store.maintain().err();
        }
        if stopped.is_some() {
            break;
        }
    }
    let Rig { volume, store } = rig;
    let listed = store.runs.len();
    drop(store);
    let directory = WebDirectory::with_options(volume, self::options()).unwrap();
    let open = directory.open(Path::new(DIR), 1).map(drop).unwrap_err();
    let destroy = directory.destroy(Path::new(DIR)).unwrap_err();
    Ok((listed, [stopped.ok_or(REST)?, open, destroy]))
}

#[test]
fn a_list_of_seven_is_refused_by_the_options() {
    let (listed, refusals) = seven(Defect::None).unwrap();
    println!("a seeded list of {listed} runs: {refusals:?}");
    let format = Refusal::UnsupportedFormat { version: 1 };
    assert_eq!(listed, 7);
    assert_eq!(refusals, [format.clone(), format.clone(), format]);
}

#[test]
fn seeded_options_that_accept_a_list_of_seven_are_refused() {
    assert_eq!(seven(Defect::ListOfSeven).map(drop), Err(SEVEN));
}
