//! The session's diagnostic ids, each produced by its fixture through the built `exact`:
//! the fixture's `command` lines run in a copy of its input, each `exact` line as one
//! process and each `cp <from> <to>` as a copy. Comments describe additional fixture
//! steps. Every command but the last passes; the last
//! gives exactly the fixture's record, from a verb whose row lists it. Run with
//! `EXACT_BLESS=1` to write the records `exact` now produces.
mod support;

use exact_diag::catalog::{Entry, ENTRIES};
use serde_json::Value;
use std::path::Path;
use support::{exact, Scratch};

fn run_commands(dir: &Path, command: &str) -> Result<Value, String> {
    let mut lines = command
        .lines()
        .filter(|line| !line.starts_with('#'))
        .peekable();
    let mut last = Value::Null;
    while let Some(line) = lines.next() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["cp", from, to] => drop(std::fs::copy(dir.join(from), dir.join(to)).unwrap()),
            ["exact", rest @ ..] => last = exact(dir, rest)?,
            _ => return Err(format!("neither `exact` nor `cp`: {line}")),
        }
        if words[0] == "exact" && last["verdict"] != "pass" && lines.peek().is_some() {
            return Err(format!("`{line}` did not pass: {last}"));
        }
    }
    Ok(last)
}

fn install_input(entry: &Entry, dir: &Path) -> Result<String, String> {
    for file in entry.input {
        let path = dir.join(file.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, file.bytes).unwrap();
    }
    let command = entry.input.iter().find(|f| f.path == "command");
    Ok(String::from_utf8_lossy(command.ok_or("no command")?.bytes).into_owned())
}

fn check(entry: &Entry) -> Result<(), String> {
    let name = entry.id.name;
    let scratch = Scratch::new(name);
    let dir = scratch.0.join("in");
    let command = install_input(entry, &dir)?;
    let stale_generation = name == exact_diag::ids::SESSION_STALE_GENERATION.name;
    if stale_generation {
        let backend = scratch.0.join("backend");
        let front = exact_session::default_dir(&dir).unwrap();
        let make = exact_session::interim_for(&dir, &backend);
        exact_session::start_for(Some(&dir), &backend, make, Default::default())?;
        support::proxy(&front, &backend, support::Seed::RestoreBeforeAnswer);
        let client = exact_session::client::Client::connect(&front).unwrap();
        assert!(matches!(
            client.call(exact_session::api::Op::Url),
            Ok(exact_session::api::Answer::Url(_))
        ));
    }
    let last = run_commands(&dir, &command)?;
    if stale_generation {
        let why = exact(&dir, &["why", "1"])?;
        let text = why["result"]["text"].as_str().unwrap_or_default();
        if !text.contains("restore to ") || !text.contains("abandoned generation ") {
            return Err(format!(
                "why did not name the restore that abandoned the request: {why}"
            ));
        }
        let listed = exact(&dir, &["requests"])?;
        let repaired = exact(&dir, &["answer", "1", "--failed", "fresh"])?;
        if listed["verdict"] != "pass" || repaired["verdict"] != "pass" {
            return Err(format!(
                "finding and answering the current request failed: {listed}; {repaired}"
            ));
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

#[test]
fn stale_generation_example_explains_the_required_restore() {
    let scratch = Scratch::new("answer-without-restore");
    let entry = ENTRIES
        .iter()
        .find(|entry| entry.id.name == exact_diag::ids::SESSION_STALE_GENERATION.name)
        .expect("the stale-generation diagnostic has a fixture");
    let command = install_input(entry, &scratch.0).unwrap();
    let answer = run_commands(&scratch.0, &command).unwrap();
    assert_eq!(answer["verdict"], "pass", "{answer}");

    let explanation = entry.explain();
    assert!(
        explanation.contains("The CLI command alone cannot produce this refusal.")
            && explanation.contains("# After answer selects the capability, the fixture restores"),
        "`exact answer` passed without a restore, but the example did not explain why"
    );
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

#[test]
fn a_legacy_answer_refusal_offers_one_current_request_and_names_the_cli_repair() {
    use exact_engine_api::Engine;
    use exact_session::api::{Answer, Op};
    use exact_session::client::Client;
    use serde_json::json;

    let scratch = Scratch::new("legacy-answer");
    let app = scratch.0.join("app");
    support::copy_app(&app);
    let backend = scratch.0.join("backend");
    let front = exact_session::default_dir(&app).unwrap();
    let make = exact_session::interim_for(&app, &backend);
    exact_session::start_for(Some(&app), &backend, make, Default::default()).unwrap();
    support::proxy(&front, &backend, support::Seed::LegacyOwnerBeforeAnswer);
    let mut client = Client::connect(&front).unwrap();
    assert!(matches!(
        client.call(Op::Open("/".into())),
        Ok(Answer::Opened(Ok(_)))
    ));
    let [issued] = client.take_work().try_into().unwrap();
    let before = client.checkpoint();
    let refused = exact(&app, &["answer", "1", "--failed", "old reply"]).unwrap();
    assert_eq!(refused["result"]["checkpoint"], before);
    assert_eq!(
        refused["findings"][0]["fixes"][0]["action"]["argv"],
        json!(["exact", "requests"]),
        "{refused}"
    );
    assert_eq!(client.take_work(), [issued]);
    assert!(client.take_work().is_empty());
    let delivered = exact(&app, &["answer", "1", "--failed", "current reply"]).unwrap();
    assert_eq!(delivered["verdict"], "pass", "{delivered}");
    exact_session::close(&backend).unwrap();
}
