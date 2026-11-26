use std::fs;
use std::path::Path;
use std::time::Instant;

use exact_store_api::{StoreDirectory, RESERVED_PREFIX};
use exact_store_sqlite::SqliteDirectory;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::meter::{Counts, Meter};
use super::{
    body_key, key, key_order, milliseconds, value, Key, Order, LARGE, PAGE_SIZE, SMALL, WINDOW,
};

const CREATE_A: &str = "CREATE TABLE kv (k BLOB PRIMARY KEY, v BLOB NOT NULL) WITHOUT ROWID";
const CREATE_B: &str = "CREATE TABLE kv (k BLOB NOT NULL UNIQUE, v BLOB NOT NULL)";
const SETTINGS: &str = "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA checkpoint_fullfsync=ON; PRAGMA wal_autocheckpoint=0; PRAGMA journal_size_limit=0";
const GET: &str = "SELECT v FROM kv WHERE k = ?1";
const PUT: &str = "INSERT OR REPLACE INTO kv (k,v) VALUES (?1,?2)";
const DELETE: &str = "DELETE FROM kv WHERE k = ?1";
const RANGE_VALUES: &str = "SELECT k,v FROM kv WHERE k BETWEEN ?1 AND ?2 AND k <> ?3 AND (?4 OR k <> ?1) AND (?5 OR k <> ?2) ORDER BY k ASC LIMIT ?6";
const RANGE_KEYS: &str = "SELECT k FROM kv WHERE k BETWEEN ?1 AND ?2 AND k <> ?3 AND (?4 OR k <> ?1) AND (?5 OR k <> ?2) ORDER BY k ASC LIMIT ?6";
const APPLICATION_ID: u32 = u32::from_be_bytes(*b"EXST");
const WAL_LIMIT: u64 = 32 + 256 * (PAGE_SIZE + 24);
const MAX_FILE_BYTES: u64 = 1_000_000_000;

#[derive(Clone, Copy, Debug)]
enum Shape {
    Bytes100,
    Bytes500,
    Bytes2048,
    Alternating,
    Bytes65536,
}

impl Shape {
    fn len(self, row: usize) -> usize {
        match self {
            Self::Bytes100 => SMALL,
            Self::Bytes500 => 500,
            Self::Bytes2048 => 2 * 1024,
            Self::Alternating if row.is_multiple_of(2) => SMALL,
            Self::Alternating => LARGE,
            Self::Bytes65536 => 64 * 1024,
        }
    }

    fn sizes(self) -> &'static [usize] {
        match self {
            Self::Alternating => &[1_000, 8_000, 24_000, 64_000],
            Self::Bytes65536 => &[1_000, 8_000],
            _ => &[1_000, 8_000, 64_000],
        }
    }

    fn rows_per_fill_commit(self) -> usize {
        match self {
            Self::Bytes65536 => 32,
            Self::Alternating => 256,
            _ => 1_000,
        }
    }

    fn has_large(self) -> bool {
        self.len(1) >= LARGE
    }
}

#[derive(Clone, Copy, Debug)]
enum Schema {
    A,
    B,
}

impl Schema {
    fn create(self) -> &'static str {
        match self {
            Self::A => CREATE_A,
            Self::B => CREATE_B,
        }
    }
}

struct Fixture {
    shape: Shape,
    order: Order,
    ranks: Vec<usize>,
    positions: Vec<usize>,
}

impl Fixture {
    fn new(shape: Shape, order: Order, rows: usize) -> Self {
        let ranks = key_order(rows, order);
        let mut positions = vec![0; rows];
        for (position, &rank) in ranks.iter().enumerate() {
            positions[rank] = position;
        }
        Self {
            shape,
            order,
            ranks,
            positions,
        }
    }

    fn rows(&self) -> usize {
        self.ranks.len()
    }

