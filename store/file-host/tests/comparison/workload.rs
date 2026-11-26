use super::{collection, vfs, FileIo};
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Store, StoreDirectory};
use exact_store_file_host::{Directory, Handle};
use exact_store_sqlite::SqliteDirectory;
use std::{
    fs,
    hint::black_box,
    os::unix::fs::MetadataExt,
    path::Path,
    process::{self, Command},
    time::Instant,
};

#[derive(Clone, Copy)]
pub(super) struct Reading<'a> {
    pub backend: &'a str,
    pub shape: &'a str,
    run: usize,
    json: bool,
    collection_evicted: bool,
}

impl Reading<'_> {
    pub fn row(self, phase: &str, start: Instant, io: FileIo, a: u64, b: u64) {
        let ms = super::milliseconds(start);
        if self.json {
            let phase = if phase == "cold-50" && !self.collection_evicted {
                "open-50-unverified-cache"
            } else {
                phase
            };
            self.samples(phase, &[super::nanos(start)], io, a, b);
            return;
        }
        #[cfg(feature = "profile-reads")]
        if self.backend == "files" && matches!(phase, "gets" | "gathers" | "forward" | "reverse") {
            let reading = exact_store_web::observe::finish();
            println!(
                "PROFILE,{},{phase},{},{},{:?},{:?}",
                self.shape, reading.runs, reading.merged_runs, reading.nanos, reading.spans
            );
        }
        println!(
            "ROW,{},{},{},{phase},{ms:.6},{},{},{},{},{},{a},{b}",
            self.backend,
            self.shape,
            self.run,
            io.read_calls,
            io.read_bytes,
            io.write_calls,
            io.write_bytes,
            io.sync_calls
        );
    }
}

#[derive(Clone, Copy)]
struct Shape {
    rows: u32,
    mixed: bool,
}

impl Shape {
    fn chunk(self) -> usize {
        if self.mixed {
            350
        } else {
            1_000
        }
    }

    fn payload(self) -> u64 {
        if self.mixed {
            let rows = u64::from(self.rows);
            rows.div_ceil(2) * 104 + (rows / 2) * (16 * 1024 + 4)
        } else {
            204 * u64::from(self.rows)
        }
    }
}

fn shape(label: &str) -> Shape {
    match label {
        "mixed" => Shape {
            rows: 24_000,
            mixed: true,
        },
        label if label.starts_with("mixed-") => Shape {
            rows: label["mixed-".len()..].parse().unwrap(),
            mixed: true,
        },
        _ => Shape {
            rows: label.parse().unwrap(),
            mixed: false,
        },
    }
}

fn value(shape: Shape, id: u32) -> Vec<u8> {
    let len = match (shape.mixed, id % 2) {
        (false, _) => 200,
        (true, 0) => 100,
        (true, _) => 16 * 1024,
    };
    vec![(id % 251) as u8; len]
}

fn put(shape: Shape, id: u32) -> Operation {
    Operation::Put(id.to_be_bytes().into(), value(shape, id))
}

fn change(shape: Shape, id: u32, revision: u32) -> Operation {
    let mut bytes = value(shape, id);
    let tail = bytes.len() - 4;
    bytes[tail..].copy_from_slice(&revision.to_be_bytes());
    Operation::Put(id.to_be_bytes().into(), bytes)
}

pub(super) fn durability(i: usize) -> Durability {
    if (i + 1).is_multiple_of(10) {
        Durability::Strict
    } else {
        Durability::Relaxed
    }
}

fn drain(store: &mut impl Store) {
    for _ in 0..1_000_000 {
        if !store.maintain().unwrap() {
            return;
        }
    }
    panic!("maintenance did not settle");
}

pub(super) fn commit_timed(
    backend: &str,
    store: &mut impl Store,
    batch: &Batch,
    mode: Durability,
) -> std::time::Duration {
    let start = Instant::now();
    match store.commit(batch, mode) {
        Err(exact_store_api::Refusal::Busy) if backend == "sqlite" => {
            let refused = start.elapsed();
            drain(store);
            let retry = Instant::now();
            store.commit(batch, mode).unwrap();
            refused + retry.elapsed()
        }
        result => {
            result.unwrap();
            start.elapsed()
        }
    }
}

pub(super) fn disk(path: &Path) -> (u64, u64) {
    fs::read_dir(path)
        .unwrap()
        .map(|item| item.unwrap().metadata().unwrap())
        .fold((0, 0), |(allocated, apparent), file| {
            (allocated + 512 * file.blocks(), apparent + file.len())
        })
}

