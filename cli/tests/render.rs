//! `--json` is the complete result; the terminal form shows what a person
//! acts on and never contradicts it. Every id, file, verb and verdict in an
//! envelope's JSON appears in its terminal form, as does the receipt; a value
//! the terminal leaves out is reached by a command it prints.

mod support;

use exact_diag::render_argv;
use serde_json::{json, Value};
use support::Scratch;

/// The values a person acts on: each `id`, `file`, `path` and `verb`, with
/// its key.
fn named(value: &Value, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                match (key.as_str(), v) {
                    ("id" | "file" | "path" | "verb", Value::String(s)) => {
                        out.push((key.clone(), s.clone()))
                    }
                    _ => named(v, out),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|v| named(v, out)),
        _ => {}
    }
}

/// The named values the JSON of each `exact … --json` command printed in backticks
/// in `text` names.
fn reachable(text: &str, dir: &std::path::Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for quoted in text.split('`').skip(1).step_by(2) {
        let words: Vec<String> = quoted.split_whitespace().map(String::from).collect();
        if words.first().map(String::as_str) != Some("exact") || !words.contains(&"--json".into()) {
            continue;
        }
        let envelope = exact_cli::run(&words[1..], dir);
        let mut found = Vec::new();
        named(&serde_json::to_value(&envelope).unwrap(), &mut found);
        out.extend(found);
    }
    out
}

fn check(line: &str, dir: &std::path::Path) {
    let args: Vec<String> = line.split_whitespace().skip(1).map(String::from).collect();
    let envelope = exact_cli::run(&args, dir);
    let text = exact_cli::render::envelope(&envelope);
    let mut json = serde_json::to_value(&envelope).unwrap();
    json["receipt"] = Value::Null;
    let mut wanted: Vec<(String, String)> = [
        envelope.verdict.word().to_string(),
        render_argv(&envelope.receipt.argv),
        serde_json::to_string(&envelope.receipt.input).unwrap(),
    ]
    .map(|w| (String::new(), w))
    .into();
    named(&json, &mut wanted);
    let mut listed = None;
    for (key, want) in wanted {
        if text.contains(&want) {
            continue;
        }
        let ids = listed.get_or_insert_with(|| reachable(&text, dir));
        assert!(
            ids.contains(&(key.clone(), want.clone())),
            "`{line}` prints no `{want}`, nor a command that lists it:\n{text}"
        );
    }
}

/// The answer `exact governs` prints for this repository fits one screen;
/// its findings follow it.
#[test]
fn the_terminal_form_of_governs_is_one_screen() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let record = exact_governs::record::Record::read(&root).unwrap();
    for target in [".", "model/src", "kernel", "cli", "llp"] {
        let path = target.trim_start_matches('.');
        let answer = exact_governs::answer::answer(&root, &record, path);
        let text = exact_governs::cli::render(&answer, target);
        let lines = text.lines().count();
        assert!(
            lines <= SCREEN,
            "`exact governs {target}` prints {lines} lines:\n{text}"
        );
        check(&format!("exact governs {target}"), &root);
    }
}

#[test]
fn a_tenfold_governs_record_fits_and_counts_each_cut() {
    use exact_governs::answer::{answer, Scope};
    use exact_governs::record::Record;
    use std::fmt::Write;

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let today = answer(&root, &Record::read(&root).unwrap(), "");
    let documents = 10 * today.documents.len();
    let properties = 10
        * today
            .documents
            .iter()
            .map(|d| d.properties.len())
            .sum::<usize>();
    let checks = 10 * today.checks.len();
    let mut cites = String::new();
    let mut record_files = Vec::new();
    for i in 0..documents {
        let number = format!("{:04}.{:03}", 5000 + i / 1000, i % 1000);
        let governs = if i % 2 == 0 { "area/" } else { "area/part/" };
        let mut document = format!(
            "# LLP {number}: Fixture\n\n**Type:** RFC\n**Status:** Draft\n**Governs:** `{governs}`\n\n\
             ## Properties\n\n| Id | Statement | Check | Status |\n|---|---|---|---|\n"
        );
        for p in (i..properties).step_by(documents) {
            let check = if p < checks {
                format!("`cargo test --package=fixture-{p}`")
            } else {
                "—".into()
            };
            writeln!(
                document,
                "| `{number}/property-{p}` | Measure it | {check} | unmeasured |"
            )
            .unwrap();
        }
        record_files.push((format!("llp/{number}-fixture.rfc.md"), document));
        writeln!(cites, "LLP {number}").unwrap();
    }
    let mut copies = String::new();
    for c in properties..checks {
        let check = if c >= checks - 3 {
            format!("cargo test -p fixture-last test_{c}")
        } else {
            format!("cargo test --package=fixture-{c}")
        };
        writeln!(copies, "[[copy]]\npath = 'area/part/{c}'\nfrom = 'fixture'\noracle = 'fixture'\ncheck = '{check}'\ngate = true").unwrap();
    }
    let fixture = Scratch::new(&[
        ("area/part/citations.txt", cites.as_bytes()),
        ("copied/fixture.toml", copies.as_bytes()),
    ]);
    let record = Record::parse(&record_files);
    assert!(record.problems.is_empty(), "{:?}", record.problems);
    let a = answer(&fixture.0, &record, "area");
    assert!(a.unknown.is_empty() && a.malformed.is_empty());
    assert_eq!(a.documents.len(), documents);
    assert_eq!(
        a.documents
            .iter()
            .map(|d| d.properties.len())
            .sum::<usize>(),
        properties
    );
    assert_eq!(a.checks.len(), checks);
    assert_eq!(a.decisions.len(), documents);

    let text = exact_governs::cli::render(&a, "area");
    let lines = text.lines().count();
    assert!(lines <= SCREEN, "tenfold answer prints {lines} lines");
    let direct = a
        .documents
        .iter()
        .filter(|d| d.scope == Scope::Path)
        .count();
    for (heading, total, row_prefix) in [
        ("Governed by", direct, "  LLP "),
        ("Governing part of it", documents - direct, "  LLP "),
        ("Open properties", properties, "  "),
        ("Decisions cited:", a.decisions.len(), "  LLP "),
        ("Checks", checks, "  "),
    ] {
        let section = text
            .split("\n\n")
            .find(|s| s.starts_with(heading))
            .unwrap_or_else(|| panic!("missing {heading}:\n{text}"));
        let footer = section.lines().last().unwrap();
        let shown = section
            .lines()
            .skip(1)
            .take_while(|line| *line != footer)
            .filter(|line| line.starts_with(row_prefix))
            .count();
        assert!(shown > 0 && shown < total, "{section}");
        assert_eq!(
            footer,
            format!(
                "  and {} more; `exact governs area --json` lists every one",
                total - shown
            )
        );
    }
}

