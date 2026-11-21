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
const OWED: &str = "maintenance owes work and the pace states none to write";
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

    /// A new handle over the same files, as after a close.
    fn reopen(self, options: Options, defect: Defect) -> Self {
        let Self { volume, store } = self;
        drop(store);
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
    /// Calls read with nothing owed, with a freeze owed that had no place, with a commit
    /// refused for room, with both jobs in flight, behind a commit answered busy, first
    /// behind an open and with only a publication's files to hand back; and the jobs that
    /// began in a call, held to the figure read before it.
    idle: u32,
    waiting: u32,
    pressed: u32,
    both: u32,
    busy: u32,
    opened: u32,
    handed: u32,
    begun: u32,
}

/// A history of the figures' check: the list's length, the calls after a commit (three
/// to five where 0), and the commits between two refusals for room, two opens and two
/// rests.
#[derive(Clone, Copy)]
struct History {
    list: usize,
    calls: u32,
    press: u32,
    open: u32,
    rest: u32,
    /// The bound on what an open replays, where it is not the default's.
    replay: u64,
}

const HISTORIES: [History; 3] = [
    History {
        list: 6,
        calls: 0,
        press: 0,
        open: 0,
        rest: 0,
        replay: 0,
    },
    History {
        list: 5,
        calls: 2,
        press: 0,
        open: 13,
        rest: 0,
        replay: 0,
    },
    History {
        list: 6,
        calls: 1,
        press: 17,
        open: 0,
        rest: 11,
        replay: 48 << 10,
    },
];

struct Watch {
    options: Options,
    found: Figures,
    /// The output file of each job read: its figure, its length then, and the lengths
    /// of its inputs.
    read: Vec<(FileNumber, u64, u64, u64, &'static str)>,
    /// The flush's figures read since the log or the refusal last changed, with a
    /// freeze owed and no flush in flight.
    owed: Vec<u64>,
    opened: bool,
    /// Each law that failed, and what was printed of it, once for each kind of reading.
    failed: BTreeSet<&'static str>,
    printed: BTreeSet<&'static str>,
}

impl Watch {
    fn fail(&mut self, law: &'static str, kind: &'static str, line: String) {
        self.failed.insert(law);
        if self.printed.insert(kind) {
            println!("{line}");
        }
    }

    /// The pace, which states work wherever it says work is owed.
    fn states(&mut self, rig: &Rig) -> Pace {
        let pace = rig.store.written();
        if pace.owes && pace.flush_left == 0 && pace.merge_left == 0 {
            if rig.store.retired.is_none() {
                let pressed = rig.store.pressed;
                let line = format!("work is owed, refused for room {pressed}: {pace:?}");
                self.fail(OWED, "owed", line);
            }
            self.found.handed += u32::from(rig.store.retired.is_some());
        }
        pace
    }

    /// A strict batch of these rows, sent again after a call where it is answered busy.
    fn commit(&mut self, rig: &mut Rig, rows: std::ops::Range<u32>, byte: u8) {
        let put = |row| Operation::Put(key_bytes(row).to_vec(), vec![byte; 300]);
        let batch = Batch::new(rows.map(put)).unwrap();
        while let Err(refusal) = rig.store.commit(&batch, Durability::Strict) {
            assert_eq!(refusal, Refusal::Busy);
            self.found.busy += 1;
            self.call(rig);
        }
        self.owed.clear();
        self.states(rig);
    }

