//! The round's commands, run as the driver runs them: `check` accepts
//! every reference and names a refusal by its id, and `grade` passes every
//! reference and fails every seeded program, the inline copy of the reuse
//! task by its structure alone.

use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

const TASKS: [&str; 6] = [
    "01-forms",
    "02-async-failure",
    "03-navigation",
    "04-reuse",
    "05-debugging",
    "06-native-integration",
];

fn dir(task: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tasks").join(task)
}

/// Run the binary; its exit code and its one JSON object.
fn run(args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_surface_compare")).args(args).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let json = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{args:?}: {e}: {text}"));
    (out.status.code().unwrap(), json)
}

fn path(task: &str, f: &str) -> String {
    dir(task).join(f).to_string_lossy().into_owned()
}

#[test]
fn check_and_grade_pass_every_reference() {
    for task in TASKS {
        for surface in ["contract", "tsx"] {
            let file = path(task, &format!("reference.{surface}"));
            let (code, out) = run(&["check", surface, &file]);
            assert_eq!((code, &out["ok"]), (0, &Value::Bool(true)), "{task} {surface}: {out}");
            assert_eq!(out["diagnostics"].as_array().unwrap().len(), 0);
            let (code, out) = run(&["grade", &path(task, ""), surface, &file]);
            let want = serde_json::json!({"compiled": true, "behaviour": true,
                "structure": true, "passed": true, "error": []});
            assert_eq!((code, &out), (0, &want), "{task} {surface}");
        }
    }
}

#[test]
fn grade_fails_every_seed() {
    for task in TASKS {
        let seed: Value =
            serde_json::from_str(&std::fs::read_to_string(dir(task).join("seed.json")).unwrap())
                .unwrap();
        for surface in ["contract", "tsx"] {
            let file = path(task, &format!("seed_broken.{surface}"));
            let (code, out) = run(&["grade", &path(task, ""), surface, &file]);
            assert_eq!((code, &out["passed"]), (1, &Value::Bool(false)), "{task} {surface}");
            let (check, built) = run(&["check", surface, &file]);
            if let Some(id) = seed["refused"].as_str() {
                assert_eq!((check, &out["compiled"]), (1, &Value::Bool(false)), "{task}");
                let ids: Vec<&str> = (built["diagnostics"].as_array().unwrap().iter())
                    .map(|d| d["id"].as_str().unwrap())
                    .collect();
                assert!(ids.contains(&id), "{task} {surface}: {built}");
            } else {
                assert_eq!((check, &out["behaviour"]), (0, &Value::Bool(false)), "{task}");
                let reason = seed["reason"].as_str().unwrap();
                let errors: Vec<&str> =
                    out["error"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect();
                let errors = errors.join("\n");
                assert!(errors.contains(reason), "{task} {surface}: {errors}");
            }
        }
    }
    let inline = path("04-reuse", "seed_inline.tsx");
    let (code, out) = run(&["grade", &path("04-reuse", ""), "tsx", &inline]);
    assert_eq!(code, 1);
    assert_eq!(
        (&out["compiled"], &out["behaviour"], &out["structure"], &out["passed"]),
        (&Value::Bool(true), &Value::Bool(true), &Value::Bool(false), &Value::Bool(false))
    );
}

#[test]
fn a_reader_refusal_is_a_failed_check_and_a_failed_grade() {
    let dir = std::env::temp_dir().join(format!("surface-compare-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("broken.tsx");
    std::fs::write(&file, "function App( {").unwrap();
    let file = file.to_string_lossy().into_owned();
    let (code, out) = run(&["check", "tsx", &file]);
    assert_eq!((code, &out["ok"]), (1, &Value::Bool(false)));
    assert!(!out["diagnostics"][0]["id"].as_str().unwrap().is_empty(), "{out}");
    let (code, out) = run(&["grade", &path("01-forms", ""), "tsx", &file]);
    assert_eq!(
        (code, &out["compiled"], &out["passed"]),
        (1, &Value::Bool(false), &Value::Bool(false))
    );
    let usage = Command::new(env!("CARGO_BIN_EXE_surface_compare")).arg("check").output().unwrap();
    assert_eq!(usage.status.code(), Some(2));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An acceptance script that parses but holds no `test` block checks
/// nothing: `grade` refuses it as task input (exit 2, its fix named) and
/// never reports the reference as passed. The same task with its own
/// script grades the reference as passed.
#[test]
fn grade_refuses_an_acceptance_script_with_no_test() {
    let task = std::env::temp_dir().join(format!("surface-compare-empty-{}", std::process::id()));
    std::fs::create_dir_all(&task).unwrap();
    for f in ["answers.json", "effects.json", "accept.test.contract"] {
        std::fs::copy(dir("01-forms").join(f), task.join(f)).unwrap();
    }
    let reference = path("01-forms", "reference.contract");
    let grade = |task: &PathBuf| {
        Command::new(env!("CARGO_BIN_EXE_surface_compare"))
            .args(["grade", &task.to_string_lossy(), "contract", &reference])
            .output()
            .unwrap()
    };
    assert_eq!(grade(&task).status.code(), Some(0));
    // A whole valid Contract program, with no `test` block in it.
    std::fs::copy(&reference, task.join("accept.test.contract")).unwrap();
    let out = grade(&task);
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(out.stdout.is_empty());
    assert!(err.contains("accept.test.contract holds no `test` block"), "{err}");
    std::fs::remove_dir_all(&task).unwrap();
}
