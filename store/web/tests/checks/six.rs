//! The list of six runs (LLP 1172.026.004 §5): what a rest leaves listed, what a flush
//! writes, the join of the newest level's runs, an open's reads for each run, and the
//! three figures the store's pace states of its work, each beside a count this check
//! makes from the files.
use super::{churn::Volume, jobs::layered, run_law::key_bytes, *};
use exact_store_api::Operation;

const DIR: &str = "";
/// What a bound on a run's length allows beside an eighth of its entries.
const FRAMES: u64 = 16 << 10;
const REST: &str = "a rest left more runs listed than one of each level and one beside the newest";
const FIGURE: &str = "a figure of the pace is not what the files count";
const FLUSH: &str = "a flush with a place in the list wrote more than its frozen log";
const OPEN: &str = "an open read more for a run than its footer, its root and its filter";
const FIRST: &str = "a run that owes for its deletes was merged down ahead of the join above it";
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
        let put = |row| Operation::Put(key_bytes(row).to_vec(), vec![byte; 300]);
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

/// The lengths the manifest on the files states, newest first.
fn stated(rig: &Rig) -> Vec<u64> {
    let mut files = rig.volume.clone();
    let (_, state) = manifest::latest(&mut files, Defect::None).unwrap().unwrap();
    state.runs().map(|run| run.length).collect()
}

#[derive(Debug, Default)]
struct Figures {
    /// Calls at which a flush and a merge in flight were read, and merges that began at
    /// the figure stated while they were due.
    flushes: u32,
    merges: u32,
    due: u32,
    rooms: u32,
}

/// The three figures against the files, at every call of a fill of `rows` and its churn
/// (`Pace`). A job in flight goes on to write no more than its figure, counted as the
/// length its output file reaches, and its figure is no more than its inputs' lengths on
/// the files and the frozen log's, less what the output holds, with an eighth of them,
/// 16 KiB and a slice for the frames a bound allows. A merge that is due states its
/// input runs' lengths as the manifest on the files states them, within that eighth,
/// and begins on them. The list's room is the newest level's target for each free place and
/// each leading run of that level no merge holds, less those runs' lengths, counted
/// from the manifest on the files.
fn figures(rows: u32, defect: Defect) -> Result<Figures, &'static str> {
    let options = options();
    let mut rig = Rig::new(options, defect);
    let mut found = Figures::default();
    // The output file of each job read in flight: its figure, its length then, and the
    // lengths of its inputs.
    let mut read: Vec<(FileNumber, u64, u64, u64)> = Vec::new();
    let slice = options.slice_bytes as u64;
    for pass in 0..2 {
        for from in (0..rows).step_by(25) {
            rig.commit(from..from + 25, 41 + pass);
            for _ in 0..3 + (from / 25) % 3 {
                let before = rig.store.written();
                let due = rig.store.merge.is_none().then(|| rig.store.merge_job());
                let lengths = stated(&rig);
                // The room, from the manifest: the merge in flight holds its runs.
                let held = rig
                    .store
                    .merge
                    .as_ref()
                    .map_or(lengths.len(), |merge| merge.job.from);
                let small = |length: &&u64| **length < options.level_bytes;
                let small = lengths[..held].iter().take_while(small).count();
                let places = (manifest::MAX_RUNS - lengths.len() + small) as u64;
                let room = places * options.level_bytes - lengths[..small].iter().sum::<u64>();
                found.rooms += 1;
                if before.list_room != room {
                    println!(
                        "{rows} rows: room {} where the files count {room}",
                        before.list_room
                    );
                    return Err(FIGURE);
                }
                let frozen = rig.store.state.frozen.map_or(0, |log| rig.length(log));
                for (flush, job) in [(true, &rig.store.rewrite), (false, &rig.store.merge)] {
                    let Some(job) = job else { continue };
                    let inputs = lengths[job.job.from..job.job.to].iter().sum::<u64>();
                    let inputs = inputs + [0, frozen][usize::from(flush)];
                    let figure = [before.merge_left, before.flush_left][usize::from(flush)];
                    read.push((job.file, figure, rig.length(job.file), inputs));
                    *[&mut found.merges, &mut found.flushes][usize::from(flush)] += 1;
                }
                rig.call();
                if let (Some(Some(job)), Some(merge)) = (due, &rig.store.merge) {
                    // The merge that was due began: its inputs are what the figure said.
                    let inputs = lengths[job.from..job.to].iter().sum::<u64>();
                    found.due += 1;
                    let same = (merge.job.from, merge.job.to) == (job.from, job.to);
                    let stated = before.merge_left;
                    let near = stated >= inputs * 7 / 8 && stated <= inputs * 9 / 8 + FRAMES;
                    if !same || !near {
                        println!(
                            "{rows} rows: a due merge stated {}, its runs hold {inputs}",
                            before.merge_left
                        );
                        return Err(FIGURE);
                    }
                }
                // A job that published: what each reading of it went on to write.
                let listed = rig.store.listed();
                for (file, figure, length, inputs) in std::mem::take(&mut read) {
                    if !listed.contains(&file) {
                        let flying = [&rig.store.rewrite, &rig.store.merge];
                        if flying
                            .iter()
                            .any(|job| job.as_ref().is_some_and(|job| job.file == file))
                        {
                            read.push((file, figure, length, inputs));
                        }
                        continue;
                    }
                    let wrote = rig.length(file) - length;
                    let most = inputs.saturating_sub(length) + inputs / 8 + FRAMES + slice;
                    if wrote > figure || figure > most {
                        println!("{rows} rows: a job stated {figure} with {length} written of inputs of {inputs}, and wrote {wrote} more");
                        return Err(FIGURE);
                    }
                }
            }
        }
    }
    println!("{rows} rows: {found:?}");
    Ok(found)
}

#[test]
fn the_paces_figures_are_what_the_files_count() {
    figures_law(2_000);
}

#[test]
#[ignore = "hourly: the pace's figures at 16,000 rows"]
fn hourly_the_paces_figures_are_what_the_files_count() {
    figures_law(16_000);
}

fn figures_law(rows: u32) {
    let found = figures(rows, Defect::None).unwrap();
    assert!(
        found.flushes >= 20 && found.merges >= 20 && found.due >= 5,
        "{found:?}"
    );
}

/// A figure that leaves out the frozen log is less than its flush goes on to write, one
/// that is not reduced by what its output holds is more than its inputs have left, and a
/// room that counts free places alone is not what a full list can still take.
#[test]
fn seeded_figures_of_the_pace_are_refused() {
    for defect in [
        Defect::PaceForgetsLog,
        Defect::PaceKeepsWhole,
        Defect::PaceRoomOfFreePlaces,
    ] {
        assert_eq!(figures(2_000, defect).map(drop), Err(FIGURE), "{defect:?}");
    }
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