pub(super) fn resident() -> (u64, u64) {
    let pid = process::id().to_string();
    let rss = Command::new("ps")
        .args(["-p", &pid, "-o", "rss="])
        .output()
        .unwrap();
    assert!(rss.status.success());
    let rss: u64 = String::from_utf8(rss.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    #[cfg(target_os = "macos")]
    let threads = {
        let found = Command::new("ps")
            .args(["-M", "-p", &pid, "-o", "pid="])
            .output()
            .unwrap();
        assert!(found.status.success());
        String::from_utf8(found.stdout)
            .unwrap()
            .lines()
            .skip(1)
            .count() as u64
    };
    #[cfg(not(target_os = "macos"))]
    let threads = fs::read_dir("/proc/self/task").unwrap().count() as u64;
    (rss * 1024, threads)
}

fn memory(reading: Reading<'_>, label: &str) {
    let (rss, threads) = resident();
    reading.row(label, Instant::now(), FileIo::default(), rss, threads);
}

fn cold<S: Store>(reading: Reading<'_>, open: impl FnOnce() -> S, take: impl FnOnce(&S) -> FileIo) {
    let start = Instant::now();
    let store = open();
    let opened = start.elapsed();
    memory(reading, "rss-open");
    let start = Instant::now();
    let id = shape(reading.shape).rows / 2;
    assert_eq!(
        store.get(&id.to_be_bytes()).unwrap(),
        Some(value(shape(reading.shape), id))
    );
    let elapsed = opened + start.elapsed();
    elapsed_sum(reading, "open-first", elapsed, take(&store), 0);
}

fn fill<S: Store>(reading: Reading<'_>, store: &mut S, take: impl FnOnce(&S) -> FileIo) {
    let shape = shape(reading.shape);
    let chunk = shape.chunk();
    let start = Instant::now();
    for (i, at) in (0..shape.rows).step_by(chunk).enumerate() {
        let edits =
            Batch::new((at..shape.rows.min(at + chunk as u32)).map(|id| put(shape, id))).unwrap();
        commit_timed(reading.backend, store, &edits, durability(i));
    }
    commit_timed(
        reading.backend,
        store,
        &Batch::default(),
        Durability::Strict,
    );
    drain(store);
    reading.row(
        "fill",
        start,
        take(store),
        shape.payload(),
        shape.rows as u64,
    );
    if !reading.json {
        memory(reading, "rss-fill");
    }
}

#[cfg(feature = "profile-reads")]
fn count_io(total: &mut FileIo, io: FileIo) {
    total.read_calls += io.read_calls;
    total.read_bytes += io.read_bytes;
    total.write_calls += io.write_calls;
    total.write_bytes += io.write_bytes;
    total.sync_calls += io.sync_calls;
}

#[cfg(feature = "profile-reads")]
fn probe_maintenance<S: Store>(
    reading: Reading<'_>,
    mut store: S,
    meter: impl Fn(&S) -> FileIo,
    path: &Path,
) {
    use std::time::Duration;

    let shape = shape(reading.shape);
    let chunk = shape.chunk();
    let interval = Duration::from_millis(500);
    let mut edits = Vec::new();
    let mut slices = Vec::new();
    let mut peak = disk(path).0;
    let mut fill_io = FileIo::default();
    let mut slice_io = FileIo::default();
    let mut edit_io = FileIo::default();
    let mut maintain = |store: &mut S| {
        let start = Instant::now();
        let more = store.maintain().unwrap();
        slices.push(super::nanos(start));
        count_io(&mut slice_io, meter(store));
        more
    };
    let mut publish_edits = |store: &mut S, edits: &mut Vec<u64>, next_edit: &mut Instant| {
        let mut peak = 0;
        while *next_edit <= Instant::now() {
            let edit = change(shape, 0, edits.len() as u32 + 1);
            store
                .commit(&Batch::new([edit]).unwrap(), Durability::Strict)
                .unwrap();
            edits.push(super::nanos(*next_edit));
            count_io(&mut edit_io, meter(store));
            *next_edit += interval;
            peak = peak.max(disk(path).0);
        }
        peak
    };

    meter(&store);
    let start = Instant::now();
    let mut next_edit = start;
    for (i, at) in (0..shape.rows).step_by(chunk).enumerate() {
        let end = shape.rows.min(at + chunk as u32);
        let batch = Batch::new((at..end).map(|index| {
            let id = ((u64::from(index) * 7_919) % u64::from(shape.rows)) as u32;
            put(shape, id)
        }))
        .unwrap();
        store.commit(&batch, durability(i)).unwrap();
        count_io(&mut fill_io, meter(&store));
        peak = peak.max(disk(path).0);
        if i == 0 {
            // The first chunk creates the row. Offer edits from this point
            // and count time behind an in-flight fill batch or slice.
            next_edit = Instant::now();
        }
        peak = peak.max(publish_edits(&mut store, &mut edits, &mut next_edit));
        maintain(&mut store);
        peak = peak.max(disk(path).0);
        peak = peak.max(publish_edits(&mut store, &mut edits, &mut next_edit));
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    count_io(&mut fill_io, meter(&store));
    peak = peak.max(disk(path).0);
    let rest = Instant::now();
    while maintain(&mut store) {
        peak = peak.max(disk(path).0);
        assert!(
            rest.elapsed() < Duration::from_secs(120),
            "maintenance did not settle"
        );
    }
    let rest_ns = super::nanos(rest);
    let settled = disk(path).0;
    peak = peak.max(settled);
    let edit_bytes = if shape.mixed { 104 } else { 204 };
    let input = shape.payload() + edits.len() as u64 * edit_bytes;
    count_io(&mut fill_io, slice_io);
    count_io(&mut fill_io, edit_io);
    reading.row("scattered-fill", start, fill_io, input, shape.rows.into());
    reading.samples("fill-strict-edits", &edits, edit_io, 0, 0);
    reading.samples("fill-maintenance", &slices, slice_io, 0, 0);
    reading.samples("fill-rest", &[rest_ns], FileIo::default(), peak, settled);
    let found = store.get(&0_u32.to_be_bytes()).unwrap().unwrap();
    assert_eq!(
        &found[found.len() - 4..],
        &(edits.len() as u32).to_be_bytes()
    );
}

fn start_read(_reading: Reading<'_>, take: impl Fn() -> FileIo) -> Instant {
    take();
    #[cfg(feature = "profile-reads")]
    if _reading.backend == "files" {
        exact_store_web::observe::start();
    }
    Instant::now()
}

const READS: [(&str, u32, usize); 7] = [
    ("gets", 10_000, 1),
    ("gathers", 100, 64),
    ("forward", 100, 1_000),
    ("reverse", 100, 1_000),
    ("reverse-one", 100, 1),
    ("first-50", 1, 50),
    ("absent", 10_000, 1),
];

#[cfg(feature = "profile-reads")]
const SHORT_READS: [(&str, u32, usize); 2] =
    [("short-forward", 100, 16), ("short-reverse", 100, 16)];

fn query(store: &impl Store, shape: Shape, phase: &str, n: u32, limit: usize) {
    let id = |n: u32| n.wrapping_mul(2_654_435_761) % shape.rows;
    match phase {
        "gets" => {
            let key = id(n);
            let found = store.get(&key.to_be_bytes()).unwrap().unwrap();
            assert_eq!(found[0], (key % 251) as u8);
            black_box(found);
        }
        "absent" => assert!(store
            .get(&(shape.rows + id(n)).to_be_bytes())
            .unwrap()
            .is_none()),
        "gathers" => {
            let keys: Vec<_> = (0..limit as u32)
                .map(|i| id(n * limit as u32 + i).to_be_bytes())
                .collect();
            let keys: Vec<_> = keys.iter().map(|key| key.as_slice()).collect();
            let found = store.get_many(&keys).unwrap();
            assert_eq!(found.len(), limit);
            assert!(found.iter().all(Option::is_some));
            black_box(found);
        }
        "forward" | "reverse" | "reverse-one" | "first-50" | "short-forward" | "short-reverse" => {
            let first = id(n).min(shape.rows - 1_000);
            let last = first + 999;
            let reverse = matches!(phase, "reverse" | "reverse-one" | "short-reverse");
            let mut rows = 0;
            store
                .range(
                    Range {
                        lo: Bound::Included(&first.to_be_bytes()),
                        hi: Bound::Included(&last.to_be_bytes()),
                        limit,
                        reverse,
                    },
                    &mut |key, bytes| {
                        let expected = if reverse { last - rows } else { first + rows };
                        assert_eq!(key, expected.to_be_bytes());
                        assert_eq!(bytes[0], (expected % 251) as u8);
                        black_box(bytes);
                        rows += 1;
                        true
                    },
                )
                .unwrap();
            assert_eq!(rows as usize, limit);
        }
        _ => unreachable!("unknown read phase: {phase}"),
    }
}

#[cfg(feature = "profile-reads")]
fn probe_read<S: Store>(
    reading: Reading<'_>,
    state: &str,
    store: &S,
    take: impl Fn(&S) -> FileIo,
    (phase, count, limit): (&str, u32, usize),
    opened: Option<Instant>,
) {
    let shape = shape(reading.shape);
    let query = |n| query(store, shape, phase, n, limit);
    if state == "settled" {
        (0..count).for_each(query);
    }
    if opened.is_none() {
        take(store);
    }
    let times: Vec<_> = (0..count)
        .map(|n| {
            let start = opened.unwrap_or_else(Instant::now);
            query(n);
            super::nanos(start)
        })
        .collect();
    let io = take(store);
    let phase = format!("{state}-{phase}");
    let runs = if reading.backend == "files" {
        exact_store_web::observe::start();
        (0..count).for_each(query);
        let profile = exact_store_web::observe::finish();
        let Reading { shape, run, .. } = reading;
        println!(
            r#"{{"kind":"read-profile","shape":"{shape}","session":{run},"phase":"{phase}","ns":{:?},"spans":{:?}}}"#,
            profile.nanos, profile.spans
        );
        profile.runs
    } else {
        0
    };
    reading.samples(&phase, &times, io, runs, limit as u64);
}

fn reads(reading: Reading<'_>, store: &impl Store, take: impl Fn() -> FileIo) {
    for (phase, count, limit) in READS.into_iter().take(4) {
        let start = start_read(reading, &take);
        let shape = shape(reading.shape);
        for n in 0..count {
            query(store, shape, phase, n, limit);
        }
        reading.row(phase, start, take(), count as u64 * limit as u64, 0);
    }
}

fn elapsed_sum(
    reading: Reading<'_>,
    name: &str,
    elapsed: std::time::Duration,
    take: FileIo,
    count: u64,
) {
    reading.row(name, Instant::now() - elapsed, take, count, 0);
}

fn writes<S: Store>(reading: Reading<'_>, store: &mut S, take: impl Fn(&S) -> FileIo, path: &Path) {
    let shape = shape(reading.shape);
    for (phase, mode, width, n, first) in [
        ("strict", Durability::Strict, 1, 200, 0),
        ("relaxed", Durability::Relaxed, 1, 2_000, 10_000),
        ("strict-100", Durability::Strict, 100, 100, 0),
    ] {
        if width > 1 && !reading.json {
            break;
        }
        take(store);
        let times: Vec<_> = (0..n)
            .map(|n| {
                let batch =
                    Batch::new((0..width).map(|i| {
                        change(shape, ((n * width + i) * 7_919) % shape.rows, first + n + 1)
                    }))
                    .unwrap();
                commit_timed(reading.backend, store, &batch, mode).as_nanos() as u64
            })
            .collect();
        if reading.json {
            reading.samples(phase, &times, take(store), width.into(), 0);
        } else {
            let elapsed = std::time::Duration::from_nanos(times.into_iter().sum());
            elapsed_sum(reading, phase, elapsed, take(store), n as u64);
            commit_timed(
                reading.backend,
                store,
                &Batch::default(),
                Durability::Strict,
            );
            drain(store);
        }
    }
    if reading.json {
        return;
    }

    let step = if shape.mixed { 2 } else { 1 };
    let edits = Batch::new((0..1_000).map(|id| change(shape, id * step, 20_001))).unwrap();
    take(store);
    let start = Instant::now();
    store.commit(&edits, Durability::Strict).unwrap();
    reading.row("put-1000", start, take(store), 1_000, 0);
    drain(store);
    take(store);
    let start = Instant::now();
    for first in (0..shape.rows).step_by(2_000) {
        let edits = Batch::new(
            (first..(first + 2_000).min(shape.rows))
                .filter(|id| id % 4 < 2)
                .map(|id| Operation::Delete(id.to_be_bytes().into())),
        )
        .unwrap();
        commit_timed(reading.backend, store, &edits, Durability::Relaxed);
    }
    commit_timed(
        reading.backend,
        store,
        &Batch::default(),
        Durability::Strict,
    );
    let (allocated, apparent) = disk(path);
    reading.row(
        "delete-before-maintain",
        start,
        take(store),
        allocated,
        apparent,
    );
    let start = Instant::now();
    drain(store);
    let (allocated, apparent) = disk(path);
    reading.row(
        "delete-after-maintain",
        start,
        take(store),
        allocated,
        apparent,
    );
    assert_eq!(store.get(&0_u32.to_be_bytes()).unwrap(), None);
    assert_eq!(store.get(&2_u32.to_be_bytes()).unwrap().unwrap()[0], 2);
    if reading.backend == "sqlite" {
        let start = Instant::now();
        let db = rusqlite::Connection::open(path.join("store.sqlite")).unwrap();
        let (busy, _, _): (u32, u32, u32) = db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap();
        assert_eq!(busy, 0);
        drop(db);
        let (allocated, apparent) = disk(path);
        reading.row(
            "delete-after-truncate",
            start,
            take(store),
            allocated,
            apparent,
        );
    }
}

fn byte_work<S: Store>(
    reading: Reading<'_>,
    open: impl Fn(&Path) -> S,
    meter: impl Fn(&S) -> FileIo + Copy,
    path: &Path,
) {
    let mut store = open(path);
    meter(&store);
    if reading.shape == "collections" {
        collection::prepare(store);
        #[cfg(feature = "profile-reads")]
        let snapshot = reading
            .json
            .then(|| super::cache::snapshot(path, "collection first 50"))
            .flatten();
        #[cfg(feature = "profile-reads")]
        let reading = Reading {
            collection_evicted: snapshot.is_some(),
            ..reading
        };
        #[cfg(feature = "profile-reads")]
        let path = snapshot.as_ref().map_or(path, tempfile::TempDir::path);
        collection::run(
            reading,
            || {
                let store = open(path);
                meter(&store);
                store
            },
            meter,
        );
        return;
    }
    fill(reading, &mut store, meter);
    #[cfg(feature = "profile-reads")]
    if reading.json {
        let (allocated, apparent) = disk(path);
        reading.samples("disk-rest", &[], FileIo::default(), allocated, apparent);
        for leg in READS.into_iter().chain(SHORT_READS) {
            probe_read(reading, "settled", &store, meter, leg, None);
        }
        let profile =
            reading.backend == "files" && std::env::var_os("EXACT_STORE_WRITE_PROFILE").is_some();
        if profile {
            exact_store_web::observe::write::start(|_, _| {});
        }
        writes(reading, &mut store, meter, path);
        if profile {
            exact_store_web::observe::write::driver("reads");
        }
        for leg in READS.into_iter().chain(SHORT_READS) {
            probe_read(reading, "written", &store, meter, leg, None);
        }
        // The preceding query's second pass counts consulted runs. Its file calls
        // belong to that query. The empty strict barrier belongs to the drain.
        meter(&store);
        if profile {
            exact_store_web::observe::write::driver("rest");
        }
        let start = Instant::now();
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        drain(&mut store);
        let io = meter(&store);
        reading.row("edit-rest", start, io, 0, 0);
        if profile {
            super::write::finish_profile(io, Some("rest"));
        }
        drop(store);
        for leg @ (phase, _, _) in READS.into_iter().chain(SHORT_READS) {
            let Some(snapshot) = super::cache::snapshot(path, phase) else {
                let unverified = format!("cold-unverified-{phase}");
                reading.samples(&unverified, &[], FileIo::default(), 0, 0);
                continue;
            };
            let start = Instant::now();
            let store = open(snapshot.path());
            probe_read(
                reading,
                "cold-start",
                &store,
                meter,
                leg,
                (phase == "first-50").then_some(start),
            );
        }
        return;
    }
    // The measured fresh process opens only after this writer closes.
    drop(store);
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "open",
            reading.backend,
            reading.shape,
            &reading.run.to_string(),
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    print!("{}", String::from_utf8(output.stdout).unwrap());
    let (allocated, apparent) = disk(path);
    reading.row(
        "disk-fill",
        Instant::now(),
        FileIo::default(),
        allocated,
        apparent,
    );
    let mut store = open(path);
    reads(reading, &store, || meter(&store));
    memory(reading, "rss-reads");
    writes(reading, &mut store, meter, path);
}

pub(super) fn child(exe: &Path, mode: &str, backend: &str, shape: &str, run: usize, path: &Path) {
    let status = Command::new(exe)
        .args([mode, backend, shape, &run.to_string()])
        .arg(path)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "{backend} {shape} {mode} run {run}: {status}"
    );
}

fn copy_store(source: &Path, destination: &Path) {
    fs::create_dir(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), destination.join(entry.file_name())).unwrap();
    }
}

