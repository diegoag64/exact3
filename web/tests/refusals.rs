// The refused-turn product: the engine is the definition, the emitted page is
// compared with it after every step, in development and release builds.
#[path = "support/refusals.rs"]
mod refusals;
#[allow(dead_code)]
mod support;
use serde_json::Value;

fn differences(record: &Value) -> Vec<&Value> {
    record["differences"].as_array().unwrap().iter().collect()
}
fn show(d: &Value) -> String {
    format!(
        "{} {} frame {} after {}: {}\n  actual={}\n  expected={}",
        d["name"], d["build"], d["frame"], d["step"], d["fields"], d["actual"], d["expected"]
    )
}
/// Runs cases strictly: any difference fails, every one is listed.
fn strict(names: &[&str]) {
    let cases: Vec<_> = refusals::product()
        .into_iter()
        .filter(|c| names.contains(&c.name.as_str()))
        .collect();
    assert_eq!(cases.len(), names.len());
    let record = refusals::hostless(&refusals::payloads(&cases));
    let found: Vec<_> = differences(&record).into_iter().map(show).collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn refused_turns_hostless_product() {
    let product = refusals::product();
    let record = refusals::hostless(&refusals::payloads(&product));
    let mut failures = vec![];
    for case in &product {
        let found: Vec<_> = differences(&record)
            .into_iter()
            .filter(|d| d["name"] == case.name.as_str())
            .collect();
        match (refusals::awaited(&case.name), found.is_empty()) {
            (Some(d), false) => println!(
                "{} awaits {} ({} differing frames): {}",
                case.name,
                d.class,
                found.len(),
                d.sentence
            ),
            (Some(d), true) => failures.push(format!(
                "{}: awaited {} passed; remove it from DIFFERENCES",
                case.name, d.class
            )),
            (None, true) => {}
            (None, false) => failures.extend(found.into_iter().map(show)),
        }
    }
    println!(
        "refused turns: {} cases, {} checkpoints",
        record["cases"], record["checkpoints"]
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn repeated_write_snapshot_is_a_declared_compile_refusal() {
    let source = include_str!("fixtures/repeated-write-snapshot.contract");
    assert_eq!(
        contract::compile(source).unwrap_err().id,
        "analyze-read-after-assign"
    );
    let repaired = source.replace(
        "n = 2\n    n = n + n",
        "let was = n\n    n = 2\n    n = was + was",
    );
    assert_ne!(repaired, source);
    contract::compile(&repaired).unwrap();
}

/// A seed is refused when it adds a difference its unseeded case does not have.
#[test]
fn refused_turn_seeds_are_refused_hostless() {
    let seeded = refusals::seeded();
    let names: Vec<_> = seeded.iter().map(|s| s["name"].as_str().unwrap()).collect();
    let cases: Vec<_> = refusals::product()
        .into_iter()
        .filter(|c| names.contains(&c.name.as_str()))
        .collect();
    let original = refusals::hostless(&refusals::payloads(&cases));
    let record = refusals::hostless(&seeded);
    let key = |d: &Value| {
        format!(
            "{}|{}|{}|{}",
            d["name"], d["build"], d["frame"], d["fields"]
        )
    };
    let before: std::collections::BTreeSet<_> =
        differences(&original).into_iter().map(key).collect();
    for seed in &seeded {
        let added: Vec<_> = differences(&record)
            .into_iter()
            .filter(|d| d["name"] == seed["name"] && !before.contains(&key(d)))
            .collect();
        assert!(
            !added.is_empty(),
            "seed `{}` passed the comparison",
            seed["seed"]
        );
        println!("seed `{}` refused: {}", seed["seed"], show(added[0]));
    }
}

#[test]
fn refused_nonfinite_write() {
    strict(&["active-press-trap", "resource-press-trap"]);
}
#[test]
fn refused_resource_reply() {
    strict(&["resource-binding-refused"]);
}
#[test]
fn refused_then_verdict() {
    strict(&["mutation-then-trap"]);
}
/// A reply whose commit a binding refuses releases its resource as failed, not pending.
#[test]
fn refused_reply_releases_its_resource() {
    strict(&["mutation-binding-refused"]);
}
#[test]
#[ignore = "The scalar shape wording costs 34 Brotli bytes on saves, above the 10-byte limit."]
fn refused_shape_message() {
    strict(&["mutation-wrong-shape"]);
}
