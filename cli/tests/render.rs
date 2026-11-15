//! `--json` is the complete result; the terminal form shows what a person
//! acts on and never contradicts it. Every id, file, verb and verdict in an
//! envelope's JSON appears in its terminal form, as does the receipt.

mod support;

use exact_diag::render_argv;
use serde_json::{json, Value};
use support::Scratch;

/// The values a person acts on: each `id`, `file`, `path` and `verb`.
fn named(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                match (key.as_str(), v) {
                    ("id" | "file" | "path" | "verb", Value::String(s)) => out.push(s.clone()),
                    _ => named(v, out),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|v| named(v, out)),
        _ => {}
    }
}

fn check(line: &str, dir: &std::path::Path) {
    let args: Vec<String> = line.split_whitespace().skip(1).map(String::from).collect();
    let envelope = exact_cli::run(&args, dir);
    let text = exact_cli::render::envelope(&envelope);
    let mut json = serde_json::to_value(&envelope).unwrap();
    json["receipt"] = Value::Null;
    let mut wanted = vec![
        envelope.verdict.word().to_string(),
        render_argv(&envelope.receipt.argv),
        serde_json::to_string(&envelope.receipt.input).unwrap(),
    ];
    named(&json, &mut wanted);
    for want in wanted {
        assert!(text.contains(&want), "`{line}` prints no `{want}`:\n{text}");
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
    ] {
        check(line, &s.0);
    }
}