fn drive<S: Store>(
    mode: &str,
    reading: Reading<'_>,
    path: &Path,
    open: impl Fn(&Path) -> S,
    take: impl Fn(&S) -> FileIo + Copy,
) {
    match mode {
        "open" => cold(reading, || open(path), take),
        "byte" => byte_work(reading, open, take, path),
        #[cfg(feature = "profile-reads")]
        "probe" => byte_work(reading, open, take, path),
        #[cfg(feature = "profile-reads")]
        "probe-maintenance" => probe_maintenance(reading, open(path), take, path),
        "fill" => fill(reading, &mut open(path), take),
        mode if mode.starts_with("write-") => {
            let run = || {
                super::write::run(
                    reading.backend,
                    mode,
                    reading.shape,
                    path,
                    || open(path),
                    take,
                )
            };
            #[cfg(feature = "profile-reads")]
            if std::env::var_os("EXACT_STORE_WRITE_MEMORY").is_some() {
                let ((), count, _) = super::allocations::measured(1, run);
                println!("ALLOC,{},{},{}", count.calls, count.bytes, count.peak);
                return;
            }
            run();
        }
        "read" => {
            let store = open(path);
            reads(reading, &store, || take(&store));
            memory(reading, "rss-reads");
        }
        "collection" => collection::run(reading, || open(path), take),
        "collection-fill" => collection::prepare(open(path)),
        _ => panic!("unknown comparison phase {mode}"),
    }
}

