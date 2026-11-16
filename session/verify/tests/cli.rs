//! `exact verify` through the built binaries, one process each, as a person runs it: the
//! command asks the app's session, which walks the app; its envelope answers to the row's
//! schema, a false claim is a `verify.false` finding with the commands that replay it, the
//! app's files are left as they were, and the session's checkpoint does not move. Each app is
//! a copy, so that the session each test starts is its own.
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
    all.retain(|p| !p.ends_with(".exact"));
    all.sort();
    all
}

/// A copy of the app at `from` (relative to this crate), removed with its session's state.
struct Copy(PathBuf);

impl Copy {
    fn of(from: &str, name: &str) -> Copy {
        let to =
            std::env::temp_dir().join(format!("exact-verify-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to);
        exact_session::copy_app(&Path::new(env!("CARGO_MANIFEST_DIR")).join(from), &to).unwrap();
        Copy(to)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = Command::new(exact()).arg("close").current_dir(&self.0).output();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn hello_passes_with_its_receipt() {
    let hello = Copy::of("../../apps/hello", "hello");
    let before = listed(&hello.0);
    let envelope = run(&hello.0, &["verify"]);
    assert_eq!(
        (envelope["verdict"].as_str(), envelope["exit_code"].as_i64()),
        (Some("pass"), Some(0))
    );
    assert_eq!(envelope["result"]["verdict"], "verified (hostless): 3 held, 0 false, 4 unknown");
    assert_eq!(listed(&hello.0), before);
}

/// The routed fixture's press that pushes a URL the location table refuses is a refused turn:
/// its receipt says no input panicked, and the session the walk ran in stands where it was.
#[test]
fn the_routed_fixture_has_its_receipt_and_its_session_does_not_move() {
    let app = Copy::of("../../apps/web-fixture/routes", "routed");
    let opened = run_any(&app.0, &["open", "/items/1"]);
    let before = opened["result"]["checkpoint"].clone();
    let envelope = run(&app.0, &["verify", "--depth", "2"]);
    assert_eq!(envelope["result"]["claims"][0]["verdict"], "held", "{envelope:#}");
    let after = run_any(&app.0, &["checkpoint"]);
    assert_eq!((after["result"]["checkpoint"].clone(), before.is_string()), (before, true));
}

/// A walk asked for its handle answers at once; `exact wait` takes its receipt.
#[test]
fn a_handle_answers_at_once_and_wait_takes_the_receipt() {
    let app = Copy::of("../../apps/hello", "handle");
    let envelope = run(&app.0, &["verify", "--handle"]);
    let handle = envelope["result"]["handle"]["handle"].as_str().unwrap().to_string();
    let waited = run_any(&app.0, &["wait", &handle, "--within", "60000"]);
    assert_eq!(waited["result"]["verdict"], "verified (hostless): 3 held, 0 false, 4 unknown");
}

fn run_any(dir: &Path, words: &[&str]) -> Value {
    let out = Command::new(exact()).args(words).arg("--json").current_dir(dir).output().unwrap();
    serde_json::from_slice(&out.stdout).expect("an envelope")
}

#[test]
fn a_false_claim_is_a_finding_with_the_commands_that_replay_it() {
    let app = Copy::of("tests/apps/unnamed", "unnamed");
    let envelope = run(&app.0, &["verify", "--depth", "1"]);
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
