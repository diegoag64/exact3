//! LLP 1183.004 §8, lane 1, case 2: each refusal id of K13 has a fixture whose
//! output is exactly its record, compared whole with a kept text; a file with
//! several faults reports every one, sorted by file, line and column.

mod common;

use common::probe;
use exact_game_core::authoring::Description;
use exact_game_scene_text::{check, Desc, Diagnostic, Pos, Verdict};
#[cfg(debug_assertions)]
use exact_game_scene_text::{check_seeded, Seed};

const IDS: [&str; 24] = [
    "K-syntax",
    "K-reserved",
    "K-type-unknown",
    "K-type-ambiguous",
    "K-not-writable",
    "K-field-unknown",
    "K-field-twice",
    "K-field-missing",
    "K-component-twice",
    "K-value-kind",
    "K-int-range",
    "K-int-float",
    "K-float",
    "K-unit",
    "K-capacity",
    "K-array-count",
    "K-variant",
    "K-key-twice",
    "K-key-id",
    "K-ref",
    "K-use",
    "K-param",
    "K-prefab-root",
    "K-table",
];

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/refusals");

fn read(name: &str) -> String {
    std::fs::read_to_string(format!("{DIR}/{name}")).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn fixture(name: &str) -> Verdict {
    let file = format!("refusals/{name}.scene");
    check(&probe(), &[(file, read(&format!("{name}.scene")))])
}

/// The output compared whole with the kept text: a difference is a failure.
fn kept(name: &str, verdict: &Verdict) -> Result<(), String> {
    let (found, expected) = (verdict.report() + "\n", read(&format!("{name}.txt")));
    match found == expected {
        true => Ok(()),
        false => Err(format!("{name}: found\n{found}expected\n{expected}")),
    }
}

#[test]
fn every_refusal_id_has_its_record() {
    for id in IDS {
        let v = fixture(id);
        assert_eq!(v.diagnostics.len(), 1, "{id}: {}", v.report());
        assert_eq!(v.diagnostics[0].fault.id, id);
        kept(id, &v).unwrap();
    }
}

#[test]
fn k_schema_has_its_record() {
    let refused = |d: Description| {
        let fault = Desc::read(&d.export()).err().expect("refused");
        let file = "description".to_string();
        Diagnostic {
            file,
            pos: Pos { line: 1, col: 1 },
            fault,
        }
        .to_string()
    };
    let mut old = probe().description;
    old.format = 0;
    let mut no_rate = probe().description;
    no_rate.hz = 0;
    let mut damaged = probe().description.export();
    damaged[0] ^= 1;
    let damaged = Desc::read(&damaged).err().expect("refused");
    let file = "description".to_string();
    let damaged = Diagnostic {
        file,
        pos: Pos { line: 1, col: 1 },
        fault: damaged,
    };
    let records = [refused(old), refused(no_rate), damaged.to_string()];
    assert_eq!(records.join("\n") + "\n", read("K-schema.txt"));
}

#[test]
fn far_names_are_offered_no_nearest() {
    kept("far", &fixture("far")).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_2_nearest_past_two_edits_is_refused() {
    let file = ("refusals/far.scene".into(), read("far.scene"));
    let v = check_seeded(&probe(), &[file], Seed::NearPastTwo);
    assert!(kept("far", &v).is_err());
}

fn several() -> Vec<(String, String)> {
    let file = |n: &str| {
        (
            format!("refusals/several/{n}.scene"),
            read(&format!("several/{n}.scene")),
        )
    };
    vec![file("b"), file("a")]
}

#[test]
fn several_faults_are_all_reported_in_order() {
    let v = check(&probe(), &several());
    kept("several", &v).unwrap();
    let places: Vec<(&str, Pos)> = v
        .diagnostics
        .iter()
        .map(|d| (d.file.as_str(), d.pos))
        .collect();
    let mut sorted = places.clone();
    sorted.sort();
    assert_eq!(places, sorted);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_2_report_cut_at_the_first_is_refused() {
    let v = check_seeded(&probe(), &several(), Seed::FirstOnly);
    assert!(kept("several", &v).is_err());
}

/// The reviewers' smallest inputs, each checked alone: the records of all, in
/// file order, compared whole with a kept text.
fn reviewed() -> String {
    let dir = format!("{DIR}/../reviewed");
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .expect("the reviewed inputs")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|n| n.ends_with(".scene"))
        .collect();
    files.sort();
    let records: Vec<String> = files
        .iter()
        .map(|n| {
            let bytes = std::fs::read(format!("{dir}/{n}")).expect("a reviewed input");
            let text = String::from_utf8(bytes).expect("UTF-8");
            let v = check(&probe(), &[(format!("reviewed/{n}"), text)]);
            assert!(!v.diagnostics.is_empty(), "{n} is not refused");
            v.report()
        })
        .collect();
    records.join("\n") + "\n"
}

#[test]
fn reviewed_inputs_have_their_records() {
    let kept = std::fs::read_to_string(format!("{DIR}/../reviewed.txt")).expect("the record");
    assert_eq!(reviewed(), kept);
}