pub(super) fn dispatch(mode: &str, backend: &str, shape: &str, run: usize, path: &Path) {
    let reading = Reading {
        backend,
        shape,
        run,
        json: matches!(mode, "probe" | "probe-maintenance"),
        collection_evicted: false,
    };
    if backend == "files" {
        let directory = Directory::default();
        drive(
            mode,
            reading,
            path,
            |path| directory.open(path, 1).unwrap(),
            Handle::take_io,
        );
    } else {
        assert_eq!(backend, "sqlite");
        let vfs = vfs::Meter::new();
        drive(
            mode,
            reading,
            path,
            |path| SqliteDirectory::open_exclusive(path, 1).unwrap(),
            |_| vfs.take(),
        );
    }
}

pub fn run() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "read-law" => super::ratios::run(),
        [mode, backend, shape, run, path] if mode != "compare" =>
            dispatch(mode, backend, shape, run.parse().unwrap(), Path::new(path)),
        [command, runs, shapes @ ..] if command == "compare" => {
            let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
            let root = tempfile::tempdir_in(target).unwrap();
            let exe = std::env::current_exe().unwrap();
            let runs: usize = runs.parse().unwrap();
            assert!(
                runs > 0 && !shapes.is_empty(),
                "compare needs a run count and a workload"
            );
            for run in 0..runs {
                let order = if run % 2 == 0 {
                    ["files", "sqlite"]
                } else {
                    ["sqlite", "files"]
                };
                for label in shapes {
                    for backend in order {
                        let path = root.path().join(format!("{backend}-{label}-{run}"));
                        if label == "collections" {
                            let base = root.path().join(format!("base-{backend}"));
                            if !base.exists() {
                                child(&exe, "collection-fill", backend, label, run, &base);
                            }
                            copy_store(&base, &path);
                            child(&exe, "collection", backend, label, run, &path);
                        } else {
                            child(&exe, "byte", backend, label, run, &path);
                        }
                        fs::remove_dir_all(path).unwrap();
                    }
                }
            }
        }
        options
            if options
                .iter()
                .all(|arg| arg == "--nocapture" || arg.starts_with("--test-threads=")) => {}
        _ => panic!("usage: compare <runs> <1000|64000|512000|mixed|mixed-64000|collections>... or read-law"),
    }
}

impl Reading<'_> {
    fn samples(self, phase: &str, times: &[u64], io: FileIo, a: u64, b: u64) {
        let (backend, shape, run) = (self.backend, self.shape, self.run);
        let io = [
            io.read_calls,
            io.read_bytes,
            io.write_calls,
            io.write_bytes,
            io.sync_calls,
        ];
        println!(
            r#"{{"kind":"store","backend":"{backend}","shape":"{shape}","session":{run},"phase":"{phase}","ns":{times:?},"io":{io:?},"a":{a},"b":{b}}}"#
        );
    }
}
