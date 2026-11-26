use std::ops::Bound;
use std::path::Path;
use std::time::Instant;

use exact_store_api::{
    Batch, Durability, Operation, Range, Store, StoreDirectory, RESERVED_PREFIX,
};
use exact_store_sqlite::SqliteDirectory;
use rusqlite::{params, Connection};

use super::matrix::{self, Entry, Fixture, Schema, Shape};
use super::meter::{Counts, Meter};
use super::sidecar::{self, Threshold};
use super::{key, key_order, milliseconds, Key, Order, WINDOW};

mod timing;

// The columns are present get, absent get, adjacent/scattered/arrival gather,
// range values, and thin range. Each pair is sequential then permuted.
const MIXED_C974: [[[u64; 7]; 2]; 4] = [
    [[9, 3, 139, 186, 139, 139, 3], [9, 3, 145, 190, 156, 145, 4]],
    [
        [10, 4, 138, 231, 138, 138, 5],
        [10, 4, 171, 269, 197, 171, 5],
    ],
    [
        [11, 4, 139, 243, 139, 139, 5],
        [11, 4, 168, 240, 211, 168, 5],
    ],
    [
        [11, 4, 140, 100, 140, 140, 4],
        [12, 5, 187, 272, 231, 187, 5],
    ],
];
const TWO_KIB_C974: [[[u64; 7]; 2]; 3] = [
    [[6, 3, 70, 78, 70, 70, 3], [6, 3, 70, 78, 77, 70, 4]],
    [[6, 3, 71, 149, 71, 71, 3], [6, 3, 86, 147, 116, 86, 3]],
    [[7, 4, 71, 201, 71, 71, 4], [7, 4, 121, 190, 136, 121, 5]],
];

#[derive(Clone, Copy, Debug)]
enum ReadKind {
    Point,
    Gather,
    Range(bool),
}

