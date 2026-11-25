use super::*;
use serde_json::{json, Value as Json};
use sha2::{Digest, Sha256};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(super) struct DuoData {
    draws: Option<Rc<Cell<usize>>>,
    size: Option<usize>,
    repeat_feed: bool,
}

// The evaluator projects the unit constructor and source match from the release module.
#[allow(non_upper_case_globals)]
pub(super) const DuoData: DuoData = DuoData {
    draws: None,
    size: None,
    repeat_feed: false,
};

impl DuoData {
    pub(super) fn rng(&self, state: u32) -> Lcg<MULTIPLIER> {
        Lcg {
            state,
            draws: self.draws.clone().unwrap_or_default(),
        }
    }

    pub(super) fn size(&self, full: usize) -> usize {
        self.size.unwrap_or(full)
    }

    pub(super) fn seed_feed(&self, rows: usize) {
        if self.repeat_feed {
            let _ = feed(&mut self.rng(669), rows);
        }
    }
}

const REFERENCE: [(&str, usize, &str); 6] = [
    (
        "arrangementSupport",
        1,
        "9c9729d235cfd4897778afaf5651db6b7e91ca68f8c5d052d66de5e09734d668",
    ),
    (
        "items",
        24,
        "a0445252987406df93d831de089c9a784587802b851e3c916f5c138bee0f5491",
    ),
    (
        "imageRows",
        0,
        "4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945",
    ),
    (
        "document",
        155,
        "1cf0a7836b92d47d00d3a81a17ca16b1be11911a07c931b897f8dc2dc65bda2d",
    ),
    (
        "feed",
        200,
        "d4a3484287bdd41d9f9e2d64b7f5253788b6530e8b38e329b1dbc21cf60c18e6",
    ),
    (
        "keyboardRows",
        40,
        "2dd67c59b3bba70bd887562aeecb91846cebc6cc3dac6e74ec7a30fd583cfcdc",
    ),
];

// Reference: Bun JSON.stringify of each answer after sorting object keys
// in ascending order at every depth. Keep array order, encode the integer
// IDs as decimal, and hash the UTF-8 bytes without whitespace or a newline.
// Count each document block as a row and the arrangement record as one row.
fn canonical(value: &Value, orders: &[Json]) -> Json {
    match value {
        Value::List(rows) => Json::Array(rows.iter().map(|row| canonical(row, orders)).collect()),
        Value::Record(fields) => {
            let names = orders[0].as_array().unwrap();
            assert_eq!(names.len(), fields.len());
            let mut object = std::collections::BTreeMap::new();
            for (index, (name, field)) in names.iter().zip(fields.iter()).enumerate() {
                let name = name.as_str().unwrap();
                let order = if name == "blocks" {
                    &orders[index + 1..]
                } else {
                    &[]
                };
                assert!(object.insert(name, canonical(field, order)).is_none());
            }
            json!(object)
        }
        Value::Bool(value) => json!(value),
        Value::Number(value) => {
            let integer = *value as u32;
            assert_eq!(*value, f64::from(integer));
            json!(integer)
        }
        text => json!(text.as_str().unwrap()),
    }
}

fn check(source: &str, value: Value, count: usize, digest: &str) -> Vec<String> {
    let Value::Record(wrapped) = value else {
        panic!("{source} must carry field order")
    };
    let [orders, answer] = wrapped.as_ref() else {
        panic!("{source} must carry a named answer")
    };
    let orders = canonical(orders, &[]);
    let expected_orders = match source {
        "arrangementSupport" => json!([["available"]]),
        "items" => json!([["id", "title", "summary", "body"]]),
        "imageRows" => json!([["id", "asset", "caption"]]),
        "document" => json!([["blocks"], ["id", "text"]]),
        "feed" => json!([["id", "who", "body"]]),
        "keyboardRows" => json!([["id"]]),
        _ => unreachable!(),
    };
    assert_eq!(orders, expected_orders, "{source}");
    let answer = canonical(answer, orders.as_array().unwrap());
    let rows = match source {
        "document" => answer["blocks"].as_array().unwrap().len(),
        "arrangementSupport" => 1,
        _ => answer.as_array().unwrap().len(),
    };
    let mut failures = Vec::new();
    if rows != count {
        failures.push(format!(
            "{source} row count: expected {count}, received {rows}"
        ));
    }
    let mut text = |field: &str, expected: &str, actual: &Json| {
        if actual.as_str() != Some(expected) {
            failures.push(format!(
                "{source} {field}: expected {expected:?}, received {actual}"
            ));
        }
    };
    match source {
        "items" => {
            text("first title", "The division region", &answer[0]["title"]);
            text("first summary", "Padding commit tab tab continuous layout sheet border list.", &answer[0]["summary"]);
        }
        "feed" => text("last body", concat!(
            "Right book offset fold contract segment hinge padding contract height image scroll posture column column. ",
            "Segment frame runner panel scale book draft keyboard contract cache clock layout posture cache closed row."
        ), &answer[rows.saturating_sub(1)]["body"]),
        _ => {}
    }
    let actual = format!("{:x}", Sha256::digest(serde_json::to_vec(&answer).unwrap()));
    if actual != digest {
        failures.push(format!(
            "{source} SHA-256: expected {digest}, received {actual}"
        ));
    }
    failures
}

