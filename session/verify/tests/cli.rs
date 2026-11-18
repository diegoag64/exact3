//! `exact verify` through the built binaries, one process each, as a person runs it: the
//! command asks the app's session, which walks the app; its envelope answers to the row's
//! schema, a false claim is a `verify.false` finding with the commands that replay it, the
//! app's files are left as they were, and the session's checkpoint does not move. Each app is
//! a copy, so that the session each test starts is its own.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../../cli/tests/support/mod.rs"]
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
    let mut broken = vec![];
    if words[0] == "wait" {
        // Wait has its own envelope. Its handle returns verify's result.
        schema::check(
            schema,
            &schema["properties"]["result"],
            &envelope["result"],
            "$.result",
            &mut broken,
        );
    } else {
        broken = schema::validate(schema, &envelope);
    }
    assert!(broken.is_empty(), "{broken:?}\n{envelope:#}");
    if words[0] == "verify" && !words.contains(&"--handle") {
        if let Some(handle) = envelope["result"]["handle"]["handle"].as_str() {
            return run(dir, &["wait", handle, "--within", "60000"]);
        }
    }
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
    let waited = run(&app.0, &["wait", &handle, "--within", "60000"]);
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

/// Removing the action guard releases a PATCH even though the field still looks empty.
#[test]
fn seeded_notes_save_reports_the_wire_body_and_replays_the_two_inputs() {
    let copy = Copy::of("../../apps/notes", "save");
    let shallow = run(&copy.0, &["verify", "--depth", "0"]);
    assert_eq!(shallow["result"]["properties"][0]["verdict"], "unknown");

    let test = copy.0.join("app.test.contract");
    let source = std::fs::read_to_string(&test).unwrap();
    std::fs::write(&test, source.replace("tap \"save\"", "tap \"title\"")).unwrap();
    let missed = run(&copy.0, &["verify"]);
    assert_eq!(missed["result"]["properties"][0]["verdict"], "unknown", "{missed}");
    std::fs::write(&test, source).unwrap();

    let app = copy.0.join("app.contract");
    let src = std::fs::read_to_string(&app).unwrap();
    let (before, save) = src.split_once("  action save\n").unwrap();
    let (_, view) = save.split_once("  view\n").unwrap();
    std::fs::write(
        app,
        format!("{before}  action save\n    send saved = rename(openId, title)\n  view\n{view}"),
    )
    .unwrap();
    let envelope = run(&copy.0, &["verify"]);
    let property = &envelope["result"]["properties"][0];
    assert_eq!(envelope["exit_code"], 1, "{envelope}");
    assert_eq!(envelope["findings"][0]["id"], "verify.false");
    assert_eq!(property["verdict"], "false");
    assert_eq!(
        property["counterexample"]["inputs"],
        serde_json::json!(["open /notes/1", "press save"])
    );
    assert!(property["detail"]
        .as_str()
        .unwrap()
        .contains(r#"PATCH https://notes.example/notes/1 {"id":"1","title":""}"#));
    assert_eq!(envelope["next"][1]["argv"], serde_json::json!(["exact", "press", "save"]));
}

/// Rejecting empty titles loses an explicit clear while leaving an untouched note alone.
#[test]
fn seeded_lost_clear_replays_each_edit_and_reports_the_missing_patch() {
    let app = Copy::of("../../apps/notes", "lost-clear");
    let good = run(&app.0, &["verify"]);
    assert_eq!(
        good["result"]["verdict"], "verified (hostless): 6 held, 0 false, 4 unknown",
        "{good:#}"
    );

    let bounded = run(&app.0, &["verify", "--depth", "2"]);
    let bounded = &bounded["result"]["properties"];
    assert_eq!(bounded[1]["verdict"], "held");
    assert_eq!(bounded[2]["verdict"], "unknown");
    assert!(bounded[2]["obligation"].as_str().unwrap().contains("depth 3 and 4 states"));

    let source = app.0.join("app.contract");
    let good = std::fs::read_to_string(&source).unwrap();
    let guard = "if openId != \"\" and (draftOf == openId or loaded)";
    assert!(good.contains(guard));
    std::fs::write(source, good.replace(guard, &format!("{guard} and title != \"\""))).unwrap();
    let envelope = run(&app.0, &["verify"]);
    let properties = envelope["result"]["properties"].as_array().unwrap();
    let verdicts: Vec<_> = properties.iter().map(|p| p["verdict"].as_str().unwrap()).collect();
    assert_eq!(verdicts, ["held", "held", "false"], "{envelope:#}");
    assert_eq!(envelope["exit_code"], 1);
    assert_eq!(envelope["findings"][0]["id"], "verify.false");
    let failed = &properties[2];
    let detail = failed["detail"].as_str().unwrap();
    assert!(
        detail.contains(r#"PATCH https://notes.example/notes/1 {"id":"1","title":""}"#),
        "{detail}"
    );
    assert!(detail.contains("released no HTTP requests"), "{detail}");
    assert_eq!(
        failed["counterexample"]["inputs"],
        serde_json::json!([
            "open /notes/1",
            "type title \"New title\"",
            "type title \"\"",
            "press save"
        ])
    );
    let argv: Vec<_> = envelope["next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cmd| cmd["argv"].clone())
        .take(4)
        .collect();
    assert_eq!(
        serde_json::Value::Array(argv),
        serde_json::json!([
            ["exact", "open", "/notes/1"],
            ["exact", "type", "title", "--text=New title"],
            ["exact", "type", "title", "--text="],
            ["exact", "press", "save"]
        ])
    );
}

/// A suggested command must send the author's text even when the CLI declares it as an option.
#[test]
fn an_option_like_edit_replays_as_a_value() {
    let app = Copy::of("../../apps/notes", "option-text");
    std::fs::write(
        app.0.join("app.test.contract"),
        r#"test "observe the write"
  at "/notes/1"
  before data
  type "title" "--text"
  tap "save"
  expect no requests
"#,
    )
    .unwrap();
    let receipt = run(&app.0, &["verify"]);
    assert_eq!(receipt["result"]["properties"][0]["verdict"], "false");
    let commands = receipt["next"].as_array().unwrap();
    assert_eq!(commands[1]["argv"], serde_json::json!(["exact", "type", "title", "--text=--text"]));
    let mut last = Value::Null;
    for cmd in &commands[..3] {
        let args = cmd["argv"].as_array().unwrap().iter().skip(1).map(|v| v.as_str().unwrap());
        let out =
            Command::new(exact()).args(args).arg("--json").current_dir(&app.0).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        last = serde_json::from_slice(&out.stdout).unwrap();
    }
    assert_eq!(last["result"]["released"][0]["body"], r#"{"id":"1","title":"--text"}"#);
}