    /// One maintenance call, with the figures read before it held to the files after.
    fn call(&mut self, rig: &mut Rig) -> bool {
        let (options, slice) = (self.options, self.options.slice_bytes as u64);
        let before = self.states(rig);
        let store = &rig.store;
        let pressed = store.pressed;
        let due = (store.merge.is_none() && !pressed).then(|| store.merge_job());
        let lengths = stated(rig);
        // The room, from the manifest: the merge in flight holds its runs.
        let held = (store.merge.as_ref()).map_or(lengths.len(), |merge| merge.job.from);
        let small = |length: &&u64| **length < options.level_bytes;
        let small = lengths[..held].iter().take_while(small).count();
        let places = (options.list_runs - lengths.len() + small) as u64;
        let room = places * options.level_bytes - lengths[..small].iter().sum::<u64>();
        self.found.rooms += 1;
        if before.list_room != room {
            let line = format!("room {} where the files count {room}", before.list_room);
            self.fail(FIGURE, "room", line);
        }
        let freeze = store.rewrite.is_none() && store.log.end > format::UNIT;
        if freeze && (store.freeze_due() || pressed) {
            self.owed.push(before.flush_left);
            self.found.waiting += u32::from(store.flush_job().is_none());
        }
        self.found.pressed += u32::from(pressed && before.owes);
        self.found.idle += u32::from(!before.owes);
        self.found.both += u32::from(store.rewrite.is_some() && store.merge.is_some());
        self.found.opened += u32::from(std::mem::take(&mut self.opened));
        let frozen = |rig: &Rig| rig.store.state.frozen.map_or(0, |log| rig.length(log));
        let mut flew = [None; 2];
        for (flush, job) in [(true, &store.rewrite), (false, &store.merge)] {
            let Some(job) = job else { continue };
            let inputs = lengths[job.job.from..job.job.to].iter().sum::<u64>();
            let inputs = inputs + [0, frozen(rig)][usize::from(flush)];
            let figure = [before.merge_left, before.flush_left][usize::from(flush)];
            let kind = ["a merge in flight", "a flush in flight"][usize::from(flush)];
            self.read
                .push((job.file, figure, rig.length(job.file), inputs, kind));
            *[&mut self.found.merges, &mut self.found.flushes][usize::from(flush)] += 1;
            flew[usize::from(flush)] = Some(job.file);
        }
        let more = rig.call();
        if let (Some(Some(job)), Some(merge)) = (due, &rig.store.merge) {
            // The merge that was due began: its inputs are what the figure said.
            let inputs = lengths[job.from..job.to].iter().sum::<u64>();
            self.found.due += 1;
            let same = (merge.job.from, merge.job.to) == (job.from, job.to);
            let stated = before.merge_left;
            let near = stated >= inputs * 7 / 8 && stated <= inputs * 9 / 8 + FRAMES;
            if !same || !near {
                let line = format!("a due merge stated {stated}, its runs hold {inputs}");
                self.fail(FIGURE, "due", line);
            }
        }
        // A job that began in this call: the figure read before it, and for a flush the
        // least read since its log last changed.
        for (flush, job) in [(true, &rig.store.rewrite), (false, &rig.store.merge)] {
            let Some(job) = job
                .as_ref()
                .filter(|job| flew[usize::from(flush)] != Some(job.file))
            else {
                continue;
            };
            let inputs = lengths[job.job.from..job.job.to].iter().sum::<u64>();
            let inputs = inputs + [0, frozen(rig)][usize::from(flush)];
            let figure = [before.merge_left, before.flush_left][usize::from(flush)];
            let kind = ["a merge that began", "a flush that began"][usize::from(flush)];
            self.read.push((job.file, figure, 0, inputs, kind));
            self.found.begun += 1;
            if flush {
                let least = self.owed.drain(..).min().unwrap_or(figure);
                self.read
                    .push((job.file, least, 0, inputs, "a flush that waited"));
            }
        }
        // A job that published: what each reading of it went on to write.
        let listed = rig.store.listed();
        for (file, figure, length, inputs, kind) in std::mem::take(&mut self.read) {
            if !listed.contains(&file) {
                let flying = [&rig.store.rewrite, &rig.store.merge];
                if flying
                    .iter()
                    .any(|job| job.as_ref().is_some_and(|job| job.file == file))
                {
                    self.read.push((file, figure, length, inputs, kind));
                }
                continue;
            }
            let wrote = rig.length(file) - length;
            let most = inputs.saturating_sub(length) + inputs / 8 + FRAMES + slice;
            if wrote > figure || figure > most {
                let line = format!("{kind} stated {figure} with {length} written of inputs of {inputs}, and wrote {wrote} more");
                self.fail(FIGURE, kind, line);
            }
        }
        more
    }
}

/// The three figures against the files, at every call of three histories of a fill of
/// `rows` and its churn (`Pace`): the calls after each commit, those a commit answered
/// busy waits for, and those of a rest; with nothing owed, a freeze owed and waiting
/// for a place, a commit refused for room, a job due and not begun, both jobs in flight,
/// and behind an open. A job goes on to write no more than its figure, counted as the
/// length its output file reaches: the figure read at each call it was in flight, the
/// one read before the call it began in, and for a flush the least read since its log
/// or the refusal for room last changed. A figure is no more than its job's inputs'
/// lengths on the files and the frozen log's, less what the output holds, with an eighth
/// of them, 16 KiB and a slice for the frames a bound allows. A merge that is due
/// states its input runs' lengths as the manifest on the files states them, within that
/// eighth, and begins on them. Where work is owed a figure is above zero, in every
/// state but one: a publication's files are all that is left to hand back, which
/// writes nothing. A commit over a bound of the logs begins the freeze in its own
/// slice; the figures before it state nothing, rightly, since nothing was owed until
/// its batch came, and the figure read behind it holds what that flush writes. The
/// list's room is the newest level's target for each free place and each leading run
/// of that level no merge holds, less those runs' lengths, counted from the manifest
/// on the files.
fn figures(rows: u32, histories: &[History], defect: Defect) -> Result<Figures, Vec<&'static str>> {
    let mut watch = Watch {
        options: options(),
        found: Figures::default(),
        read: Vec::new(),
        owed: Vec::new(),
        opened: false,
        failed: BTreeSet::new(),
        printed: BTreeSet::new(),
    };
    for &history in histories {
        let began = std::time::Instant::now();
        let options = Options {
            list_runs: history.list,
            replay_bytes: [history.replay, 3 << 20][usize::from(history.replay == 0)],
            ..options()
        };
        watch.options = options;
        let mut rig = Rig::new(options, defect);
        let every = |commit: u32, each: u32| each != 0 && commit % each == each - 1;
        for commit in 0..2 * rows / 25 {
            let (from, pass) = (25 * commit % rows, 25 * commit / rows);
            watch.commit(&mut rig, from..from + 25, 41 + pass as u8);
            if every(commit, history.press) {
                // As a commit refused for room leaves the store.
                rig.store.pressed = true;
                watch.owed.clear();
            }
            if every(commit, history.open) {
                rig = rig.reopen(options, defect);
                (watch.opened, watch.owed) = (true, Vec::new());
            }
            let calls =
                [history.calls + commit % 2, 3 + commit % 3][usize::from(history.calls == 0)];
            for _ in 0..calls {
                watch.call(&mut rig);
            }
            while every(commit, history.rest) && watch.call(&mut rig) {}
        }
        let (list, took) = (history.list, began.elapsed());
        println!("{rows} rows, a list of {list}: {:?}, {took:?}", watch.found);
    }
    match watch.failed.is_empty() {
        true => Ok(watch.found),
        false => Err(watch.failed.into_iter().collect()),
    }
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
    let found = figures(rows, &HISTORIES, Defect::None).unwrap();
    assert!(
        found.flushes >= 20 && found.merges >= 20 && found.due >= 5,
        "{found:?}"
    );
    // Each state the histories are for was read, and jobs began at a figure.
    let states = [found.idle, found.waiting, found.pressed, found.both];
    let floors = [10, 100, 15, 40];
    assert!(states
        .iter()
        .zip(floors)
        .all(|(read, floor)| *read >= floor));
    let states = [found.busy, found.opened, found.handed, found.begun];
    let floors = [80, 6, 10, 50];
    assert!(states
        .iter()
        .zip(floors)
        .all(|(read, floor)| *read >= floor));
}

