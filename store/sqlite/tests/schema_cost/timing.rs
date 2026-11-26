use std::fs;
use std::hint::black_box;
use std::mem::MaybeUninit;
use std::time::Duration;

use exact_store_api::{validate_key, Value};
use rusqlite::{OpenFlags, OptionalExtension};

use super::*;
use crate::LARGE;

fn median(times: &mut [f64; 5]) -> f64 {
    times.sort_by(f64::total_cmp);
    times[2]
}

fn thread_cpu_time() -> Duration {
    let mut time = MaybeUninit::<libc::timespec>::uninit();
    // The clock writes one timespec on success. Warm reads run on this thread.
    let status = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, time.as_mut_ptr()) };
    assert_eq!(status, 0, "{}", std::io::Error::last_os_error());
    let time = unsafe { time.assume_init() };
    Duration::new(
        time.tv_sec.try_into().unwrap(),
        time.tv_nsec.try_into().unwrap(),
    )
}

fn cpu_milliseconds(started: Duration) -> f64 {
    (thread_cpu_time() - started).as_secs_f64() * 1000.0
}

const ROWS: usize = 64_000;
const RANGE_ROWS: usize = 1000;
const INLINE: &str = "kv.v";
const SCALAR: &str =
    "CASE WHEN typeof(kv.v)='integer' THEN (SELECT v FROM bodies WHERE id=kv.v) ELSE kv.v END";

fn range_queries(value: &str) -> [String; 2] {
    ["ASC", "DESC"].map(|order| {
        format!(
            "SELECT k,{value} FROM kv WHERE k BETWEEN ?1 AND ?2 AND k <> ?3
                 AND (?4 OR k <> ?1) AND (?5 OR k <> ?2) ORDER BY k {order} LIMIT ?6"
        )
    })
}

struct Workload {
    points: Vec<Key>,
    gathers: Vec<[Key; WINDOW]>,
    ranges: Vec<[Key; 2]>,
    batch: Batch,
}

impl Workload {
    fn new(fixture: &Fixture) -> Self {
        let rows = fixture.rows();
        let points: Vec<_> = key_order(rows, Order::Permuted)
            .into_iter()
            .take(10_000)
            .map(|rank| fixture.entry_by_rank(rank).key)
            .collect();
        let gathers = points[..100 * WINDOW]
            .chunks_exact(WINDOW)
            .map(|keys| keys.try_into().unwrap())
            .collect();
        let ranges = (0..100)
            .map(|i| {
                let lo = i * (rows - RANGE_ROWS) / 99;
                [lo, lo + RANGE_ROWS - 1].map(|rank| fixture.entry_by_rank(rank).key)
            })
            .collect();
        let batch = Batch::new((0..1000).map(|i| {
            let key = fixture.entry_by_rank(rows / 2 + i).key;
            Operation::Put(key.to_vec(), vec![0; 100])
        }))
        .unwrap();
        Self {
            points,
            gathers,
            ranges,
            batch,
        }
    }
}

