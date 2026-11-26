use std::ops::Bound;
use std::time::Instant;

use exact_store_api::{Batch, Durability, Operation, Range, Store, StoreDirectory};
use exact_store_sqlite::SqliteDirectory;

use super::meter::Meter;
use super::{body_key, key_order, milliseconds, scattered, value, Key, Order, LARGE, SMALL};

const SIZES: [usize; 3] = [1_000, 8_000, 64_000];
const MAX_FIXED_PAGES: u64 = 8;

// Charge eight overflow chains per large result on ordered keys and 32 on
// permuted keys, with four pages per 16 KiB chain. The mixed gather always
// requests as many small values as large ones; both are charged to this budget.
fn pages_per_large_value(order: Order) -> u64 {
    match order {
        Order::Sequential => 32,
        Order::Permuted => 128,
    }
}

#[test]
#[ignore = "fills six SQLite stores for the hourly cold-read law"]
fn current_schema_bounds_cold_large_reads_and_refuses_a_seeded_scan() {
    let mut failures = Vec::new();
    Meter::run(|meter| {
        for order in [Order::Sequential, Order::Permuted] {
            for rows in SIZES {
                let dir = tempfile::tempdir().unwrap();
                let ranks = key_order(rows, order);
                fill(dir.path(), &ranks);

                let gather = scattered(rows);
                for (operation, targets) in [
                    ("get", [rows / 2 + 1].as_slice()),
                    ("gather", gather.as_slice()),
                ] {
                    for scan in [false, true] {
                        let exceeded =
                            exceeds(meter, dir.path(), &ranks, order, operation, targets, scan);
                        if exceeded != scan {
                            failures.push(format!(
                                "{order:?} {rows} rows {operation}: scan={scan}, exceeded={exceeded}"
                            ));
                        }
                    }
                }
            }
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn fill(path: &std::path::Path, ranks: &[usize]) {
    let mut store = SqliteDirectory::open_exclusive(path, 1).unwrap();
    // Batches use at most about 2.2 MiB of the store's batch allowance.
    for batch in (0..ranks.len()).step_by(256) {
        let entries = (batch..(batch + 256).min(ranks.len()))
            .map(|row| Operation::Put(body_key(ranks[row]).to_vec(), body(row)));
        store
            .commit(&Batch::new(entries).unwrap(), Durability::Strict)
            .unwrap();
    }
    assert!(!store.maintain().unwrap());
    SqliteDirectory.close(store).unwrap();
}

fn exceeds(
    meter: &Meter,
    path: &std::path::Path,
    ranks: &[usize],
    order: Order,
    operation: &str,
    targets: &[usize],
    scan: bool,
) -> bool {
    let rows = ranks.len();
    let store = SqliteDirectory::open_exclusive(path, 1).unwrap();
    let keys: Vec<Key> = targets.iter().map(|&row| body_key(ranks[row])).collect();
    let keys: Vec<&[u8]> = keys.iter().map(Key::as_slice).collect();
    meter.reset();
    let start = Instant::now();
    if scan {
        let mut visited = 0;
        let mut bytes = 0;
        store
            .range(
                Range {
                    lo: Bound::Unbounded,
                    hi: Bound::Unbounded,
                    limit: rows + 1,
                    reverse: false,
                },
                &mut |_, value| {
                    visited += 1;
                    bytes += value.len();
                    true
                },
            )
            .unwrap();
        assert_eq!(visited, rows);
        assert_eq!(bytes, rows / 2 * (SMALL + LARGE));
    }
    let values = if operation == "get" {
        vec![store.get(keys[0]).unwrap()]
    } else {
        store.get_many(&keys).unwrap()
    };
    let elapsed = milliseconds(start);
    let (io, _) = meter.take();
    assert_eq!(values.len(), keys.len());
    let mut large = 0;
    for (entry, &row) in values.into_iter().zip(targets) {
        let entry = entry.unwrap();
        assert_eq!(entry, body(row));
        large += u64::from(entry.len() == LARGE);
    }
    assert!(large > 0);
    assert_eq!(io.wal_read.pages, 0, "settled fixture");
    assert_eq!(
        io.db_write.bytes + io.wal_write.bytes,
        0,
        "read mutated storage"
    );
    let pages = io.db_read.pages;
    let bound = MAX_FIXED_PAGES + pages_per_large_value(order) * large;
    println!(
        "LAW\t{scan}\t{order:?}\t{rows}\t{operation}\t{large}\t{pages}\t{bound}\t{elapsed:.3}"
    );
    if pages > bound {
        println!("cold {operation} over {rows} {order:?} rows reads {pages} pages, above {bound}");
    }
    SqliteDirectory.close(store).unwrap();
    pages > bound
}

fn body(row: usize) -> Vec<u8> {
    value(if row.is_multiple_of(2) { SMALL } else { LARGE }, row)
}
