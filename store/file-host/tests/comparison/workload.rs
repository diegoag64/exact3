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
}

impl Reading<'_> {
    pub fn row(self, phase: &str, start: Instant, io: FileIo, a: u64, b: u64) {
        let ms = super::milliseconds(start);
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

fn shape(label: &str) -> Shape {
    match label {
        "mixed" | "mixed-64000" => Shape {
            rows: if label == "mixed" { 24_000 } else { 64_000 },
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

fn durability(i: usize) -> Durability {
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

fn disk(path: &Path) -> (u64, u64) {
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
    let chunk = if shape.mixed { 350 } else { 1_000 };
    let start = Instant::now();
    for (i, at) in (0..shape.rows).step_by(chunk).enumerate() {
        let edits =
            Batch::new((at..shape.rows.min(at + chunk as u32)).map(|id| put(shape, id))).unwrap();
        store.commit(&edits, durability(i)).unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    drain(store);
    let payload = if shape.mixed {
        u64::from(shape.rows / 2) * (100 + 16 * 1024 + 8)
    } else {
        204 * u64::from(shape.rows)
    };
    reading.row("fill", start, take(store), payload, shape.rows as u64);
    memory(reading, "rss-fill");
}

fn start_read(_reading: Reading<'_>, take: impl Fn() -> FileIo) -> Instant {
    take();
    #[cfg(feature = "profile-reads")]
    if _reading.backend == "files" {
        exact_store_web::observe::start();
    }
    Instant::now()
}

fn reads(reading: Reading<'_>, store: &impl Store, take: impl Fn() -> FileIo) {
    let shape = shape(reading.shape);
    let id = |n: u32| n.wrapping_mul(2_654_435_761) % shape.rows;
    let start = start_read(reading, &take);
    for key in (0..10_000).map(id) {
        let found = store.get(&key.to_be_bytes()).unwrap().unwrap();
        assert_eq!(found[0], (key % 251) as u8);
        black_box(found);
    }
    reading.row("gets", start, take(), 10_000, 0);
    let start = start_read(reading, &take);
    for set in 0..100 {
        let keys: Vec<_> = (0..64).map(|i| id(set * 64 + i).to_be_bytes()).collect();
        let keys: Vec<_> = keys.iter().map(|key| key.as_slice()).collect();
        let found = store.get_many(&keys).unwrap();
        assert_eq!(found.len(), 64);
        assert!(found.iter().all(Option::is_some));
        black_box(found);
    }
    reading.row("gathers", start, take(), 6_400, 0);
    for reverse in [false, true] {
        let start = start_read(reading, &take);
        for n in 0..100 {
            let first = id(n).min(shape.rows - 1_000);
            let last = first + 999;
            let mut rows = 0;
            store
                .range(
                    Range {
                        lo: Bound::Included(&first.to_be_bytes()),
                        hi: Bound::Included(&last.to_be_bytes()),
                        limit: 1_000,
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
            assert_eq!(rows, 1_000);
        }
        reading.row(
            if reverse { "reverse" } else { "forward" },
            start,
            take(),
            100_000,
            0,
        );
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
    for (phase, mode, n, revision) in [
        ("strict", Durability::Strict, 200, 1),
        ("relaxed", Durability::Relaxed, 2_000, 10_001),
    ] {
        take(store);
        let mut elapsed = std::time::Duration::ZERO;
        for i in 0..n {
            let edits =
                Batch::new([change(shape, (i * 7_919) % shape.rows, revision + i)]).unwrap();
            let start = Instant::now();
            store.commit(&edits, mode).unwrap();
            elapsed += start.elapsed();
        }
        elapsed_sum(reading, phase, elapsed, take(store), n as u64);
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        drain(store);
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
        store.commit(&edits, Durability::Relaxed).unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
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
    open: impl Fn() -> S,
    meter: impl Fn(&S) -> FileIo + Copy,
    path: &Path,
) {
    let mut store = open();
    meter(&store);
    // The measured fresh process opens only after this writer closes.
    fill(reading, &mut store, meter);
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
    let mut store = open();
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

pub fn run() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "read-law" => super::ratios::run(),
        [mode, backend, shape, run, path] if mode != "compare" => {
            let reading = Reading {
                backend,
                shape,
                run: run.parse().unwrap(),
            };
            let path = Path::new(path);
            let file_directory = Directory::default();
            if backend == "files" {
                let open = || file_directory.open(path, 1).unwrap();
                match mode.as_str() {
                    "open" => cold(reading, open, Handle::take_io),
                    "byte" => byte_work(reading, open, Handle::take_io, path),
                    "fill" => fill(reading, &mut open(), Handle::take_io),
                    "read" => {
                        let store = open();
                        reads(reading, &store, || store.take_io());
                        memory(reading, "rss-reads");
                    }
                    "collection" => collection::run(reading, open, Handle::take_io),
                    "collection-fill" => collection::prepare(open()),
                    _ => panic!("unknown comparison phase {mode}"),
                }
            } else {
                assert_eq!(backend, "sqlite");
                let vfs = vfs::Meter::new();
                let open = || SqliteDirectory::open_exclusive(path, 1).unwrap();
                match mode.as_str() {
                    "open" => cold(reading, open, |_| vfs.take()),
                    "byte" => byte_work(reading, open, |_| vfs.take(), path),
                    "fill" => fill(reading, &mut open(), |_| vfs.take()),
                    "read" => {
                        let store = open();
                        reads(reading, &store, || vfs.take());
                        memory(reading, "rss-reads");
                    }
                    "collection" => collection::run(reading, open, |_| vfs.take()),
                    "collection-fill" => collection::prepare(open()),
                    _ => panic!("unknown comparison phase {mode}"),
                }
            }
        }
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
