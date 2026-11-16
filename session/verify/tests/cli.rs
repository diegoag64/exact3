//! `exact verify` through the built binary, one process each, as a person runs it: its
//! envelope answers to the row's schema, a false claim is a `verify.false` finding with the
//! commands that replay it, and the app's directory is left as it was.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../../cli/tests/support/mod.rs"]
#[allow(dead_code)]
mod schema;

fn exact() -> PathBuf {
    if std::env::var_os("EXACT_SESSION_TEST_PREBUILT").is_none() {
        let built = Command::new(env!("CARGO"))
            .args(["build", "--quiet", "-p", "exact-cli", "--bins"])
            .status()
            .expect("cargo runs");
        assert!(built.success(), "`cargo build -p exact-cli --bins` failed");
    }
    let deps = std::env::current_exe().unwrap();
    deps.parent().unwrap().parent().unwrap().join("exact")
}

fn run(dir: &Path, words: &[&str]) -> Value {
    let out = Command::new(exact()).args(words).arg("--json").current_dir(dir).output().unwrap();
    let envelope: Value = serde_json::from_slice(&out.stdout).expect("an envelope");
    assert_eq!(out.status.code(), envelope["exit_code"].as_i64().map(|c| c as i32));
    let ops = Command::new(exact()).args(["ops", "verify", "--json"]).output().unwrap();
    let ops: Value = serde_json::from_slice(&ops.stdout).unwrap();
    let schema = &ops["result"]["operations"][0]["output_schema"];
    let broken = schema::validate(schema, &envelope);
    assert!(broken.is_empty(), "{broken:?}\n{envelope:#}");
    envelope
}

fn listed(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    all.sort();
    all
}

#[test]
fn hello_passes_with_its_receipt() {
    let hello = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello");
    let before = listed(&hello);
    let envelope = run(&hello, &["verify"]);
    assert_eq!(
        (envelope["verdict"].as_str(), envelope["exit_code"].as_i64()),
        (Some("pass"), Some(0))
    );
    assert_eq!(envelope["result"]["verdict"], "verified (hostless): 2 held, 0 false, 5 unknown");
    assert_eq!(listed(&hello), before);
}

#[test]
fn a_false_claim_is_a_finding_with_the_commands_that_replay_it() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/apps/unnamed");
    let envelope = run(&app, &["verify", "--depth", "1"]);
    assert_eq!(
        (envelope["verdict"].as_str(), envelope["exit_code"].as_i64()),
        (Some("findings"), Some(1))
    );
    assert_eq!(envelope["findings"][0]["id"], "verify.false");
    let next: Vec<String> = (envelope["next"].as_array().unwrap().iter())
        .map(|n| {
            n["argv"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    assert_eq!(next, ["exact open /", "exact press clear", "exact explain verify.false"]);
}

#[test]
fn no_app_is_refused_by_name() {
    let envelope = run(&std::env::temp_dir(), &["verify"]);
    assert_eq!(envelope["findings"][0]["id"], "session.no-app");
}