#[test]
fn answers_match_the_bun_reference() {
    let mut failures = Vec::new();
    let mut data = DuoData::default();
    for (source, count, digest) in REFERENCE {
        match data.query(source, &[]) {
            Ok(answer) => failures.extend(check(source, answer, count, digest)),
            Err(error) => failures.push(format!("{source}: {error:?}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn seeded_multiplier_changes_the_reference_text() {
    let (source, count, digest) = REFERENCE[1];
    let changed = answer(&[], &[&["id", "title", "summary", "body"]], || {
        items(
            &mut Lcg::<{ MULTIPLIER + 1 }> {
                state: 1076,
                draws: Rc::default(),
            },
            &TITLES,
        )
    })
    .unwrap();
    let failures = check(source, changed, count, digest);
    assert_eq!(failures.len(), 2, "{failures:?}");
    assert!(failures[0].starts_with("items first summary:"));
    assert!(failures[1].starts_with("items SHA-256:"));
    eprintln!("{}", failures.join("\n"));
}

#[test]
fn seeded_missing_keyboard_row_changes_the_reference_count() {
    let (source, count, digest) = REFERENCE[5];
    let changed = answer(&[], &[&["id"]], || keyboard_rows(39)).unwrap();
    let failures = check(source, changed, count, digest);
    assert_eq!(failures.len(), 2, "{failures:?}");
    assert_eq!(
        failures[0],
        "keyboardRows row count: expected 40, received 39"
    );
    assert!(failures[1].starts_with("keyboardRows SHA-256:"));
    eprintln!("{}", failures.join("\n"));
}

// Each bake uses the fixed word list and visits no retained rows.
// A draw copies at most one word. Each sentence costs at most 18 draws
// including its length. Each section also emits exactly 11 blocks.
fn draw_bound(source: &str, units: usize, draws: usize, per_unit: usize) -> Result<(), String> {
    let limit = units * per_unit;
    if draws > limit {
        Err(format!(
            "{source}: {draws} draws exceed {limit} for {units} units"
        ))
    } else {
        Ok(())
    }
}

fn query_draws(data: &mut DuoData, source: &str, size: usize, limit: usize) -> Result<(), String> {
    let counter = data.draws.get_or_insert_with(Rc::default).clone();
    let before = counter.get();
    let start = std::time::Instant::now();
    let Value::Record(wrapped) = data.query(source, &[]).unwrap() else {
        panic!("{source} must carry its answer with field order")
    };
    let elapsed = start.elapsed();
    let rows = match (source, &wrapped[1]) {
        ("arrangementSupport", Value::Record(_)) => 1,
        ("document", Value::Record(fields)) => match &fields[0] {
            Value::List(blocks) => {
                assert_eq!(blocks.len(), 1 + size * 11, "{source} query workload");
                size
            }
            _ => panic!("{source} must carry its blocks"),
        },
        (_, Value::List(rows)) => rows.len(),
        _ => panic!("{source} must carry rows"),
    };
    assert_eq!(rows, size, "{source} query workload");
    let draws = counter.get() - before;
    eprintln!(
        "{source}: {size} units, {draws} draws, {} µs",
        elapsed.as_micros()
    );
    draw_bound(source, size, draws, limit)
}

#[test]
fn draws_are_bounded_by_generated_rows_or_sections() {
    let mut data = DuoData::default();
    for (source, sizes, limit) in [
        ("items", [3, 24], 228),
        ("document", [1, 14], 921),
        ("feed", [25, 200], 55),
        ("keyboardRows", [5, 40], 0),
    ] {
        for size in sizes {
            data.size = Some(size);
            query_draws(&mut data, source, size, limit).unwrap();
        }
    }
    for (source, size) in [("arrangementSupport", 1), ("imageRows", 0)] {
        query_draws(&mut data, source, size, 0).unwrap();
    }
}

#[test]
fn seeded_repeated_feed_generation_exceeds_the_draw_bound() {
    let mut data = DuoData::default();
    data.repeat_feed = true;
    let refusal = query_draws(&mut data, "feed", 200, 55).unwrap_err();
    assert_eq!(refusal, "feed: 11184 draws exceed 11000 for 200 units");
    eprintln!("{refusal}");
}
