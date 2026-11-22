use super::*;
use exact_store_api::Operation;
use std::time::Instant;

#[derive(Clone, Default)]
pub(super) struct Volume {
    pub(super) bytes: Rc<RefCell<BTreeMap<FileNumber, Vec<u8>>>>,
    pub(super) counts: Rc<Cell<Calls>>,
    pub(super) read_trace: ReadCalls,
    pub(super) flush_trace: Option<Rc<RefCell<FlushTrace>>>,
}

/// The bytes written to each file since its last flush, and each flush with its bytes.
#[derive(Default)]
pub(super) struct FlushTrace {
    pub(super) pending: BTreeMap<FileNumber, u64>,
    pub(super) flushed: Vec<(FileNumber, u64)>,
}

impl Volume {
    pub(super) fn new() -> Self {
        Self::from_files([0, 1, 2].map(|file| (file, Vec::new())).into())
    }

    pub(super) fn from_files(bytes: BTreeMap<FileNumber, Vec<u8>>) -> Self {
        Self {
            bytes: Rc::new(RefCell::new(bytes)),
            ..Self::default()
        }
    }

    fn count(&self, update: impl FnOnce(&mut Calls)) {
        let mut counts = self.counts.get();
        update(&mut counts);
        self.counts.set(counts);
    }

    pub(super) fn serve(&self, requests: &impl FileRequests) {
        let mut bytes = self.bytes.borrow_mut();
        for file in requests.finished() {
            bytes.remove(file);
        }
        for &file in requests.needed() {
            bytes.entry(file).or_default();
        }
    }
}

impl FileInventory for Volume {
    fn present(&self) -> Vec<FileNumber> {
        self.bytes.borrow().keys().copied().collect()
    }
}

impl FileLayer for Volume {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        let _part = span(Part::Files);
        self.count(|calls| calls.lengths += 1);
        self.bytes
            .borrow()
            .get(&file)
            .map(|data| data.len() as u64)
            .ok_or(FileRefusal::NotFound)
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        let _part = span(Part::Files);
        if let Some(trace) = self.read_trace.borrow_mut().as_mut() {
            trace.push((file, at, out.len()));
        }
        self.count(|calls| {
            calls.reads += 1;
            calls.read_bytes += out.len() as u64;
        });
        let bytes = self.bytes.borrow();
        let data = bytes.get(&file).ok_or(FileRefusal::NotFound)?;
        let at = usize::try_from(at).map_err(|_| FileRefusal::ShortRead)?;
        let src = data
            .get(at..)
            .and_then(|tail| tail.get(..out.len()))
            .ok_or(FileRefusal::ShortRead)?;
        out.copy_from_slice(src);
        Ok(())
    }

    fn write(&mut self, file: FileNumber, at: u64, data: &[u8]) -> Result<(), FileRefusal> {
        let _part = span(Part::Files);
        self.count(|calls| {
            calls.writes += 1;
            calls.written_bytes += data.len() as u64;
        });
        let mut bytes = self.bytes.borrow_mut();
        let contents = bytes.get_mut(&file).ok_or(FileRefusal::NotFound)?;
        let at = usize::try_from(at).map_err(|_| FileRefusal::NoSpace)?;
        let end = at.checked_add(data.len()).ok_or(FileRefusal::NoSpace)?;
        if end > contents.len() {
            contents.resize(end, 0);
        }
        contents[at..end].copy_from_slice(data);
        if let Some(trace) = &self.flush_trace {
            *trace.borrow_mut().pending.entry(file).or_default() += data.len() as u64;
        }
        Ok(())
    }

    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        self.count(|calls| calls.trims += 1);
        let length = usize::try_from(length).map_err(|_| FileRefusal::NoSpace)?;
        self.bytes
            .borrow_mut()
            .get_mut(&file)
            .ok_or(FileRefusal::NotFound)?
            .resize(length, 0);
        Ok(())
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        let _part = span(Part::Files);
        self.count(|calls| calls.flushes += 1);
        if !self.bytes.borrow().contains_key(&file) {
            return Err(FileRefusal::NotFound);
        }
        if let Some(trace) = &self.flush_trace {
            let mut trace = trace.borrow_mut();
            let bytes = trace.pending.remove(&file).unwrap_or(0);
            trace.flushed.push((file, bytes));
        }
        Ok(())
    }
}

