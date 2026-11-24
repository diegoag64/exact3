//! Item 12: the checker's work is counted, and grows in proportion to the text
//! (LLP 1177.010 W10, LLP 1183.004 K15). Each count (tokens, values, probes of
//! keys and names, nodes walked, characters nearest names compared) is read at
//! two sizes eight times apart, for each thing an author can make large: parts,
//! rows and includes; listed types; values nested to the ceiling; failed
//! references; and diamonds of includes.

mod common;

use common::*;
use exact_game_core::authoring::{describe, Node, Role, Tool};
use exact_game_core::data::fnv1a;
#[cfg(debug_assertions)]
use exact_game_scene_text::Seed;
use exact_game_scene_text::{Desc, Work, VALUE_NESTING};

/// The bound, stated before any run: at eight times the text, each count is
/// between 7.5 and 8.25 times its count at the smaller size. The prefabs every
/// size shares are what keeps it under eight.
const LOW: f64 = 7.5;
const HIGH: f64 = 8.25;

/// Lantern Field's prefabs; a scene of `n` lanterns; a table of `n` rows; and
/// `n` prefabs of two keyed entities.
fn generated(n: usize) -> String {
    let field = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/lantern-field/content/field.scene"
    ))
    .expect("Lantern Field's scene");
    let prefabs = &field[..field.find("scene field").expect("its scene")];
    let mut text = format!("{prefabs}scene many\n");
    for i in 0..n {
        let (x, y) = (i % 100, i / 100);
        text.push_str(&format!(
            "  use lantern lantern.{i} {{ at: ({x}.5, -{y}.25, 0) }}\n"
        ));
    }
    text.push_str("table of Tuning\n");
    for i in 0..n {
        text.push_str(&format!("  r{i} {{ round: {i}s, relight: 1s, bell_cooldown: 4s, bell_radius: 8, sense_radius: 13 }}\n"));
    }
    for i in 0..n {
        text.push_str(&format!(
            "prefab p{i}\n  entity\n    entity a\n    entity b\n"
        ));
    }
    text
}

fn work(by: By, n: usize) -> Work {
    let v = by.one(&lantern_field(), "many.scene", &generated(n));
    assert_eq!(v.report(), "");
    v.work
}

/// The probe's description with `n` more row types listed, each a record of its
/// own (`m{i}::Row{i}`), and `n` tables, one of each.
fn listed(by: By, n: usize) -> Work {
    let mut d = describe::<ProbeGame, Listed>().expect("eligible");
    let row = d
        .tools
        .iter()
        .find(|t| t.role == Role::Row)
        .expect("a row type")
        .node;
    let Node::Record(_, _, form, members) = d.nodes[row as usize].clone() else {
        panic!("a record")
    };
    let mut text = String::new();
    for i in 0..n {
        let name = format!("Row{i}");
        let id = fnv1a(name.as_bytes());
        let names = vec![name.clone(), name.clone()];
        d.nodes.push(Node::Record(id, names, form, members.clone()));
        let node = d.nodes.len() as u32 - 1;
        let path = format!("m{i}::{name}");
        d.tools.push(Tool {
            role: Role::Row,
            node,
            path,
        });
        text.push_str(&format!("table of {name}\n  a {{ n: {i}, tags: [] }}\n"));
    }
    let desc = Desc::read(&d.export()).expect("it reads");
    let v = by.one(&desc, "listed.scene", &text);
    assert_eq!(v.report(), "");
    v.work
}

/// `n` entities each holding a value nested to the ceiling.
fn nested(by: By, n: usize) -> Work {
    let depth = VALUE_NESTING as usize - 1;
    let value = format!("{}0{}", "some(".repeat(depth), ")".repeat(depth));
    let mut text = String::from("scene s\n");
    for _ in 0..n {
        text.push_str(&format!("  entity\n    Deep {{ v: {value} }}\n"));
    }
    let v = by.one(&probe(), "nested.scene", &text);
    assert_eq!(v.report(), "");
    v.work
}

/// A scene of `n` keyed entities and `n` references to keys it does not hold:
/// one in eight a key with one letter more, near every key; the rest three
/// letters longer than any key, near none.
fn failed(by: By, n: usize) -> Work {
    let mut text = String::from("scene s\n");
    for i in 0..n {
        let to = match i % 8 {
            0 => format!("k{i}x"),
            _ => format!("q{i}xyz"),
        };
        text.push_str(&format!("  entity k{i}\n    Aim {{ at: @{to} }}\n"));
    }
    let v = by.one(&probe(), "failed.scene", &text);
    assert_eq!(v.diagnostics.len(), n);
    assert!(v.diagnostics.iter().all(|d| d.fault.id == "K-ref"));
    v.work
}

/// `n / 16` copies of four doublings of a keyed entity: diamonds of includes,
/// each copy's top making sixteen entities, well inside the expansion ceiling.
fn diamonds(by: By, n: usize) -> Work {
    let mut text = String::new();
    for c in 0..n / 16 {
        text.push_str(&format!("scene c{c}d0\n  entity x\n"));
        for k in 1..=4 {
            text.push_str(&format!(
                "scene c{c}d{k}\n  use c{c}d{} a\n  use c{c}d{} b\n",
                k - 1,
                k - 1
            ));
        }
    }
    let v = by.one(&probe(), "diamonds.scene", &text);
    assert_eq!(v.report(), "");
    v.work
}

/// Each workload's counts at 1,250 and at 10,000, each in the bound; a count
/// that is zero at both sizes is not read.
fn in_proportion_for(by: By, name: &str, load: fn(By, usize) -> Work) {
    let (small, large) = (load(by, 1_250), load(by, 10_000));
    let counts = |w: Work| [w.tokens, w.values, w.probes, w.nodes, w.near];
    let names = ["tokens", "values", "probes", "nodes", "near"];
    for (count, (a, b)) in names
        .iter()
        .zip(counts(small).into_iter().zip(counts(large)))
    {
        if a == 0 && b == 0 {
            continue;
        }
        let ratio = b as f64 / a as f64;
        println!("{name}: {count}: {a} at 1,250, {b} at 10,000: {ratio:.3}");
        assert!(
            (LOW..=HIGH).contains(&ratio),
            "{name}: {count} grows {ratio:.2} times"
        );
    }
}

fn in_proportion(by: By) {
    in_proportion_for(by, "lanterns, rows and prefabs", work);
}

#[test]
fn work_grows_in_proportion_to_the_text() {
    in_proportion(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_12_linear_key_scan_is_refused() {
    refuses(Seed::LinearKeyScan, in_proportion);
}

fn listed_in_proportion(by: By) {
    in_proportion_for(by, "listed types", listed);
}

#[test]
fn listed_types_cost_in_proportion() {
    listed_in_proportion(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_8_list_rebuilt_is_refused() {
    refuses(Seed::ListRebuilt, listed_in_proportion);
}

#[test]
fn nesting_at_the_ceiling_costs_in_proportion() {
    in_proportion_for(PLAIN, "values nested to the ceiling", nested);
}

fn failed_in_proportion(by: By) {
    in_proportion_for(by, "failed references", failed);
}

#[test]
fn failed_references_cost_in_proportion() {
    failed_in_proportion(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_8_near_unbounded_is_refused() {
    refuses(Seed::NearUnbounded, failed_in_proportion);
}

#[test]
fn diamonds_of_includes_cost_in_proportion() {
    in_proportion_for(PLAIN, "diamonds of includes", diamonds);
}
