use std::fs;
use std::hint::black_box;

use exact_store_api::{validate_key, Value};
use rusqlite::OptionalExtension;

use super::*;

fn median(times: &mut [f64; 5]) -> f64 {
    times.sort_by(f64::total_cmp);
    times[2]
}

const ROWS: usize = 64_000;
const RANGE_ROWS: usize = 1000;
const CONTROL_RANGE: &str = "SELECT k,v FROM kv WHERE k BETWEEN ?1 AND ?2 AND k <> ?3
    AND (?4 OR k <> ?1) AND (?5 OR k <> ?2) ORDER BY k ASC LIMIT ?6";

struct Workload {
    points: Vec<Key>,
    gathers: Vec<[Key; WINDOW]>,
    ranges: Vec<[Key; 2]>,
    batch: Batch,
}

impl Workload {
    fn new(fixture: &Fixture) -> Self {
        let points: Vec<_> = key_order(ROWS, Order::Permuted)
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
                let lo = i * (ROWS - RANGE_ROWS) / 99;
                [lo, lo + RANGE_ROWS - 1].map(|rank| fixture.entry_by_rank(rank).key)
            })
            .collect();
        let batch = Batch::new((0..1000).map(|i| {
            let key = fixture.entry_by_rank(ROWS / 2 + i).key;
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
    mut get: impl FnMut(&[u8]) -> Option<Value>,
    mut gather: impl FnMut(&[&[u8]]) -> Vec<Option<Value>>,
    mut range: impl FnMut(&Key, &Key, &mut dyn FnMut(&[u8], &[u8]) -> bool),
) -> [f64; 3] {
    let started = Instant::now();
    for key in &work.points {
        assert_eq!(black_box(get(key)).unwrap().len(), 100);
    }
    let point = milliseconds(started);
    let started = Instant::now();
    for keys in &work.gathers {
        let values = black_box(gather(&keys.each_ref().map(Key::as_slice)));
        assert_eq!(values.len(), WINDOW);
        assert!(values.iter().all(|v| v.as_ref().unwrap().len() == 100));
    }
    let gather = milliseconds(started);
    let started = Instant::now();
    for [lo, hi] in &work.ranges {
        let mut rows = 0;
        range(lo, hi, &mut |key, value| {
            assert_eq!(black_box(value).len(), 100);
            assert_eq!(black_box(key).len(), 24);
            rows += 1;
            true
        });
        assert_eq!(rows, RANGE_ROWS);
    }
    [point, gather, milliseconds(started)]
}

fn format_one_reads(db: &Connection, work: &Workload) -> [f64; 3] {
    sample_reads(
        work,
        |key| {
            validate_key(key).unwrap();
            matrix::read_sql(db, matrix::GET, key)
        },
        |keys| {
            keys.iter().try_for_each(|key| validate_key(key)).unwrap();
            assert_eq!(
                db.transaction_state(Some("main")).unwrap(),
                rusqlite::TransactionState::None
            );
            let tx = db.unchecked_transaction().unwrap();
            let mut stmt = tx.prepare_cached(matrix::GET).unwrap();
            let values = keys
                .iter()
                .map(|key| stmt.query_row([key], |row| row.get(0)).optional().unwrap())
                .collect();
            drop(stmt);
            tx.commit().unwrap();
            values
        },
        |lo, hi, visit| {
            let range = Range {
                lo: Bound::Included(lo),
                hi: Bound::Included(hi),
                limit: RANGE_ROWS,
                reverse: false,
            };
            assert!(range.has_entries().unwrap());
            let mut stmt = db.prepare_cached(CONTROL_RANGE).unwrap();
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

fn format_two_reads(store: &impl Store, work: &Workload) -> [f64; 3] {
    sample_reads(
        work,
        |key| store.get(key).unwrap(),
        |keys| store.get_many(keys).unwrap(),
        |lo, hi, visit| {
            store
                .range(
                    Range {
                        lo: Bound::Included(lo),
                        hi: Bound::Included(hi),
                        limit: RANGE_ROWS,
                        reverse: false,
                    },
                    visit,
                )
                .unwrap()
        },
    )
}

fn warm_cache(db: &Connection) {
    // 8,192 pages on both formats hold the whole 64,000-value fixture.
    db.execute_batch("PRAGMA default_cache_size=8192").unwrap();
    let pages = db
        .query_row("PRAGMA page_count", [], |row| row.get::<_, i64>(0))
        .unwrap();
    assert!(pages < 8192);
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
        two.commit(&values, Durability::Relaxed).unwrap();
    }
    SqliteDirectory.close(two).unwrap();
    warm_cache(&one);
    one.close().unwrap();
    let two_file = base_two.join("store.sqlite");
    let two = matrix::connect(&two_file);
    let body_count: i64 = two
        .query_row("SELECT count(*) FROM bodies", [], |r| r.get(0))
        .unwrap();
    assert_eq!(body_count, 0);
    warm_cache(&two);
    two.close().unwrap();

    let mut one_times = [[0.0; 5]; 4];
    let mut two_times = [[0.0; 5]; 4];
    for round in 0..5 {
        let sample_one = || {
            let file = root.join("sample-one.sqlite");
            fs::copy(&base_one, &file).unwrap();
            let mut db = control_open(&file);
            db.execute_batch("PRAGMA synchronous=NORMAL").unwrap();
            control_commit(&mut db, &warm_write, Durability::Relaxed);
            format_one_reads(&db, &work);
            let [point, gather, range] = format_one_reads(&db, &work);
            let start = Instant::now();
            control_commit(&mut db, &work.batch, Durability::Relaxed);
            let commit = milliseconds(start);
            assert_eq!(
                matrix::read_sql(&db, matrix::GET, last_key),
                Some(vec![0; 100])
            );
            db.close().unwrap();
            [point, gather, range, commit]
        };
        let sample_two = || {
            let dir = root.join("sample-two");
            fs::create_dir_all(&dir).unwrap();
            fs::copy(&two_file, dir.join("store.sqlite")).unwrap();
            let mut store = SqliteDirectory::open_exclusive(&dir, 1).unwrap();
            store.commit(&warm_write, Durability::Relaxed).unwrap();
            format_two_reads(&store, &work);
            let [point, gather, range] = format_two_reads(&store, &work);
            let start = Instant::now();
            store.commit(&work.batch, Durability::Relaxed).unwrap();
            let commit = milliseconds(start);
            assert_eq!(store.get(last_key).unwrap(), Some(vec![0; 100]));
            SqliteDirectory.close(store).unwrap();
            [point, gather, range, commit]
        };
        let (one, two) = if round % 2 == 0 {
            (sample_one(), sample_two())
        } else {
            let two = sample_two();
            (sample_one(), two)
        };
        for i in 0..4 {
            one_times[i][round] = one[i];
            two_times[i][round] = two[i];
        }
    }
    // The measured ratios were 1.050, 1.299, 2.006 and 1.100. Leave about
    // a quarter of the control time for read variation and 0.35 for writes.
    let limits = [1.30, 1.55, 2.25, 1.45];
    let mut failures = Vec::new();
    for (i, label) in ["get", "gather", "range", "commit"].into_iter().enumerate() {
        let one = one_times[i];
        let two = two_times[i];
        let a = median(&mut one_times[i]);
        let b = median(&mut two_times[i]);
        let ratio = b / a;
        let limit = limits[i];
        println!("{label}: format 1 {one:.3?}, format 2 {two:.3?}, medians {a:.3}/{b:.3} ms, ratio {ratio:.3}, limit {limit:.2}");
        if ratio > limit {
            failures.push(format!(
                "{label} elapsed ratio {ratio:.3} exceeds {limit:.2}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