impl Host for Volume {
    type Files = Self;

    fn files(&self, _: &Path) -> Result<Self, Refusal> {
        Ok(self.clone())
    }

    fn claim_writer(&self, _: &mut Self, _: Epoch) -> Result<(), Refusal> {
        Ok(())
    }

    fn busy(&self, _: &Path) -> bool {
        false
    }

    fn allowance(&self, _: &Self) -> Option<u64> {
        None
    }
}

fn key(row: u32, length: usize) -> Vec<u8> {
    let mut key = row.to_be_bytes().to_vec();
    key.resize(length, 0);
    key
}

fn settle(store: &mut WebStore<Volume>, volume: &Volume) {
    loop {
        volume.serve(store);
        if !store.maintain().unwrap() {
            volume.serve(store);
            return;
        }
    }
}

fn settled_run(rows: u32, key_len: usize, value_len: usize) -> (WebStore<Volume>, Volume) {
    let volume = Volume::new();
    let initial = by_extent(Options {
        freeze_bytes: 0,
        backpressure_bytes: u64::MAX,
        ..Options::default()
    });
    let dir = WebDirectory::with_options(volume.clone(), initial).unwrap();
    let mut store = dir.open(Path::new(""), 1).unwrap();
    for start in (0..rows).step_by(1024) {
        let batch = Batch::new(
            (start..rows.min(start + 1024))
                .map(|row| Operation::Put(key(row, key_len), vec![41; value_len])),
        )
        .unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    settle(&mut store, &volume);
    store.options = Options::default();
    (store, volume)
}

fn strict_churn(rows: u32, key_len: usize, value_len: usize) {
    let (mut store, volume) = settled_run(rows, key_len, value_len);
    let run_len = store.state.runs[0].unwrap().length;

    let record = (key_len + value_len + 38) as u64;
    let record_bound = store
        .options
        .freeze_bytes
        .max(run_len / store.options.level_ratio.get());
    let record_rows = record_bound / record + 1;
    let extent_rows = (16 << 20) / format::UNIT + 1;
    let cycle_rows = record_rows.min(extent_rows);
    let mut cycles = 0;
    let mut forced = 0;
    let mut extent = 0;
    volume.counts.set(Calls::default());
    let start = Instant::now();
    for row in 0..rows {
        let at = store.log.end;
        let before = volume.counts.get();
        let batch = Batch::new([Operation::Put(key(row, key_len), vec![42; value_len])]).unwrap();
        store.commit(&batch, Durability::Strict).unwrap();
        let after = volume.counts.get();
        assert_eq!(after.total() - before.total(), 6);
        assert_eq!(after.written_bytes - before.written_bytes, record);
        assert_eq!(store.log.end - at, format::UNIT);
        extent += store.log.end - at;
        if store.owes_work() {
            let prior = store.state.runs[0];
            forced += u64::from(store.log.record_bytes <= record_bound);
            settle(&mut store, &volume);
            assert_ne!(prior, store.state.runs[0]);
            cycles += 1;
        }
    }
    let wall = start.elapsed();
    let calls = volume.counts.get();
    assert_eq!(cycles, u64::from(rows) / cycle_rows);
    assert_eq!(forced, if extent_rows < record_rows { cycles } else { 0 });
    assert_eq!(
        calls.written_bytes,
        record * u64::from(rows)
            + cycles * (run_len + format::UNIT + 2 * manifest::MAX_BYTES as u64),
    );
    assert_eq!(
        store.get(&key(0, key_len)).unwrap(),
        Some(vec![42; value_len])
    );
    assert_eq!(
        store.get(&key(rows - 1, key_len)).unwrap(),
        Some(vec![42; value_len])
    );
    disk_reading(&volume, rows, key_len, value_len);
    // New run and log files occupy new extents. The manifest writes reuse its slots.
    let charged = extent + cycles * (run_len + format::UNIT);
    let logical = u64::from(rows) * (key_len + value_len) as u64;
    println!(
        "strict churn: {rows} rows {key_len}/{value_len} B | logical {logical} B | writes {} B ({:.3} B/B) | charged extent {charged} B ({:.3} B/B) | log extent {extent} B ({:.3} B/B) | cycles {cycles}, extent-only {forced} | {wall:?}",
        calls.written_bytes,
        calls.written_bytes as f64 / logical as f64,
        charged as f64 / logical as f64,
        extent as f64 / logical as f64,
    );
}

#[test]
fn single_strict_commit_churn() {
    for (key, value) in [(4, 16), (40, 300)] {
        strict_churn(1_000, key, value);
    }
    grouped_churn(1_000);
}

// Eight slices at 5 ms leave room for 25 arrivals per second before commit time.
fn scheduled(rows: u32, width: u32, defect: Defect) -> Result<(), (u32, Refusal)> {
    let (mut store, volume) = settled_run(rows, 40, 300);
    if rows == 512_000 {
        assert!(store.state.runs[0].unwrap().length / 8 > 16 << 20);
    }
    store.defect = defect;
    if defect == Defect::LateExtentRewrite {
        store.options.backpressure_bytes = 16 << 20;
        store.options.freeze_bytes = u64::MAX;
        store.options = by_extent(store.options);
    }
    let mut peak_extent = 0;
    let mut cycles = 0;
    let start = Instant::now();
    for commit in 1..=30_000 {
        let strict = width == 1 || commit % 20 == 0;
        let batch = Batch::new((0..width).map(|i| {
            let row = ((commit - 1) * width + i) % rows;
            Operation::Put(key(row, 40), vec![42; 300])
        }))
        .unwrap();
        let before = volume.counts.get();
        store
            .commit(
                &batch,
                if strict {
                    Durability::Strict
                } else {
                    Durability::Relaxed
                },
            )
            .map_err(|refusal| (commit, refusal))?;
        let after = volume.counts.get();
        assert_eq!(
            (
                after.lengths - before.lengths,
                after.reads - before.reads,
                after.writes - before.writes,
                after.flushes - before.flushes,
                after.trims - before.trims
            ),
            (2, 2, 1, u64::from(strict), 0),
            "{rows} rows, width {width}, commit {commit}"
        );
        assert_eq!(store.backpressure_count(), 0);
        peak_extent = peak_extent.max(store.uncompacted());
        let prior = store.state.runs[0];
        for _ in 0..8 {
            volume.serve(&store);
            store.maintain().unwrap();
        }
        cycles += u32::from(store.state.runs[0] != prior);
        if cycles == 3 {
            assert_eq!(store.get(&key(0, 40)).unwrap(), Some(vec![42; 300]));
            println!(
                "scheduled: {rows} rows, width {width}, {commit} commits, {cycles} rewrites, peak extent {peak_extent} B, {:?}",
                start.elapsed()
            );
            return Ok(());
        }
    }
    panic!("{rows} rows, width {width}: only {cycles} rewrites in 30,000 commits");
}

#[test]
#[ignore = "hourly: scheduled commits through 64,000 rows"]
fn scheduled_commits_at_1000_and_64000_rows() {
    assert_eq!(Options::default().slice_bytes, 32 << 10);
    let mut failures = Vec::new();
    for rows in [1_000, 64_000] {
        for width in [1, 100] {
            if let Err(error) = scheduled(rows, width, Defect::None) {
                failures.push((rows, width, error));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(
        scheduled(64_000, 1, Defect::LateExtentRewrite),
        Err((4098, Refusal::Busy))
    );
}

#[test]
#[ignore = "three host-paced rewrites at 512,000 rows"]
fn hourly_scheduled_commits_at_512000_rows() {
    let results = [
        scheduled(512_000, 1, Defect::None),
        scheduled(512_000, 100, Defect::None),
    ];
    assert_eq!(results, [Ok(()), Ok(())]);
    // A batch of 100 rows passes the freeze's count of entries before its extent, so a
    // late extent is refused on one-row commits, as at 64,000 rows.
    assert_eq!(
        scheduled(512_000, 1, Defect::LateExtentRewrite),
        Err((4098, Refusal::Busy))
    );
}

const STALLED_FREEZE: &str = "the freeze did not publish on the first served call";

fn interleaved_freeze(
    rows: u32,
    width: u32,
    strict_every: u32,
    cadence: u32,
    defect: Defect,
) -> Result<(), &'static str> {
    let (mut store, volume) = settled_run(rows, 40, 300);
    store.defect = defect;
    let mut due = None;
    let mut calls = 0;
    let mut published = None;
    let mut peak = 0;
    let mut first_busy = None;
    let mut busy = 0;
    let mut run = store.state.runs[0].unwrap();
    let run_bytes = run.length;
    let mut freezes = 0;
    let mut rewrites = 0;
    let start = Instant::now();
    let attempts = if strict_every == 0 { 100_000 } else { 30_000 };
    for commit in 1..=attempts {
        let strict = strict_every != 0 && commit % strict_every == 0;
        let batch = Batch::new((0..width).map(|i| {
            let row = ((commit - 1) * width + i) % rows;
            Operation::Put(key(row, 40), vec![42; 300])
        }))
        .unwrap();
        // Over either bound of the logs: their extent, or what an open would replay.
        let pressured = store.uncompacted() > store.options.backpressure_bytes
            || store.replay_over(log::measure(&batch));
        let before = volume.counts.get();
        let prior_number = store.log.number;
        let started = pressured.then(Instant::now);
        let result = store.commit(
            &batch,
            if strict {
                Durability::Strict
            } else {
                Durability::Relaxed
            },
        );
        if !pressured {
            if result == Err(Refusal::Busy) {
                return Err("a commit under both bounds of the logs returned busy");
            }
            assert_eq!(result, Ok(()));
            assert_eq!(
                volume.counts.get().total() - before.total(),
                5 + u64::from(strict)
            );
        } else if result == Err(Refusal::Busy) {
            assert_eq!(store.log.number, prior_number);
            let after = volume.counts.get();
            let file_calls = after.total() - before.total();
            let written = after.written_bytes - before.written_bytes;
            let flushes = after.flushes - before.flushes;
            let budget = store.options.slice_bytes as u64;
            assert!(file_calls <= 4 + 3 * (budget / (format::UNIT - 4)) + 11);
            assert!(written <= budget && flushes <= 3);
            if first_busy.is_none() {
                println!(
                    "first busy: {rows} rows, width {width}, one call per {cadence} commits, attempt {commit} | {file_calls} file calls, {written} B written, {flushes} flushes, {:?}",
                    started.unwrap().elapsed()
                );
            }
            first_busy.get_or_insert(commit);
            busy += 1;
        } else {
            assert_eq!(result, Ok(()));
        }
        peak = peak.max(store.uncompacted());
        if store.owes_work() {
            due.get_or_insert(commit);
        }
        if commit % cadence == 0 && (busy == 0 || published == Some(1)) {
            volume.serve(&store);
            let before = volume.counts.get();
            let freeze_due =
                store.freeze_due() && store.rewrite.is_none() && store.retired.is_none();
            let flush_old = store.log.through != store.log.number;
            let call = Instant::now();
            store.maintain().unwrap();
            peak = peak.max(store.uncompacted());
            if freeze_due {
                if store.state.frozen.is_some() {
                    published.get_or_insert(calls + 1);
                    freezes += 1;
                    let after = volume.counts.get();
                    let flushes = 2 + u64::from(flush_old);
                    assert_eq!(after.total() - before.total(), 7 + flushes);
                    assert_eq!(after.flushes - before.flushes, flushes);
                    assert_eq!(
                        after.written_bytes - before.written_bytes,
                        format::UNIT + manifest::MAX_BYTES as u64
                    );
                    if freezes == 1 {
                        println!(
                            "freeze call: {} file calls, {flushes} flushes, {:?}",
                            7 + flushes,
                            call.elapsed()
                        );
                    }
                } else if published.is_some() {
                    return Err(STALLED_FREEZE);
                } else {
                    calls += 1;
                }
            }
        }
        if store.state.runs[0] != Some(run) {
            run = store.state.runs[0].unwrap();
            rewrites += 1;
        }
        if (strict_every != 1 && rewrites > 0)
            || (busy != 0 && published != Some(1))
            || commit == attempts
        {
            println!(
                "interleaved freeze: {rows} rows, width {width}, strict every {strict_every}, one call per {cadence} commits | due {due:?}, published {published:?}, peak {peak} B, first busy {first_busy:?}, {busy} busy, {commit} attempts, run {run_bytes} B, {freezes} freezes, {rewrites} rewrites | {:?}",
                start.elapsed()
            );
            return if published != Some(1) {
                println!("{STALLED_FREEZE}");
                Err(STALLED_FREEZE)
            } else if rewrites == 0 {
                Err("the replacement run did not publish within the attempt budget")
            } else {
                assert_eq!(store.get(&key(0, 40)), Ok(Some(vec![42; 300])));
                Ok(())
            };
        }
    }
    unreachable!("the last attempt reports the schedule");
}

fn interleaved_freezes(rows: u32) {
    let mut failures = Vec::new();
    for (width, strict_every) in [(1, 1), (1, 0), (100, 20)] {
        for cadence in [1, 2] {
            if let Err(reason) =
                interleaved_freeze(rows, width, strict_every, cadence, Defect::None)
            {
                failures.push((width, strict_every, cadence, reason));
            }
        }
    }
    assert!(failures.is_empty(), "{rows} rows: {failures:?}");
}

#[test]
#[ignore = "hourly: interleaved freezes through 64,000 rows"]
fn freezes_between_arriving_commits() {
    for rows in [1_000, 64_000] {
        interleaved_freezes(rows);
    }
}

#[test]
#[ignore = "interleaved freezes at 512,000 retained rows"]
fn hourly_freezes_between_arriving_commits() {
    interleaved_freezes(512_000);
}

#[test]
fn seeded_arriving_commits_stall_a_split_freeze() {
    assert_eq!(
        interleaved_freeze(1_000, 1, 1, 1, Defect::StallFreeze),
        Err(STALLED_FREEZE)
    );
}

#[test]
#[ignore = "hourly: the seeded stalled freeze at 64,000 rows"]
fn hourly_seeded_arriving_commits_stall_a_split_freeze() {
    assert_eq!(
        interleaved_freeze(64_000, 1, 1, 1, Defect::StallFreeze),
        Err(STALLED_FREEZE)
    );
}

fn disk_reading(volume: &Volume, rows: u32, key_len: usize, value_len: usize) {
    let disk = volume.bytes.borrow().values().map(Vec::len).sum::<usize>();
    let live = rows as usize * (key_len + value_len);
    println!(
        "settled: {disk} B on disk / {live} B live = {:.3}",
        disk as f64 / live as f64
    );
}

fn grouped_churn(rows: u32) {
    let (mut store, volume) = settled_run(rows, 40, 300);
    let mut cycles = 0;
    let mut padding = 0;
    volume.counts.set(Calls::default());
    let start = Instant::now();
    for (i, first) in (0..rows).step_by(100).enumerate() {
        let batch = Batch::new(
            (first..rows.min(first + 100)).map(|row| Operation::Put(key(row, 40), vec![42; 300])),
        )
        .unwrap();
        let durability = if i % 20 == 19 {
            Durability::Strict
        } else {
            Durability::Relaxed
        };
        let before = volume.counts.get().written_bytes;
        let end = store.log.end;
        store.commit(&batch, durability).unwrap();
        padding += store.log.end - end - (volume.counts.get().written_bytes - before);
        let prior = store.state.runs[0];
        settle(&mut store, &volume);
        cycles += u32::from(store.state.runs[0] != prior);
    }
    let writes = volume.counts.get().written_bytes;
    let live = u64::from(rows) * 340;
    assert!(writes + padding <= 16 * live);
    println!("grouped churn: {rows} rows | writes {writes} B ({:.3} B/B), {padding} B padding, {cycles} cycles | {:?}", writes as f64 / live as f64, start.elapsed());
    disk_reading(&volume, rows, 40, 300);
}

const RUN_FLUSH_LIMIT: u64 = 1 << 20;
const FLUSH_COVERAGE: &str = "one maintenance call flushed more than 1 MiB of run writes";

#[derive(Debug, Default)]
struct PhaseWork {
    calls: u64,
    peak_calls: u64,
    peak_write: u64,
    peak_flush: u64,
    peak_time: std::time::Duration,
}

fn rewrite_flush_law(rows: u32, defect: Defect) -> Result<(), &'static str> {
    let (mut store, volume) = settled_run(rows, 40, 300);
    let old = store.state.runs[0].unwrap();
    let trace = Rc::new(RefCell::new(FlushTrace::default()));
    store.files.get_mut().flush_trace = Some(trace.clone());
    store.options.freeze_bytes = 1;
    store.options.level_bytes = u64::MAX;
    store.defect = defect;
    let batch =
        Batch::new((0..100).map(|row| Operation::Put(key(row, 40), vec![42; 300]))).unwrap();
    store.commit(&batch, Durability::Relaxed).unwrap();
    // The flush of a full list, which takes the newest run with it: a rewrite of every
    // row, so that a run is written that is longer than one flush may cover.
    assert!(store.choose_job(super::Chosen::Flush(1)));
    let mut phases = BTreeMap::<_, PhaseWork>::new();
    let mut run_flushes = 0;
    let mut run_covered = 0;
    let mut peak_run_flush = 0;
    let before_rewrite = volume.counts.get();
    for _ in 0..30_000 {
        volume.serve(&store);
        let run_file = store.rewrite.as_ref().map(|run| run.file);
        let phase = if store.retired.is_some() {
            "reclaim"
        } else if let Some(run) = &store.rewrite {
            if run.ready().is_some() {
                "publish"
            } else {
                "rewrite"
            }
        } else {
            "freeze"
        };
        let before = volume.counts.get();
        let start = Instant::now();
        let more = store.maintain().unwrap();
        let elapsed = start.elapsed();
        let after = volume.counts.get();
        let calls = after.total() - before.total();
        let written = after.written_bytes - before.written_bytes;
        let flushes = after.flushes - before.flushes;
        let flushed = std::mem::take(&mut trace.borrow_mut().flushed);
        assert_eq!(flushes, flushed.len() as u64);
        assert!(flushes <= if phase == "freeze" { 3 } else { 1 });
        assert!(calls <= 43 && written <= 32 * 1024);
        let work = phases.entry(phase).or_default();
        work.calls += calls;
        work.peak_calls = work.peak_calls.max(calls);
        work.peak_time = work.peak_time.max(elapsed);
        work.peak_write = work.peak_write.max(written);
        for (file, covered) in flushed {
            work.peak_flush = work.peak_flush.max(covered);
            if Some(file) == run_file {
                peak_run_flush = peak_run_flush.max(covered);
                run_flushes += 1;
                run_covered += covered;
            }
        }
        if !more {
            break;
        }
    }
    let file = store.state.runs[0].unwrap();
    assert_ne!(old.number, file.number);
    assert!(!store.owes_work());
    assert_eq!(run_covered, file.length);
    let after_rewrite = volume.counts.get();
    assert_eq!(store.get(&key(99, 40)).unwrap(), Some(vec![42; 300]));
    println!("flush law: {rows} rows, {run_covered} B run, {run_flushes} run flushes, peak {peak_run_flush} B per run flush, {} file calls, phases {phases:?}",
        phases.values().map(|work| work.calls).sum::<u64>());
    assert_eq!(
        after_rewrite.total() - before_rewrite.total(),
        phases.values().map(|work| work.calls).sum::<u64>()
    );
    if peak_run_flush > RUN_FLUSH_LIMIT {
        return Err(FLUSH_COVERAGE);
    }
    assert_eq!(run_flushes, file.length.div_ceil(RUN_FLUSH_LIMIT));
    Ok(())
}

#[test]
fn rewrite_flush_coverage() {
    rewrite_flush_law(8_000, Defect::None).unwrap();
}

#[test]
#[ignore = "file-call census on a 22 MB and a 217 MB rewrite"]
fn hourly_rewrite_flush_coverage() {
    for rows in [64_000, 617_000] {
        rewrite_flush_law(rows, Defect::None).unwrap();
    }
}

#[test]
fn seeded_run_flushes_only_at_publication() {
    assert_eq!(
        rewrite_flush_law(8_000, Defect::FlushRunAtEnd),
        Err(FLUSH_COVERAGE)
    );
}

#[test]
#[ignore = "hourly: the seeded flush at publication on a 22 MB rewrite"]
fn hourly_seeded_run_flushes_only_at_publication() {
    assert_eq!(
        rewrite_flush_law(64_000, Defect::FlushRunAtEnd),
        Err(FLUSH_COVERAGE)
    );
}