    fn entry(&self, position: usize) -> Entry {
        Entry {
            key: body_key(self.ranks[position]),
            length: self.shape.len(position),
            pattern: position,
        }
    }

    fn entry_by_rank(&self, rank: usize) -> Entry {
        self.entry(self.positions[rank])
    }

    fn thin(&self, index: usize) -> Entry {
        Entry {
            key: key((self.rows() / 2 - 1) * 256 + 1 + index),
            length: 0,
            pattern: index,
        }
    }

    fn inserted(&self, index: usize, count: usize, length: usize) -> Entry {
        let anchor = (2 * index + 1) * self.rows() / (2 * count);
        Entry {
            key: key(anchor * 256 + 128),
            length,
            pattern: index,
        }
    }

    fn large_existing(&self) -> Vec<Entry> {
        (0..WINDOW)
            .map(|index| {
                if self.shape.has_large() {
                    let position = (2 * index + 1) * self.rows() / (2 * WINDOW);
                    self.entry(position | 1)
                } else {
                    Entry {
                        key: body_key(self.rows() + index),
                        length: LARGE,
                        pattern: index,
                    }
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct Entry {
    key: Key,
    length: usize,
    pattern: usize,
}

impl Entry {
    fn bytes(self) -> Vec<u8> {
        value(self.length, self.pattern)
    }

    fn binding(self) -> (Key, Vec<u8>) {
        (self.key, self.bytes())
    }
}

#[test]
#[ignore = "one-off schema reading fills and checkpoints every fixture"]
fn compare_store_schemas() {
    Meter::run(|meter| {
        verify_production_schema();
        verify_meter(meter);
        let root = tempfile::tempdir().unwrap();
        println!("SQLITE\t{}\t{PAGE_SIZE}", rusqlite::version());
        for shape in [
            Shape::Bytes100,
            Shape::Bytes500,
            Shape::Bytes2048,
            Shape::Alternating,
            Shape::Bytes65536,
        ] {
            for &rows in shape.sizes() {
                for order in [Order::Sequential, Order::Permuted] {
                    let fixture = Fixture::new(shape, order, rows);
                    for schema in [Schema::A, Schema::B] {
                        let path = root.path().join("base.sqlite");
                        read_fixture(meter, &path, schema, &fixture);
                        fs::remove_file(path).unwrap();
                    }
                }
            }
        }
    });
}

fn connect(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.busy_timeout(std::time::Duration::ZERO).unwrap();
    db.execute_batch(SETTINGS).unwrap();
    db
}

fn scalar<T: rusqlite::types::FromSql>(db: &Connection, sql: &str) -> T {
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn settle(db: &Connection) {
    let (busy, frames, checkpointed): (i64, i64, i64) = db
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!((busy, frames, checkpointed), (0, 0, 0));
}

fn close(db: Connection) {
    db.close().unwrap();
}

fn create(path: &Path, schema: Schema) -> Connection {
    let db = connect(path);
    assert_eq!(scalar::<i64>(&db, "PRAGMA page_size"), PAGE_SIZE as i64);
    assert_eq!(scalar::<i64>(&db, "PRAGMA auto_vacuum"), 0);
    db.execute_batch(schema.create()).unwrap();
    db.execute_batch(&format!(
        "PRAGMA application_id={APPLICATION_ID}; PRAGMA user_version=1"
    ))
    .unwrap();
    db.execute(
        PUT,
        params![RESERVED_PREFIX, &[0, 0, 0, 0, 0, 0, 0, 1, 0_u8]],
    )
    .unwrap();
    assert_eq!(scalar::<String>(&db, "PRAGMA journal_mode=WAL"), "wal");
    db
}

fn cold(path: &Path) -> Connection {
    let db = connect(path);
    assert_eq!(scalar::<String>(&db, "PRAGMA journal_mode"), "wal");
    assert_eq!(scalar::<i64>(&db, "PRAGMA page_size"), PAGE_SIZE as i64);
    assert_eq!(scalar::<i64>(&db, "PRAGMA mmap_size"), 0);
    db.execute_batch("PRAGMA shrink_memory").unwrap();
    db
}

fn verify_production_schema() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteDirectory::open_exclusive(dir.path(), 1).unwrap();
    SqliteDirectory.close(store).unwrap();
    let db = connect(&dir.path().join("store.sqlite"));
    let sql: String = scalar(&db, "SELECT sql FROM sqlite_schema WHERE name='kv'");
    assert_eq!(sql, CREATE_A);
    assert_eq!(scalar::<i64>(&db, "PRAGMA page_size"), PAGE_SIZE as i64);
    close(db);
}

fn verify_meter(meter: &Meter) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("verify.sqlite");
    let mut writer = create(&path, Schema::A);
    settle(&writer);
    let entry = Entry {
        key: body_key(0),
        length: LARGE,
        pattern: 0,
    };
    meter.reset();
    change(&mut writer, [entry.binding()], []);
    let (counts, _) = meter.take();
    let length = fs::metadata(path.with_file_name("verify.sqlite-wal"))
        .unwrap()
        .len();
    assert_eq!(counts.wal_write.bytes, length);
    assert_eq!(counts.wal_write.pages * (PAGE_SIZE + 24) + 32, length);
    assert!(counts.wal_write.pages >= 5);
    assert_eq!(counts.db_write.bytes, 0);
    let reader = cold(&path);
    meter.reset();
    assert_eq!(read(&reader, &entry.key), Some(entry.bytes()));
    let (counts, _) = meter.take();
    assert!(counts.wal_read.pages >= 4);
    assert!(counts.wal_read.bytes >= LARGE as u64);
    close(reader);
    meter.reset();
    settle(&writer);
    let (counts, _) = meter.take();
    assert!(counts.db_write.pages >= 5);
    assert_eq!(counts.db_write.bytes, counts.db_write.pages * PAGE_SIZE);
    close(writer);
}

fn fill(path: &Path, schema: Schema, fixture: &Fixture) -> u64 {
    let mut db = create(path, schema);
    change(
        &mut db,
        (0..WINDOW).map(|index| fixture.thin(index).binding()),
        [],
    );
    let chunk = fixture.shape.rows_per_fill_commit();
    for start in (0..fixture.rows()).step_by(chunk) {
        bound_wal(&db, path);
        let entries =
            (start..(start + chunk).min(fixture.rows())).map(|row| fixture.entry(row).binding());
        change(&mut db, entries, []);
    }
    settle(&db);
    assert_eq!(
        scalar::<i64>(&db, "SELECT count(*) FROM kv") as usize,
        fixture.rows() + WINDOW + 1
    );
    close(db);
    let size = fs::metadata(path).unwrap().len();
    assert!(size <= MAX_FILE_BYTES, "fixture exceeds the 1 GB cutoff");
    size
}

fn bound_wal(db: &Connection, path: &Path) {
    let name = path.file_name().unwrap().to_str().unwrap();
    if fs::metadata(path.with_file_name(format!("{name}-wal")))
        .unwrap()
        .len()
        > WAL_LIMIT
    {
        settle(db);
    }
}

fn read(db: &Connection, key: &[u8]) -> Option<Vec<u8>> {
    db.prepare_cached(GET)
        .unwrap()
        .query_row([key], |row| row.get(0))
        .optional()
        .unwrap()
}

fn change(
    db: &mut Connection,
    puts: impl IntoIterator<Item = (Key, Vec<u8>)>,
    deletes: impl IntoIterator<Item = Key>,
) {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    let mut epoch = read(&tx, RESERVED_PREFIX).unwrap();
    assert_eq!(epoch.len(), 9);
    epoch[8] ^= 1;
    {
        let mut put = tx.prepare_cached(PUT).unwrap();
        let mut delete = tx.prepare_cached(DELETE).unwrap();
        for (key, value) in puts {
            put.execute(params![key, value]).unwrap();
        }
        for key in deletes {
            assert_eq!(delete.execute([key]).unwrap(), 1);
        }
        put.execute(params![RESERVED_PREFIX, epoch]).unwrap();
    }
    tx.commit().unwrap();
}

fn read_fixture(meter: &Meter, path: &Path, schema: Schema, fixture: &Fixture) {
    let filled = fill(path, schema, fixture);
    let rows = fixture.rows();
    let present = fixture.entry(rows / 2 + 1);
    let absent = key((rows / 2 + 3) * 256 + 192);
    let middle = rows / 2;
    let adjacent: Vec<_> = (middle..middle + WINDOW)
        .map(|rank| fixture.entry_by_rank(rank))
        .collect();
    let scattered: Vec<_> = key_order(WINDOW, Order::Permuted)
        .into_iter()
        .map(|index| {
            let rank = (2 * index + 1) * rows / (2 * WINDOW);
            fixture.entry_by_rank(rank)
        })
        .collect();
    let arrival: Vec<_> = (middle..middle + WINDOW)
        .map(|row| fixture.entry(row))
        .collect();
    let thin: Vec<_> = (0..WINDOW).map(|index| fixture.thin(index)).collect();
    for (operation, target, answer) in [
        ("get-present", present.key, Some(present)),
        ("get-absent", absent, None),
    ] {
        let got = read_window(meter, path, schema, fixture, operation, |db| {
            read(db, &target)
        });
        assert_eq!(got, answer.map(Entry::bytes), "{operation}");
    }
    for (operation, entries) in [
        ("gather-adjacent", &adjacent),
        ("gather-scattered", &scattered),
        ("gather-arrival", &arrival),
    ] {
        let got = read_window(meter, path, schema, fixture, operation, |db| {
            let tx = db.unchecked_transaction().unwrap();
            let got = entries.iter().map(|entry| read(&tx, &entry.key)).collect();
            tx.commit().unwrap();
            got
        });
        assert_values(got, entries);
    }
    for (operation, entries, values) in [
        ("range-values", &adjacent, true),
        ("range-thin-keys", &thin, false),
        ("range-thin-values", &thin, true),
    ] {
        let got = read_window(meter, path, schema, fixture, operation, |db| {
            range(
                db,
                entries.first().unwrap().key,
                entries.last().unwrap().key,
                values,
            )
        });
        let expected: Vec<_> = entries
            .iter()
            .map(|entry| {
                let byte = (values && entry.length != 0).then_some((entry.pattern % 251 + 1) as u8);
                (entry.key, if values { entry.length } else { 0 }, byte, byte)
            })
            .collect();
        assert_eq!(got, expected, "{operation}");
    }

    if matches!(fixture.shape, Shape::Alternating) && rows == 24_000 {
        attribute_gets(meter, path, schema, fixture, present, absent);
    }

    let large = fixture.large_existing();
    let overwritten = large[WINDOW / 2];
    let overwrite = Entry {
        pattern: overwritten.pattern + 1,
        ..overwritten
    };
    let mut removed: Vec<_> = large.iter().map(|entry| entry.key).collect();
    removed.sort_unstable();
    for (operation, puts, deletes, needs_large) in [
        (
            "put-1-small",
            vec![fixture.inserted(0, 1, SMALL)],
            vec![],
            false,
        ),
        (
            "put-1000-small",
            (0..1000)
                .map(|i| fixture.inserted(i, 1000, SMALL))
                .collect(),
            vec![],
            false,
        ),
        (
            "put-64-large",
            (0..WINDOW)
                .map(|i| fixture.inserted(i, WINDOW, LARGE))
                .collect(),
            vec![],
            false,
        ),
        ("overwrite-1-large", vec![overwrite], vec![], true),
        ("delete-64-large", vec![], removed, true),
    ] {
        let initial = if needs_large && !fixture.shape.has_large() {
            &large[..]
        } else {
            &[]
        };
        let (counts, elapsed) = write_window(
            meter,
            path,
            operation,
            &puts,
            &deletes,
            initial,
            fixture.entry(0),
        );
        print_io(schema, fixture, operation, counts, elapsed);
    }

    let db = cold(path);
    let free_before = scalar::<i64>(&db, "PRAGMA freelist_count");
    close(db);
    let after = delete_half(path, fixture);
    println!(
        "SIZE\t{schema:?}\t{:?}\t{:?}\t{rows}\t{filled}\t{}\t{free_before}\t{}",
        fixture.shape, fixture.order, after.0, after.1
    );
}

fn assert_values(got: Vec<Option<Vec<u8>>>, expected: &[Entry]) {
    assert_eq!(got.len(), WINDOW);
    for (got, entry) in got.into_iter().zip(expected) {
        assert_eq!(got, Some(entry.bytes()));
    }
}

type RangeEntry = (Key, usize, Option<u8>, Option<u8>);

fn range(db: &Connection, first: Key, last: Key, values: bool) -> Vec<RangeEntry> {
    let sql = if values { RANGE_VALUES } else { RANGE_KEYS };
    let mut statement = db.prepare_cached(sql).unwrap();
    let mut cursor = statement
        .query(params![
            first,
            last,
            RESERVED_PREFIX,
            true,
            true,
            WINDOW as i64
        ])
        .unwrap();
    let mut entries = Vec::new();
    while let Some(row) = cursor.next().unwrap() {
        let key: Key = row
            .get_ref(0)
            .unwrap()
            .as_blob()
            .unwrap()
            .try_into()
            .unwrap();
        let value = if values {
            row.get_ref(1).unwrap().as_blob().unwrap()
        } else {
            &[]
        };
        entries.push((
            key,
            value.len(),
            value.first().copied(),
            value.last().copied(),
        ));
    }
    entries
}

fn read_window<T>(
    meter: &Meter,
    path: &Path,
    schema: Schema,
    fixture: &Fixture,
    operation: &str,
    run: impl FnOnce(&Connection) -> T,
) -> T {
    let db = cold(path);
    meter.reset();
    let start = Instant::now();
    let result = run(&db);
    let elapsed = milliseconds(start);
    let (counts, _) = meter.take();
    assert_eq!(counts.wal_read.pages, 0, "settled fixture");
    assert_eq!(counts.db_write.bytes + counts.wal_write.bytes, 0);
    assert!(
        counts.db_read.pages > 0,
        "{operation} did not reach the VFS"
    );
    print_io(schema, fixture, operation, counts, elapsed);
    close(db);
    result
}

fn write_window(
    meter: &Meter,
    base: &Path,
    operation: &str,
    puts: &[Entry],
    deletes: &[Key],
    initial: &[Entry],
    control: Entry,
) -> (Counts, f64) {
    let path = base.with_file_name("write.sqlite");
    fs::copy(base, &path).unwrap();
    if !initial.is_empty() {
        let mut db = cold(&path);
        change(&mut db, initial.iter().copied().map(Entry::binding), []);
        settle(&db);
        close(db);
    }

    let mut db = cold(&path);
    let bindings: Vec<_> = puts.iter().copied().map(Entry::binding).collect();
    meter.reset();
    let start = Instant::now();
    change(&mut db, bindings, deletes.iter().copied());
    let elapsed = milliseconds(start);
    let (counts, _) = meter.take();
    assert!(counts.wal_write.pages > 0);
    assert_eq!(
        counts.db_write.bytes, 0,
        "{operation} checkpointed inside commit"
    );
    let wal_size = fs::metadata(path.with_file_name("write.sqlite-wal"))
        .unwrap()
        .len();
    assert!(counts.wal_write.bytes >= wal_size);
    assert!(counts.wal_write.pages >= (wal_size - 32) / (PAGE_SIZE + 24));
    settle(&db);
    close(db);

    let db = cold(&path);
    for entry in puts {
        assert_eq!(read(&db, &entry.key), Some(entry.bytes()));
    }
    for key in deletes {
        assert_eq!(read(&db, key), None);
    }
    assert_eq!(read(&db, &control.key), Some(control.bytes()));
    close(db);
    fs::remove_file(path).unwrap();
    (counts, elapsed)
}

fn delete_half(path: &Path, fixture: &Fixture) -> (u64, i64) {
    let mut db = cold(path);
    for start in (0..fixture.rows()).step_by(512) {
        bound_wal(&db, path);
        let mut keys: Vec<_> = (start..(start + 512).min(fixture.rows()))
            .filter(|row| row % 4 < 2)
            .map(|row| fixture.entry(row).key)
            .collect();
        keys.sort_unstable();
        change(&mut db, [], keys);
    }
    settle(&db);
    assert_eq!(
        scalar::<i64>(&db, "SELECT count(*) FROM kv") as usize,
        fixture.rows() / 2 + WINDOW + 1
    );
    let free = scalar(&db, "PRAGMA freelist_count");
    close(db);
    (fs::metadata(path).unwrap().len(), free)
}

fn print_io(schema: Schema, fixture: &Fixture, operation: &str, io: Counts, ms: f64) {
    println!(
        "IO\t{schema:?}\t{:?}\t{:?}\t{}\t{operation}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{ms:.3}",
        fixture.shape,
        fixture.order,
        fixture.rows(),
        io.db_read.pages,
        io.db_read.bytes,
        io.wal_read.pages,
        io.wal_read.bytes,
        io.db_write.pages,
        io.db_write.bytes,
        io.wal_write.pages,
        io.wal_write.bytes,
    );
}

fn attribute_gets(
    meter: &Meter,
    path: &Path,
    schema: Schema,
    fixture: &Fixture,
    present: Entry,
    absent: Key,
) {
    let db = cold(path);
    let sql = match schema {
        Schema::A => "SELECT rootpage FROM sqlite_schema WHERE name='kv'",
        Schema::B => "SELECT rootpage FROM sqlite_schema WHERE name='sqlite_autoindex_kv_1'",
    };
    let root: u32 = scalar(&db, sql);
    close(db);

    let targets = [("present", present.key), ("absent", absent)]
        .into_iter()
        .chain([1, 2, 3, 5, 6, 7].into_iter().flat_map(|i| {
            let row = fixture.rows() * i / 8 + 1;
            [
                ("present", fixture.entry(row).key),
                ("absent", key(row * 256 + 192)),
            ]
        }));
    for (case, key) in targets {
        let search = super::search::read_search(path, root, &key);
        let db = cold(path);
        meter.reset();
        meter.trace_db_pages();
        let result = read(&db, &key);
        let (counts, trace) = meter.take();
        close(db);
        assert_eq!(result.is_some(), case == "present");
        assert_eq!(result.is_some(), search.found);
        assert_eq!(counts.db_read.pages as usize, trace.len());
        assert_eq!(counts.wal_read.pages, 0);
        let attribution = search.attribute(&trace);
        if matches!(schema, Schema::A) {
            assert_eq!(
                attribution.other,
                trace.iter().filter(|&&page| page == 1).count()
            );
            assert_eq!(attribution.other_cell_pages, search.other_chain_pages());
        }
        println!(
            "SEEK\t{schema:?}\t{:?}\t{case}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            fixture.order,
            u64::from_be_bytes(key[8..16].try_into().unwrap()),
            search.compared,
            search.spilled,
            trace.len(),
            attribution.tree,
            attribution.other_cell_pages,
            attribution.found_cell_pages,
            attribution.other,
            search.other_chain_pages(),
        );
    }
}