#[test]
#[ignore = "fills the store matrix for the hourly cold-read and small-write laws"]
fn production_schema_bounds_cold_reads_and_refuses_a_spilled_cell() {
    let mut failures = Vec::new();
    Meter::run(|meter| {
        for shape in [
            Shape::Bytes100,
            Shape::Bytes500,
            Shape::Bytes2048,
            Shape::Alternating,
        ] {
            for (size_index, &rows) in shape.sizes().iter().enumerate() {
                for (order_index, order) in
                    [Order::Sequential, Order::Permuted].into_iter().enumerate()
                {
                    let temp = tempfile::tempdir().unwrap();
                    let fixture = Fixture::new(shape, order, rows);
                    let path = temp.path();
                    println!("FIXTURE {shape:?} {order:?} {rows}");
                    fill_production(path, shape, &fixture);
                    let caps = match shape {
                        Shape::Alternating => Some(MIXED_C974[size_index][order_index]),
                        Shape::Bytes2048 => Some(TWO_KIB_C974[size_index][order_index]),
                        _ => None,
                    };
                    let control = path.join("format-one.sqlite");
                    if caps.is_none() {
                        fill_control(&control, shape, &fixture);
                    }
                    for probe in probes(&fixture) {
                        let (observed, _) = production_read(meter, path, &probe, false);
                        // The recorded trial inserted within each arrival batch in arrival order.
                        // The store sorts each batch. Allow two fixed pages and 12.5% of the
                        // recorded traffic for the different page and rowid packing.
                        let bound = if let Some(caps) = caps {
                            let recorded = caps[probe.column];
                            recorded + 2 + recorded.div_ceil(8)
                        } else {
                            control_read(meter, &control, &probe)
                        };
                        if let Err(reason) = read_limit(observed, bound) {
                            failures.push(format!(
                                "{shape:?} {order:?} {rows} {}: {reason}",
                                probe.name
                            ));
                        }
                    }
                    if caps.is_none() {
                        let length = shape.len(0);
                        let batch = batch((0..1000).map(|i| fixture.inserted(i, 1000, length)));
                        let (actual, control) = small_writes(meter, path, &control, &batch);
                        for (label, actual, control) in [
                            ("database read", actual.db_read.pages, control.db_read.pages),
                            ("WAL read", actual.wal_read.pages, control.wal_read.pages),
                            (
                                "database write",
                                actual.db_write.pages,
                                control.db_write.pages,
                            ),
                            ("WAL write", actual.wal_write.pages, control.wal_write.pages),
                        ] {
                            if actual > control {
                                failures.push(format!("{shape:?} {order:?} {rows} {label}: {actual} pages, format 1 used {control}"));
                            }
                        }
                    }
                    if matches!(shape, Shape::Alternating)
                        && rows == 24_000
                        && order == Order::Permuted
                    {
                        seeded_discarded_chain(meter, path, &fixture, &mut failures);
                    }
                }
            }
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

struct Probe {
    name: &'static str,
    column: usize,
    kind: ReadKind,
    targets: Vec<Key>,
    expected: Vec<Option<Vec<u8>>>,
}

impl Probe {
    fn new(name: &'static str, column: usize, kind: ReadKind, entries: &[Entry]) -> Self {
        Self {
            name,
            column,
            kind,
            targets: entries.iter().map(|entry| entry.key).collect(),
            expected: entries.iter().map(|entry| Some(entry.bytes())).collect(),
        }
    }
}

fn probes(fixture: &Fixture) -> [Probe; 9] {
    use ReadKind::*;
    let rows = fixture.rows();
    let middle = rows / 2;
    let present = fixture.entry(middle + 1);
    let adjacent: Vec<_> = (middle..middle + WINDOW)
        .map(|rank| fixture.entry_by_rank(rank))
        .collect();
    let scattered: Vec<_> = key_order(WINDOW, Order::Permuted)
        .into_iter()
        .map(|i| fixture.entry_by_rank((2 * i + 1) * rows / (2 * WINDOW)))
        .collect();
    let arrival: Vec<_> = (middle..middle + WINDOW)
        .map(|row| fixture.entry(row))
        .collect();
    let thin: Vec<_> = (0..WINDOW).map(|index| fixture.thin(index)).collect();
    [
        Probe::new("get-present", 0, Point, &[present]),
        Probe {
            name: "get-absent",
            column: 1,
            kind: Point,
            targets: vec![key((middle + 3) * 256 + 192)],
            expected: vec![None],
        },
        Probe::new("gather-adjacent", 2, Gather, &adjacent),
        Probe::new("gather-scattered", 3, Gather, &scattered),
        Probe::new("gather-arrival", 4, Gather, &arrival),
        Probe::new("range-forward", 5, Range(false), &adjacent),
        Probe::new("range-reverse", 5, Range(true), &adjacent),
        Probe::new("range-thin-forward", 6, Range(false), &thin),
        Probe::new("range-thin-reverse", 6, Range(true), &thin),
    ]
}

fn batch(entries: impl IntoIterator<Item = Entry>) -> Batch {
    Batch::new(
        entries
            .into_iter()
            .map(|entry| Operation::Put(entry.key.to_vec(), entry.bytes())),
    )
    .unwrap()
}

fn fixture_batches(shape: Shape, fixture: &Fixture, mut put: impl FnMut(&Batch)) {
    put(&batch((0..WINDOW).map(|i| fixture.thin(i))));
    let chunk = shape.rows_per_fill_commit();
    for start in (0..fixture.rows()).step_by(chunk) {
        let end = (start + chunk).min(fixture.rows());
        put(&batch((start..end).map(|row| fixture.entry(row))));
    }
}

fn fill_production(path: &Path, shape: Shape, fixture: &Fixture) {
    let mut store = SqliteDirectory::open_exclusive(path, 1).unwrap();
    fixture_batches(shape, fixture, |batch| {
        match store.commit(batch, Durability::Relaxed) {
            Err(exact_store_api::Refusal::Busy) => {
                assert!(!store.maintain().unwrap());
                store.commit(batch, Durability::Relaxed).unwrap();
            }
            result => result.unwrap(),
        }
    });
    assert!(!store.maintain().unwrap());
    SqliteDirectory.close(store).unwrap();
}

fn fill_control(path: &Path, shape: Shape, fixture: &Fixture) {
    let mut db = matrix::create(path, Schema::A);
    db.execute_batch("PRAGMA synchronous=NORMAL").unwrap();
    let mut first = true;
    fixture_batches(shape, fixture, |batch| {
        if !first {
            matrix::bound_wal(&db, path);
        }
        first = false;
        control_commit(&mut db, batch, Durability::Relaxed);
    });
    matrix::settle(&db);
    db.close().unwrap();
}

fn control_commit(db: &mut Connection, batch: &Batch, durability: Durability) {
    // Format 1 used one prepared put for every entry, plus the epoch stamp.
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    let mut epoch = matrix::read_sql(&tx, matrix::GET, RESERVED_PREFIX).unwrap();
    epoch[8] ^= 1;
    {
        let mut put = tx
            .prepare_cached("INSERT OR REPLACE INTO kv (k,v) VALUES (?1,?2)")
            .unwrap();
        let _delete = tx.prepare_cached("DELETE FROM kv WHERE k = ?1").unwrap();
        for (key, value) in batch.entries() {
            put.execute(params![key, value.unwrap()]).unwrap();
        }
        if durability == Durability::Strict {
            put.execute(params![RESERVED_PREFIX, epoch]).unwrap();
        }
    }
    tx.commit().unwrap();
}

fn control_open(path: &Path) -> Connection {
    let db = matrix::connect(path);
    assert!(matrix::read_sql(&db, matrix::GET, RESERVED_PREFIX).is_some());
    db
}

fn production_read(meter: &Meter, path: &Path, probe: &Probe, trace: bool) -> (u64, Vec<u32>) {
    let store = SqliteDirectory::open_exclusive(path, 1).unwrap();
    let keys: Vec<&[u8]> = probe.targets.iter().map(Key::as_slice).collect();
    meter.reset();
    if trace {
        meter.trace_db_pages();
    }
    let start = Instant::now();
    let got = match probe.kind {
        ReadKind::Point => vec![store.get(keys[0]).unwrap()],
        ReadKind::Gather => store.get_many(&keys).unwrap(),
        ReadKind::Range(reverse) => {
            let mut values = Vec::new();
            let reverse_keys = |index| {
                if reverse {
                    keys.len() - 1 - index
                } else {
                    index
                }
            };
            store
                .range(
                    Range {
                        lo: Bound::Included(keys[0]),
                        hi: Bound::Included(keys[keys.len() - 1]),
                        limit: keys.len(),
                        reverse,
                    },
                    &mut |key, value| {
                        assert_eq!(key, keys[reverse_keys(values.len())]);
                        values.push(Some(value.to_vec()));
                        true
                    },
                )
                .unwrap();
            if reverse {
                values.reverse();
            }
            values
        }
    };
    let elapsed = milliseconds(start);
    let (counts, pages) = meter.take();
    assert_eq!(got, probe.expected, "{}", probe.name);
    assert_read_only(counts);
    println!(
        "FORMAT2 {} {} pages for {} requested keys in {elapsed:.3} ms",
        probe.name,
        counts.db_read.pages,
        keys.len()
    );
    SqliteDirectory.close(store).unwrap();
    (counts.db_read.pages, pages)
}

fn control_read(meter: &Meter, path: &Path, probe: &Probe) -> u64 {
    let db = control_open(path);
    meter.reset();
    let start = Instant::now();
    let got: Vec<Option<Vec<u8>>> = match probe.kind {
        ReadKind::Point => vec![Schema::A.read(&db, &probe.targets[0], false)],
        ReadKind::Gather => {
            let tx = db.unchecked_transaction().unwrap();
            let got = probe
                .targets
                .iter()
                .map(|key| Schema::A.read(&tx, key, false))
                .collect();
            tx.commit().unwrap();
            got
        }
        ReadKind::Range(reverse) => {
            let sql = if reverse {
                "SELECT v FROM kv WHERE k BETWEEN ?1 AND ?2 AND k<>?3 ORDER BY k DESC LIMIT ?4"
            } else {
                "SELECT v FROM kv WHERE k BETWEEN ?1 AND ?2 AND k<>?3 ORDER BY k ASC LIMIT ?4"
            };
            let mut stmt = db.prepare(sql).unwrap();
            let mut rows: Vec<_> = stmt
                .query_map(
                    params![
                        probe.targets.first().unwrap(),
                        probe.targets.last().unwrap(),
                        RESERVED_PREFIX,
                        WINDOW as i64
                    ],
                    |row| row.get(0),
                )
                .unwrap()
                .map(Result::unwrap)
                .collect();
            if reverse {
                rows.reverse();
            }
            rows
        }
    };
    let elapsed = milliseconds(start);
    let (counts, _) = meter.take();
    assert_eq!(got, probe.expected, "format 1 {}", probe.name);
    assert_read_only(counts);
    println!(
        "FORMAT1 {} {} pages in {elapsed:.3} ms",
        probe.name, counts.db_read.pages
    );
    counts.db_read.pages
}

fn assert_read_only(counts: Counts) {
    assert_eq!(counts.wal_read.pages, 0, "settled fixture");
    assert_eq!(counts.db_write.bytes + counts.wal_write.bytes, 0);
}

fn read_limit(pages: u64, bound: u64) -> Result<(), String> {
    if pages <= bound {
        Ok(())
    } else {
        Err(format!("cold read used {pages} pages, above {bound}"))
    }
}

fn small_writes(meter: &Meter, path: &Path, control: &Path, batch: &Batch) -> (Counts, Counts) {
    let mut store = SqliteDirectory::open_exclusive(path, 1).unwrap();
    meter.reset();
    let start = Instant::now();
    store.commit(batch, Durability::Strict).unwrap();
    let actual_ms = milliseconds(start);
    let (actual, _) = meter.take();
    let mut db = control_open(control);
    meter.reset();
    let start = Instant::now();
    control_commit(&mut db, batch, Durability::Strict);
    let control_ms = milliseconds(start);
    let (control, _) = meter.take();
    println!("1000 puts: format 1 {control:?} in {control_ms:.3} ms, format 2 {actual:?} in {actual_ms:.3} ms");
    assert_eq!(actual.db_write.pages + control.db_write.pages, 0);
    assert!(actual.wal_write.pages > 0 && control.wal_write.pages > 0);
    SqliteDirectory.close(store).unwrap();
    (actual, control)
}

fn seeded_discarded_chain(
    meter: &Meter,
    path: &Path,
    fixture: &Fixture,
    failures: &mut Vec<String>,
) {
    let file = path.join("store.sqlite");
    let db = matrix::connect(&file);
    let root = db
        .query_row(
            "SELECT rootpage FROM sqlite_schema WHERE name='kv'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    db.close().unwrap();
    let [probe, ..] = probes(fixture);
    let original = MIXED_C974[2][1][probe.column];
    let cap = original + 2 + original.div_ceil(8);
    let check_seed = || {
        let (pages, trace) = production_read(meter, path, &probe, true);
        let search = super::search::read_search(&file, root, &probe.targets[0]);
        assert!(search.found, "search replay missed the returned key");
        let discarded = search.attribute(&trace).other_cell_pages;
        match (discarded, read_limit(pages, cap)) {
            (0, _) => Err(format!(
                "discarded-chain seed read no discarded overflow pages ({pages} pages, cap {cap})"
            )),
            (_, Err(reason)) => Ok(format!("{reason}, {discarded} discarded pages")),
            (_, Ok(())) => Err(format!(
                "cold-read law accepted {discarded} discarded overflow pages ({pages} pages, cap {cap})"
            )),
        }
    };
    let unseeded = check_seed().unwrap_err();
    assert!(unseeded.starts_with("discarded-chain seed read no discarded overflow pages"));
    println!("unseeded control: {unseeded}");

    let db = matrix::connect(&file);
    // Keep the same tables and logical values. Only the placement rule changes.
    db.execute_batch(
        "BEGIN IMMEDIATE;
        UPDATE kv SET v=(SELECT v FROM bodies WHERE id=kv.v) WHERE typeof(kv.v)='integer';
        DELETE FROM bodies;
        COMMIT;",
    )
    .unwrap();
    matrix::settle(&db);
    db.close().unwrap();
    match check_seed() {
        Ok(reason) => println!("seeded discarded chain refused by the budget: {reason}"),
        Err(reason) => failures.push(reason),
    }
}

#[test]
#[ignore = "fills the 24000-row mixed fixture for exact cold page comparisons"]
fn mixed_inline_reads_match_the_side_table_page_for_page() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let fixture = Fixture::new(Shape::Alternating, Order::Permuted, 24_000);
    let control = path.join("side-table.sqlite");
    Meter::run(|meter| {
        fill_production(path, Shape::Alternating, &fixture);
        let mut db = matrix::create(&control, Schema::C(Threshold::Typical));
        db.execute_batch("PRAGMA synchronous=NORMAL").unwrap();
        let mut first = true;
        fixture_batches(Shape::Alternating, &fixture, |batch| {
            if !first {
                matrix::bound_wal(&db, &control);
            }
            first = false;
            let tx = db.transaction().unwrap();
            for (key, value) in batch.entries() {
                sidecar::put(&tx, key, value.unwrap(), Threshold::Typical, false);
            }
            tx.commit().unwrap();
        });
        sidecar::check_links(&db, 12_000);
        matrix::settle(&db);
        db.close().unwrap();

        let inline: Vec<_> = (0..WINDOW)
            .map(|i| fixture.entry(2 * (i * fixture.rows() / (2 * WINDOW))))
            .collect();
        let mut failures = Vec::new();
        for (kind, name, entries) in [
            (ReadKind::Point, "inline point", &inline[1..2]),
            (ReadKind::Gather, "inline gather", &inline[..]),
        ] {
            let probe = Probe::new(name, 0, kind, entries);
            let expected = side_table_read(meter, &control, &probe, sidecar::read);
            let actual = production_read(meter, path, &probe, true);
            match exact_pages(&actual, &expected) {
                Ok(()) => println!("{name}: {} identical cold pages", actual.0),
                Err(reason) => failures.push(format!("{name}: {reason}")),
            }

            let seeded = side_table_read(meter, &control, &probe, |db, key| {
                // Test-only lookup visits the bodies b-tree even for an inline value.
                matrix::read_sql(
                    db,
                    "SELECT coalesce((SELECT v FROM bodies WHERE id =
                        CASE WHEN typeof(kv.v)='integer' THEN kv.v ELSE 0 END), kv.v)
                        FROM kv WHERE k=?1",
                    key,
                )
            });
            match exact_pages(&seeded, &expected) {
                Err(reason) if seeded.0 > expected.0 => {
                    println!("{name}: needless body seek refused: {reason}");
                }
                _ => failures.push(format!("{name}: seed did not add a page")),
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

fn side_table_read(
    meter: &Meter,
    path: &Path,
    probe: &Probe,
    read: impl Fn(&Connection, &[u8]) -> Option<Vec<u8>>,
) -> (u64, Vec<u32>) {
    let db = control_open(path);
    meter.reset();
    meter.trace_db_pages();
    let values: Vec<_> = match probe.kind {
        ReadKind::Point => vec![read(&db, &probe.targets[0])],
        ReadKind::Gather => {
            let tx = db.unchecked_transaction().unwrap();
            let values = probe.targets.iter().map(|key| read(&tx, key)).collect();
            tx.commit().unwrap();
            values
        }
        ReadKind::Range(_) => unreachable!("exact side-table control takes point reads"),
    };
    let (counts, pages) = meter.take();
    assert_eq!(values, probe.expected, "side-table control {}", probe.name);
    assert_read_only(counts);
    (counts.db_read.pages, pages)
}

fn exact_pages(actual: &(u64, Vec<u32>), expected: &(u64, Vec<u32>)) -> Result<(), String> {
    if actual == expected {
        return Ok(());
    }
    let first = actual
        .1
        .iter()
        .zip(&expected.1)
        .take_while(|(actual, expected)| actual == expected)
        .count();
    Err(format!(
        "{} pages instead of {}; trace differs at index {first} ({:?} instead of {:?})",
        actual.0,
        expected.0,
        actual.1.get(first),
        expected.1.get(first)
    ))
}

#[test]
#[ignore = "times five samples of 1000 strict puts per shape"]
fn small_commit_elapsed_stays_within_a_quarter() {
    use std::fs;

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let shape = Shape::Bytes100;
    let fixture = Fixture::new(shape, Order::Sequential, 8_000);
    let base_a = path.join("format-one.sqlite");
    let base_b = path.join("format-two");
    fill_control(&base_a, shape, &fixture);
    fill_production(&base_b, shape, &fixture);
    // Put in one key interval so each strict sync writes comparable page traffic.
    let batch = Batch::new(
        (0..1000).map(|i| Operation::Put(key((fixture.rows() + i) * 256).to_vec(), vec![7; 100])),
    )
    .unwrap();
    let last_key = batch.entries().last().unwrap().0;
    let mixed = path.join("mixed");
    fs::create_dir(&mixed).unwrap();
    fs::copy(base_b.join("store.sqlite"), mixed.join("store.sqlite")).unwrap();
    let mut store = SqliteDirectory::open_exclusive(&mixed, 1).unwrap();
    let sides =
        Batch::new((0..100).map(|i| Operation::Put(key(i * 256 + 64).to_vec(), vec![9; 2048])))
            .unwrap();
    store.commit(&sides, Durability::Relaxed).unwrap();
    assert!(!store.maintain().unwrap());
    SqliteDirectory.close(store).unwrap();

    let read_a = |round| {
        let path = path.join(format!("a-{round}.sqlite"));
        fs::copy(&base_a, &path).unwrap();
        let mut db = control_open(&path);
        let start = Instant::now();
        control_commit(&mut db, &batch, Durability::Strict);
        let time = milliseconds(start);
        assert_eq!(
            matrix::read_sql(&db, matrix::GET, last_key),
            Some(vec![7; 100])
        );
        time
    };
    let read_b = |round, base: &Path, label, seed| {
        let path = path.join(format!("{label}-{round}"));
        fs::create_dir(&path).unwrap();
        fs::copy(base.join("store.sqlite"), path.join("store.sqlite")).unwrap();
        let mut store = SqliteDirectory::open_exclusive(&path, 1).unwrap();
        if seed {
            // Install after open so the production write path runs against the seeded work.
            let db = matrix::connect(&path.join("store.sqlite"));
            db.execute_batch(
                "CREATE TRIGGER slow_inline_put AFTER INSERT ON kv
                 WHEN typeof(new.v)='blob' AND EXISTS(SELECT 1 FROM bodies) BEGIN
                   SELECT sum(length(hex(v) || hex(v) || hex(v) || hex(v))) FROM bodies;
                 END;",
            )
            .unwrap();
            db.close().unwrap();
        }
        let start = Instant::now();
        store.commit(&batch, Durability::Strict).unwrap();
        let time = milliseconds(start);
        assert_eq!(store.get(last_key).unwrap(), Some(vec![7; 100]));
        SqliteDirectory.close(store).unwrap();
        time
    };

    let mut a = Vec::new();
    let mut b = Vec::new();
    let mut with_bodies = Vec::new();
    for round in 0..5 {
        if round % 2 == 0 {
            a.push(read_a(round));
            b.push(read_b(round, &base_b, "b", false));
            with_bodies.push(read_b(round, &mixed, "mixed", false));
        } else {
            with_bodies.push(read_b(round, &mixed, "mixed", false));
            b.push(read_b(round, &base_b, "b", false));
            a.push(read_a(round));
        }
    }
    let seeded: Vec<_> = (0..5)
        .map(|round| read_b(round, &mixed, "seeded", true))
        .collect();
    let median = |times: &[f64]| {
        let mut sorted = times.to_vec();
        sorted.sort_by(f64::total_cmp);
        sorted[2]
    };
    let mut report = Vec::new();
    for (label, times) in [
        ("format 1", &a),
        ("format 2", &b),
        ("format 2 with 100 bodies", &with_bodies),
        ("seeded puts with bodies", &seeded),
    ] {
        report.push(format!(
            "{label}: {times:.3?} ms, median {:.3} ms",
            median(times)
        ));
    }
    println!("{}", report.join("\n"));
    let baseline = median(&a);
    let mut failures: Vec<_> = [("empty bodies", &b), ("100 bodies", &with_bodies)]
        .into_iter()
        .filter_map(|(shape, times)| {
            small_put_time_limit(median(times), baseline)
                .err()
                .map(|reason| format!("{shape}: {reason}"))
        })
        .collect();
    match small_put_time_limit(median(&seeded), baseline) {
        Ok(()) => failures.push("small-put time guard accepted the side-body work seed".into()),
        Err(reason) => println!("seeded puts refused: {reason}"),
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn small_put_time_limit(observed: f64, baseline: f64) -> Result<(), String> {
    if observed <= 1.25 * baseline {
        return Ok(());
    }
    Err(format!(
        "small-put time {observed:.3} ms rose by more than a quarter from {baseline:.3} ms"
    ))
}