fn sample_reads(
    work: &Workload,
    inline_only: bool,
    mut get: impl FnMut(&[u8]) -> Option<Value>,
    mut gather: impl FnMut(&[&[u8]]) -> Vec<Option<Value>>,
    mut range: impl FnMut(Range<'_>, &mut dyn FnMut(&[u8], &[u8]) -> bool),
) -> [f64; 4] {
    let check = |value: &[u8]| {
        let len = black_box(value).len();
        assert!(len == 100 || (!inline_only && matches!(len, 0 | LARGE)));
    };
    let started = thread_cpu_time();
    for key in &work.points {
        check(&get(key).unwrap());
    }
    let point = cpu_milliseconds(started);
    let started = thread_cpu_time();
    for keys in &work.gathers {
        let values = black_box(gather(&keys.each_ref().map(Key::as_slice)));
        assert_eq!(values.len(), WINDOW);
        values.iter().for_each(|v| check(v.as_ref().unwrap()));
    }
    let gather = cpu_milliseconds(started);
    let [forward, reverse] = [false, true].map(|reverse| {
        let started = thread_cpu_time();
        for [lo, hi] in &work.ranges {
            let mut rows = 0;
            let window = Range {
                lo: Bound::Included(lo),
                hi: Bound::Included(hi),
                limit: RANGE_ROWS,
                reverse,
            };
            range(window, &mut |key, value| {
                check(value);
                assert_eq!(black_box(key).len(), 24);
                rows += 1;
                true
            });
            assert_eq!(rows, RANGE_ROWS);
        }
        cpu_milliseconds(started)
    });
    [point, gather, forward, reverse]
}

fn control_reads(
    db: &Connection,
    work: &Workload,
    get: &str,
    ranges: &[String; 2],
    inline_only: bool,
) -> [f64; 4] {
    sample_reads(
        work,
        inline_only,
        |key| {
            validate_key(key).unwrap();
            matrix::read_sql(db, get, key)
        },
        |keys| {
            keys.iter().try_for_each(|key| validate_key(key)).unwrap();
            assert_eq!(
                db.transaction_state(Some("main")).unwrap(),
                rusqlite::TransactionState::None
            );
            let tx = db.unchecked_transaction().unwrap();
            let mut stmt = tx.prepare_cached(get).unwrap();
            let values = keys
                .iter()
                .map(|key| stmt.query_row([key], |row| row.get(0)).optional().unwrap())
                .collect();
            drop(stmt);
            tx.commit().unwrap();
            values
        },
        |range, visit| {
            assert!(range.has_entries().unwrap());
            let (Bound::Included(lo), Bound::Included(hi)) = (range.lo, range.hi) else {
                panic!("the timing workload uses closed bounds");
            };
            let mut stmt = db
                .prepare_cached(&ranges[usize::from(range.reverse)])
                .unwrap();
            let mut rows = stmt
                .query(params![
                    lo,
                    hi,
                    RESERVED_PREFIX,
                    true,
                    true,
                    RANGE_ROWS as i64
                ])
                .unwrap();
            while let Some(row) = rows.next().unwrap() {
                if !visit(
                    row.get_ref(0).unwrap().as_blob().unwrap(),
                    row.get_ref(1).unwrap().as_blob().unwrap(),
                ) {
                    break;
                }
            }
        },
    )
}

fn production_reads(store: &impl Store, work: &Workload, inline_only: bool) -> [f64; 4] {
    sample_reads(
        work,
        inline_only,
        |key| store.get(key).unwrap(),
        |keys| store.get_many(keys).unwrap(),
        |range, visit| store.range(range, visit).unwrap(),
    )
}

fn warm_cache(db: &Connection, capacity: i64) {
    db.execute_batch(&format!("PRAGMA default_cache_size={capacity}"))
        .unwrap();
    let pages = db
        .query_row("PRAGMA page_count", [], |row| row.get::<_, i64>(0))
        .unwrap();
    assert!(pages < capacity);
    matrix::settle(db);
}

#[test]
#[ignore = "reads warm format 1 and production medians in release"]
fn warm_small_value_time() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let shape = Shape::Bytes100;
    let fixture = Fixture::new(shape, Order::Sequential, ROWS);
    let work = Workload::new(&fixture);
    let last_key = work.batch.entries().last().unwrap().0;
    // Start the WAL and cache the write statements before timing another commit.
    let warm_write = Batch::new([Operation::Put(
        fixture.entry_by_rank(0).key.to_vec(),
        vec![0; 100],
    )])
    .unwrap();
    let base_one = root.join("one.sqlite");
    let base_two = root.join("two");
    let mut one = matrix::create(&base_one, Schema::A);
    one.execute_batch("PRAGMA synchronous=NORMAL").unwrap();
    let mut two = SqliteDirectory::open_exclusive(&base_two, 1).unwrap();
    for start in (0..ROWS).step_by(1000) {
        let values = batch((start..start + 1000).map(|row| fixture.entry(row)));
        if start > 0 {
            matrix::bound_wal(&one, &base_one);
        }
        control_commit(&mut one, &values, Durability::Relaxed);
        assert!(!two.maintain().unwrap());
        two.commit(&values, Durability::Relaxed).unwrap();
    }
    SqliteDirectory.close(two).unwrap();
    warm_cache(&one, 8192);
    one.close().unwrap();
    let two_file = base_two.join("store.sqlite");
    let two = matrix::connect(&two_file);
    let body_count: i64 = two
        .query_row("SELECT count(*) FROM bodies", [], |r| r.get(0))
        .unwrap();
    assert_eq!(body_count, 0);
    warm_cache(&two, 8192);
    two.close().unwrap();

    let ranges = range_queries(INLINE);
    let mut one_times = [[0.0; 5]; 5];
    let mut two_times = [[0.0; 5]; 5];
    for round in 0..5 {
        let sample_one = || {
            let file = root.join("sample-one.sqlite");
            fs::copy(&base_one, &file).unwrap();
            let mut db = control_open(&file);
            db.execute_batch("PRAGMA synchronous=NORMAL").unwrap();
            control_commit(&mut db, &warm_write, Durability::Relaxed);
            control_reads(&db, &work, matrix::GET, &ranges, true);
            let [point, gather, forward, reverse] =
                control_reads(&db, &work, matrix::GET, &ranges, true);
            let start = Instant::now();
            control_commit(&mut db, &work.batch, Durability::Relaxed);
            let commit = milliseconds(start);
            assert_eq!(
                matrix::read_sql(&db, matrix::GET, last_key),
                Some(vec![0; 100])
            );
            db.close().unwrap();
            [point, gather, forward, reverse, commit]
        };
        let sample_two = || {
            let dir = root.join("sample-two");
            fs::create_dir_all(&dir).unwrap();
            fs::copy(&two_file, dir.join("store.sqlite")).unwrap();
            let mut store = SqliteDirectory::open_exclusive(&dir, 1).unwrap();
            store.commit(&warm_write, Durability::Relaxed).unwrap();
            production_reads(&store, &work, true);
            let [point, gather, forward, reverse] = production_reads(&store, &work, true);
            let start = Instant::now();
            store.commit(&work.batch, Durability::Relaxed).unwrap();
            let commit = milliseconds(start);
            assert_eq!(store.get(last_key).unwrap(), Some(vec![0; 100]));
            SqliteDirectory.close(store).unwrap();
            [point, gather, forward, reverse, commit]
        };
        let (one, two) = if round % 2 == 0 {
            (sample_one(), sample_two())
        } else {
            let two = sample_two();
            (sample_one(), two)
        };
        for i in 0..5 {
            one_times[i][round] = one[i];
            two_times[i][round] = two[i];
        }
    }
    // Leave about 0.25 above the measured read ratios and 0.35 for writes.
    let limits = [1.31, 1.26, 1.23, 1.26, 1.85];
    println!("Warm small values, thread CPU time for reads and elapsed time for commits");
    let failures = ratio_failures(
        ["get", "gather", "range forward", "range reverse", "commit"],
        one_times,
        two_times,
        limits,
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "compares warm mixed-value production reads with the scalar-subquery control"]
fn warm_mixed_value_time() {
    let ranges = range_queries(SCALAR);
    let get = format!("SELECT {SCALAR} FROM kv WHERE k = ?1");
    let mut failures = Vec::new();
    for order in [Order::Sequential, Order::Permuted] {
        let temp = tempfile::tempdir().unwrap();
        let shape = Shape::Alternating;
        let fixture = Fixture::new(shape, order, 8000);
        let work = Workload::new(&fixture);
        fill_production(temp.path(), shape, &fixture);
        let file = temp.path().join("store.sqlite");
        let db = matrix::connect(&file);
        let bodies: i64 = db
            .query_row("SELECT count(*) FROM bodies", [], |row| row.get(0))
            .unwrap();
        assert_eq!(bodies, fixture.rows() as i64 / 2);
        warm_cache(&db, 32_768);
        db.close().unwrap();
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_FULL_MUTEX;
        let db = Connection::open_with_flags(&file, flags).unwrap();
        let store = SqliteDirectory.open(temp.path(), 1).unwrap();
        control_reads(&db, &work, &get, &ranges, false);
        production_reads(&store, &work, false);
        let mut control = [[0.0; 5]; 3];
        let mut production = [[0.0; 5]; 3];
        for round in 0..5 {
            let old = || control_reads(&db, &work, &get, &ranges, false);
            let new = || production_reads(&store, &work, false);
            let (a, b) = if round % 2 == 0 {
                (old(), new())
            } else {
                let b = new();
                (old(), b)
            };
            for i in 0..3 {
                control[i][round] = a[i + 1];
                production[i][round] = b[i + 1];
            }
        }
        println!("Mixed values, {order:?}, thread CPU time");
        let readings = ratio_failures(
            ["gather", "range forward", "range reverse"],
            control,
            production,
            [1.10; 3],
        );
        failures.extend(
            readings
                .into_iter()
                .map(|failure| format!("{order:?} {failure}")),
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn ratio_failures<const N: usize>(
    labels: [&str; N],
    mut one_times: [[f64; 5]; N],
    mut two_times: [[f64; 5]; N],
    limits: [f64; N],
) -> Vec<String> {
    let mut failures = Vec::new();
    for (i, label) in labels.into_iter().enumerate() {
        let one = one_times[i];
        let two = two_times[i];
        let a = median(&mut one_times[i]);
        let b = median(&mut two_times[i]);
        let ratio = b / a;
        let limit = limits[i];
        println!("{label}: control {one:.3?}, production {two:.3?}, medians {a:.3}/{b:.3} ms, ratio {ratio:.3}, limit {limit:.2}");
        if ratio > limit {
            failures.push(format!("{label} time ratio {ratio:.3} exceeds {limit:.2}"));
        }
    }
    failures
}
