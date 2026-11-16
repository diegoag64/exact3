//! The session's diagnostic ids, each produced by its fixture through the built `exact`:
//! the fixture's `command` lines run in a copy of its input, each `exact` line as one
//! process and each `cp <from> <to>` as a copy. Every line but the last passes; the last
//! gives exactly the fixture's record, from a verb whose row lists it. Run with
//! `EXACT_BLESS=1` to write the records `exact` now produces.
mod support;

use exact_diag::catalog::ENTRIES;
use serde_json::Value;
use support::{exact, Scratch};

fn check(entry: &exact_diag::catalog::Entry) -> Result<(), String> {
    let name = entry.id.name;
    let scratch = Scratch::new(name);
    let dir = scratch.0.join("in");
    for file in entry.input {
        let path = dir.join(file.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, file.bytes).unwrap();
    }
    let command = entry.input.iter().find(|f| f.path == "command");
    let command = String::from_utf8_lossy(command.ok_or("no command")?.bytes).into_owned();
    let lines: Vec<&str> = command.lines().collect();
    let mut last = Value::Null;
    for (i, line) in lines.iter().enumerate() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["cp", from, to] => drop(std::fs::copy(dir.join(from), dir.join(to)).unwrap()),
            ["exact", rest @ ..] => last = exact(&dir, rest)?,
            _ => return Err(format!("line {}: neither `exact` nor `cp`", i + 1)),
        }
        let failed = words[0] == "exact" && last["verdict"] != "pass";
        if failed && i + 1 < lines.len() {
            return Err(format!("`{line}` did not pass: {last}"));
        }
    }
    if dir.join(".exact").exists() {
        let _ = exact_session::close(&exact_session::default_dir(&dir).unwrap());
    }
    let findings = last["findings"].as_array().cloned().unwrap_or_default();
    let [record] = findings.as_slice() else {
        return Err(format!("{} findings, not one: {last}", findings.len()));
    };
    if record["id"] != name {
        return Err(format!("the last line gives {}, not {name}", record["id"]));
    }
    let verb = last["verb"].as_str().unwrap_or_default();
    let row = exact_cli_row(verb);
    if !row.iter().any(|id| id == name) {
        return Err(format!(
            "`{verb}` emits {name}, but its row does not list it"
        ));
    }
    let produced = serde_json::to_string_pretty(record).unwrap() + "\n";
    if std::env::var_os("EXACT_BLESS").is_some() {
        let path = format!(
            "{}/../diag/fixtures/{name}/record.json",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::write(path, &produced).unwrap();
    } else if serde_json::from_str::<Value>(entry.record).ok().as_ref() != Some(record) {
        return Err(format!(
            "exact produces\n{produced}but record.json holds\n{}",
            entry.record
        ));
    }
    Ok(())
}

/// The refusals a verb's row lists, as `exact ops` prints them.
fn exact_cli_row(verb: &str) -> Vec<String> {
    let row = exact(std::path::Path::new("."), &["ops", verb]).unwrap_or_default();
    let refusals = row["result"]["operations"][0]["refusals"]
        .as_array()
        .cloned();
    let names = refusals.unwrap_or_default().into_iter();
    names.filter_map(|v| v.as_str().map(String::from)).collect()
}

#[test]
fn every_session_id_is_produced_by_its_fixture() {
    // `verify` is served by the session, so its ids are produced here too.
    let session = ENTRIES
        .iter()
        .filter(|e| matches!(e.layer, "session" | "verify"));
    let failures: Vec<String> = session
        .filter_map(|e| check(e).err().map(|why| format!("{}: {why}", e.id.name)))
        .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}