/// A figure that leaves out the frozen log is less than its flush goes on to write, one
/// that is not reduced by what its output holds is more than its inputs have left, and a
/// room that counts free places alone is not what a full list can still take. A freeze
/// that waits for a place and states its log's bytes of records states less than the
/// run its flush writes, and figures that leave out a commit refused for room state
/// nothing where the next call flushes every run.
#[test]
fn seeded_figures_of_the_pace_are_refused() {
    for (defect, history, refusal) in [
        (Defect::PaceForgetsLog, 0, vec![FIGURE]),
        (Defect::PaceKeepsWhole, 0, vec![FIGURE]),
        (Defect::PaceRoomOfFreePlaces, 0, vec![FIGURE]),
        (Defect::PaceWaitsByRecords, 0, vec![FIGURE]),
        (Defect::PaceForgetsPressed, 2, vec![FIGURE, OWED]),
    ] {
        let found = figures(2_000, &HISTORIES[history..=history], defect);
        assert_eq!(found.map(drop), Err(refusal), "{defect:?}");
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

/// The newest of `small` runs of the newest level owes for its deletes, over a run of
/// the next level: the merge that is due is the join of them all, and the rest writes
/// the newest level once and then the merge down. Returns the first merge, the merges
/// to the rest and the bytes they wrote over the bytes the newest level held.
fn newest_owes(small: u32, defect: Defect) -> Result<((usize, usize), u32, u64), &'static str> {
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
    for run in 1..small {
        rig.commit(1_000 * run..1_000 * run + 10, 42);
        flush(&mut rig);
    }
    let deletes = (100..120).map(|row| Operation::Delete(key_bytes(row).to_vec()));
    let batch = Batch::new(deletes).unwrap();
    rig.store.commit(&batch, Durability::Strict).unwrap();
    flush(&mut rig);
    rig.store.chosen = false;
    assert_eq!(rig.levels(), [small as usize, 1, 0]);
    assert!(rig.store.runs[0].adjacent.get() > options.level_deletes);
    let held: u64 = rig.store.runs[..small as usize]
        .iter()
        .map(|run| run.file.length)
        .sum();
    let first = rig.store.merge_job().map(|job| (job.from, job.to)).unwrap();
    let (before, mut merges, mut last) = (rig.store.written().maintained, 0, None);
    while rig.call() {
        let output = rig.store.merge.as_ref().map(|merge| merge.file);
        merges += u32::from(output.is_some() && output != last);
        last = output.or(last);
    }
    let wrote = rig.store.written().maintained - before;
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
