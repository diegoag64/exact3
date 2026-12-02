//! Tables read by key (LLP 1183.004 K8, K21; §8 lane 4): `get`, `require` and
//! `each` in authored order; `require` of a missing key fails naming the table
//! and the key, and the nearest key where the key texts beside the bundle were
//! given; §7's law: `get` decodes one row and compares at most ⌈log₂ rows⌉ + 1
//! keys, at 1,000 and 8,000 rows, and a scan of the keys is refused.

#![cfg(not(target_arch = "wasm32"))]
use crate::probe;

use exact_game_core::data::fnv1a;
use exact_game_core::Sim;
use exact_game_scene::{key_texts, KeyId, Scenes};
use probe::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn scenes(sim: &Sim) -> Scenes {
    sim.world().resource::<Scenes>().clone()
}

#[test]
fn a_tables_rows_are_read_by_key_and_in_authored_order() {
    let (source, digest) = source(TEXT);
    let sim = start::<0>(&source, digest);
    let scenes = scenes(&sim);
    let tables = scenes.tables();
    assert_eq!(tables.get::<Row>("a"), Some(Row { level: 1 }));
    assert_eq!(tables.get::<Row>("d"), None);
    assert_eq!(tables.require::<Row>("c"), Row { level: 3 });
    let mut each = Vec::new();
    tables.each::<Row>(|key, row| each.push((key, row.level)));
    let id = |k: &str| KeyId(fnv1a(k.as_bytes()));
    assert_eq!(each, [(id("b"), 2), (id("a"), 1), (id("c"), 3)]);
}

fn missing(scenes: &Scenes, key: &str) -> String {
    let refused = catch_unwind(AssertUnwindSafe(|| scenes.tables().require::<Row>(key)));
    *refused
        .expect_err("a missing row")
        .downcast::<String>()
        .unwrap()
}

#[test]
fn a_missing_row_is_refused_naming_the_table_the_key_and_the_nearest() {
    let (source, digest) = source(TEXT);
    let sim = start::<0>(&source, digest);
    let scenes = scenes(&sim);
    let alone = missing(&scenes, "aa");
    assert!(
        alone.contains("`spawn.Row`") && alone.contains("`aa`"),
        "{alone}"
    );
    assert!(!alone.contains("nearest"), "{alone}");
    assert!(!scenes.name_keys(b"not texts"));
    // The texts beside the bundle hold every key; only the table's are offered.
    assert!(scenes.name_keys(&key_texts(digest, ["lamp", "rich.1", "b", "a", "c"])));
    assert!(!scenes.name_keys(&key_texts(digest, ["a"])), "given once");
    let near = missing(&scenes, "aa");
    assert!(
        near.ends_with("has no row `aa`; nearest `a`; ask for a row the table holds, or write it"),
        "{near}"
    );
    // A tie goes to the first in text order; past two edits, none is offered.
    assert!(missing(&scenes, "d").contains("nearest `a`"));
    assert!(!missing(&scenes, "lampx").contains("nearest"));
}

/// The table law at `n` rows: each `get` decodes one row, and compares at most
/// ⌈log₂ n⌉ + 1 keys. Gives the most keys one `get` compared.
#[cfg(debug_assertions)]
fn law<const SEED: u8>(n: usize) -> Result<u64, String> {
    let mut text = String::from("table of Row\n");
    for i in 0..n {
        text += &format!("  k.{i} {{ level: {} }}\n", i % 200);
    }
    let (source, digest) = source(&text);
    let sim = start::<SEED>(&source, digest);
    let scenes = scenes(&sim);
    let bound = (n as f64).log2().ceil() as u64 + 1;
    let mut most = 0;
    for i in (0..n).step_by(n / 16) {
        let before = scenes.work();
        let row = scenes.tables().get::<Row>(&format!("k.{i}"));
        let after = scenes.work();
        assert_eq!(
            row,
            Some(Row {
                level: (i % 200) as u8
            })
        );
        let compared = after.compared - before.compared;
        if after.decoded - before.decoded != 1 || compared > bound {
            return Err(format!(
                "{n} rows: decoded {}, compared {compared} past {bound}",
                after.decoded - before.decoded
            ));
        }
        most = most.max(compared);
    }
    Ok(most)
}

#[cfg(debug_assertions)]
#[test]
fn a_get_decodes_one_row_and_compares_a_logarithm_of_keys() {
    for n in [1_000, 8_000] {
        let most = law::<0>(n).unwrap();
        println!("{n} rows: at most {most} keys compared");
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_keys_found_by_a_scan_are_refused() {
    let refused = law::<13>(8_000).expect_err("a scan of 8,000 keys");
    println!("{refused}");
}