/// The lines of one terminal screen.
const SCREEN: usize = 40;

fn sixty_documents() -> exact_governs::answer::Answer {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let record = exact_governs::record::Record::read(&root).unwrap();
    let mut a = exact_governs::answer::answer(&root, &record, "");
    a.documents = vec![a.documents[0].clone(); 60];
    for (i, d) in a.documents.iter_mut().enumerate() {
        d.properties.clear();
        d.number = format!("invented-{i}");
        d.status = if i < 30 || i == 59 { "stub" } else { "full" };
    }
    a
}

#[test]
fn sixty_governing_documents_fit_one_screen() {
    let a = sixty_documents();
    let text = exact_governs::cli::render(&a, ".");
    assert!(text.lines().count() <= SCREEN, "{text}");
    let shown = text
        .lines()
        .filter(|line| line.starts_with("  LLP invented-"))
        .count();
    assert!(shown > 0 && shown < a.documents.len(), "{text}");
    assert!(text.contains(&format!(
        "and {} more; `exact governs . --json` lists every one",
        a.documents.len() - shown
    )));
}

#[test]
fn an_unmeasured_document_survives_the_cut() {
    let mut a = sixty_documents();
    for status in ["unmeasured", "fails"] {
        a.documents[59].properties = vec![exact_governs::answer::PropertyAnswer {
            id: "invented/open".into(),
            statement: "Measure it".into(),
            check: None,
            status,
        }];
        let text = exact_governs::cli::render(&a, ".");
        assert!(text.contains("invented/open"), "{text}");
        assert!(text.find("invented-59").unwrap() < text.find("invented-30").unwrap());
        assert!(!text.contains("LLP invented-0 "));
    }
}

#[test]
fn every_id_file_verb_and_verdict_of_the_json_is_printed() {
    let blue = "colour = blue\n";
    let edit = |file: &str, applicability: &str| {
        json!({ "title": "Edit", "applicability": applicability, "action": { "kind": "edit",
            "files": [{ "file": file, "revision": exact_diag::revision(blue.as_bytes()),
                        "replacements": [{ "start": 9, "end": 13, "text": "green" }] }] } })
    };
    let record = |id: &str, fixes: Value| {
        json!({ "id": id, "class": "finding", "severity": "error", "message": "m",
                "range": null, "lost": null, "expected": null, "actual": null, "related": [],
                "host_fact": null, "fixes": fixes, "doc": "d", "consequences": [] })
    };
    let records = json!([
        record("first", json!([edit("notes.txt", "machine-applicable")])),
        record("second", json!([edit("notes.txt", "possibly-wrong")])),
        record("third", json!([])),
    ]);
    let stale = json!([record(
        "stale",
        json!([edit("other.txt", "machine-applicable")])
    )]);
    let records = records.to_string();
    let stale = stale.to_string();
    let s = Scratch::new(&[
        ("notes.txt", blue.as_bytes()),
        ("other.txt", b"changed\n"),
        ("records.json", records.as_bytes()),
        ("stale.json", stale.as_bytes()),
        ("bad.json", "[\"é".as_bytes()),
        ("llp/1177-exact3.rfc.md", support::GOVERNED_DOC.as_bytes()),
        ("src/lib.rs", b"//! The library (LLP 1177, LLP 1001).\n"),
    ]);
    for line in [
        "exact ops",
        "exact ops fix",
        "exact help",
        "exact help fix",
        "exact version",
        "exact explain",
        "exact explain cli.unknown-flag",
        "exact explain cli.unknwn-flag",
        "exact verison",
        "exact fix stale.json",
        "exact fix bad.json",
        "exact fix missing.json",
        "exact fix records.json --dry-run",
        "exact fix records.json",
        "exact governs src",
        "exact governs src/lib.rs",
        "exact governs tools",
        "exact governs .",
    ] {
        check(line, &s.0);
    }
}
