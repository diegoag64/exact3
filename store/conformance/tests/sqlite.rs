#![cfg(not(target_arch = "wasm32"))]

use exact_store_conformance::drive;
use exact_store_sqlite::SqliteDirectory;

#[test]
fn sqlite_against_reference() {
    sqlite_seeds(8);
}

#[test]
#[ignore = "the hourly store conformance unit"]
fn hourly_sqlite_against_reference() {
    sqlite_seeds(200);
}

fn sqlite_seeds(seeds: u64) {
    let temp = tempfile::tempdir().unwrap();
    std::thread::scope(|scope| {
        let shards: Vec<_> = (0..4)
            .map(|shard| {
                let root = temp.path();
                scope.spawn(move || {
                    (shard..seeds).step_by(4).try_for_each(|seed| {
                        drive(&SqliteDirectory, &root.join(seed.to_string()), seed, 400)
                    })
                })
            })
            .collect();
        for shard in shards {
            shard
                .join()
                .unwrap()
                .unwrap_or_else(|difference| panic!("{difference}"));
        }
    });
    println!(
        "SQLite: {seeds} seeds, {} generated and {} scripted steps",
        seeds * 400,
        seeds * 4
    );
}

#[path = "sqlite/side_values.rs"]
mod side_values;

#[test]
fn sqlite_side_values_against_reference() {
    let temp = tempfile::tempdir().unwrap();
    for exclusive in [false, true] {
        for seed in [0, 1] {
            side_values::drive(
                &temp.path().join(format!("{exclusive}-{seed}")),
                seed,
                exclusive,
            );
        }
    }
}
