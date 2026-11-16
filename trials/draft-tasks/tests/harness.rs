//! The harness, where it can be wrong: an author command that answers with
//! known programs drives one trial, and the line must say what happened:
//! attempts, the repair loop, each failure's cause (a read after a write and
//! another defect, each the other's negative), a compiler refusal, the
//! program taken from a fenced reply, and a program arm D cannot run.

use draft_tasks::tasks::{load, Arm};
use draft_tasks::trial;
use serde_json::Value;
use std::path::PathBuf;

/// An author that replies with `first`, and with `then` once shown what happened.
fn author(name: &str, first: &str, then: &str) -> (String, PathBuf) {
    let dir = std::env::temp_dir().join(format!("draft-tasks-harness-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("first.txt"), first).unwrap();
    std::fs::write(dir.join("then.txt"), then).unwrap();
    let d = dir.display();
    (format!("if grep -q 'What happened'; then cat '{d}/then.txt'; else cat '{d}/first.txt'; fi"), dir)
}

fn one(arm: Arm, task: &str, name: &str, first: &str, then: &str) -> Value {
    let (cmd, dir) = author(name, first, then);
    let line = trial::run(arm, &load(task).unwrap(), "1", &cmd, Some("fixture"), &dir.join("scratch")).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    line
}

#[test]
fn a_read_after_write_defect_in_s_is_classified_and_repaired() {
    let t = load("01").unwrap();
    // Draft habits in `plus` and `minus`; `reset` reads before it writes, right under both rules.
    let first = t.d.replace(
        "    count = 0\n    message = `Reset from ${old(count)}`\n",
        "    message = `Reset from ${count}`\n    count = 0\n",
    );
    let line = one(Arm::S, "01", "s-raw", &first, &t.s);
    assert_eq!(line["outcome"], "pass", "{line}");
    assert_eq!(line["attempts"], 2);
    assert_eq!(line["pass_first"], false);
    let f = &line["failures"][0];
    assert_eq!(f["kind"], "accept");
    assert_eq!(f["cause"], "read-after-write", "{f}");
    assert_eq!(f["scan_flag"], true);
    assert_eq!(f["counterfactual_pass"], true);
    assert!(f["shown"].as_str().unwrap().contains("Expected: the element `message` shows \"Added one, now 1\""));
    assert_eq!(line["author_pids"].as_array().unwrap().len(), 2);
}

#[test]
fn a_snapshot_habit_in_d_is_classified_by_the_other_rule() {
    let t = load("01").unwrap();
    let line = one(Arm::D, "01", "d-raw", &t.s, &t.d);
    assert_eq!(line["outcome"], "pass", "{line}");
    let f = &line["failures"][0];
    assert_eq!(f["cause"], "read-after-write", "{f}");
    assert_eq!(f["counterfactual_pass"], true);
    assert_eq!(f["scan_flag"], Value::Null);
}

#[test]
fn another_defect_is_not_a_read_after_write() {
    // A wrong text in `plus`, failing before `reset` (whose read after its
    // write the scan flags) is ever pressed.
    let t = load("01").unwrap();
    let wrong = t.s.replace("Added one, now", "Added 1, now");
    let line = one(Arm::S, "01", "other", &wrong, &wrong);
    assert_eq!(line["outcome"], "fail");
    assert_eq!(line["attempts"], 4);
    for f in line["failures"].as_array().unwrap() {
        assert_eq!(f["cause"], "other", "{f}");
        assert_eq!(f["scan_flag"], false, "{f}");
        assert_eq!(f["counterfactual_pass"], false, "{f}");
    }
}

#[test]
fn a_refusal_is_shown_as_the_compiler_prints_it_and_a_fenced_reply_is_read() {
    let t = load("03").unwrap();
    let fenced = format!("Here it is.\n\n```contract\n{}```\n\nDone.\n", t.s);
    let line = one(Arm::S, "03", "refused", "component App\n  view\n    txt \"x\"\n", &fenced);
    assert_eq!(line["outcome"], "pass", "{line}");
    let f = &line["failures"][0];
    assert_eq!(f["kind"], "compile");
    assert_eq!(f["ids"][0], "lower-unknown-tag");
    assert!(f["shown"].as_str().unwrap().starts_with("app.contract:3:5 [lower-unknown-tag]"), "{f}");
}

#[test]
fn d_hides_the_read_after_assign_diagnostic_and_s_shows_it() {
    let t = load("01").unwrap();
    let wrong = t.d.replace("${old(count)}", "${count}").replace("Added one, now", "Added 1, now");
    let s = one(Arm::S, "01", "warn-s", &wrong, &t.s);
    let d = one(Arm::D, "01", "warn-d", &wrong, &t.d);
    let ids = |l: &Value| l["failures"][0]["ids"].clone();
    assert!(ids(&s).as_array().unwrap().iter().any(|i| i == "analyze-read-after-assign"), "{s}");
    assert_eq!(ids(&d), serde_json::json!([]), "{d}");
}

#[test]
fn a_program_d_cannot_run_is_counted_and_not_scored() {
    let t = load("01").unwrap();
    let calls = t.d.replace(
        "  action reset\n",
        "  action note\n    message = `${count}`\n  action reset\n",
    )
    .replace("    count = count + 1\n    message", "    count = count + 1\n    note()\n    message");
    let line = one(Arm::D, "01", "cannot", &calls, &t.d);
    assert_eq!(line["outcome"], "cannot-run", "{line}");
    assert_eq!(line["cannot_run"], draft_tasks::draft::CANNOT[0]);
    assert_eq!(line["attempts"], 1);
}

#[test]
fn e_refuses_and_repairs_the_compilers_read_error() {
    let t = load("01").unwrap();
    let line = one(Arm::E, "01", "warn-e", &t.s, &t.e);
    assert_eq!(line["outcome"], "pass", "{line}");
    assert_eq!(line["attempts"], 2);
    let f = &line["failures"][0];
    assert_eq!(f["kind"], "compile");
    assert_eq!(f["cause"], "read-after-write");
    assert!(f["shown"].as_str().unwrap().contains("let next") && f["shown"].as_str().unwrap().contains("let was"));
}
