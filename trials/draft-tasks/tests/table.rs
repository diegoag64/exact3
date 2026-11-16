//! The table, over lines whose figures are known.

use serde_json::json;

#[test]
fn the_table_counts_what_the_lines_say() {
    let line = |arm: &str, task: &str, kind: &str, seed: &str, outcome: &str, attempts: u64, causes: &[&str]| {
        let failures: Vec<_> = causes.iter().enumerate().map(|(i, c)| json!({"attempt": i + 1, "kind": "accept", "cause": c})).collect();
        json!({"arm": arm, "task": task, "kind": kind, "seed": seed, "author": "a", "outcome": outcome,
               "attempts": attempts, "pass": outcome == "pass", "pass_first": outcome == "pass" && attempts == 1, "failures": failures})
    };
    let lines = vec![
        line("S", "01", "read-after-write", "1", "pass", 2, &["read-after-write"]),
        line("S", "01", "read-after-write", "2", "pass", 1, &[]),
        line("S", "07", "other", "1", "fail", 4, &["other", "other", "other", "other"]),
        line("S", "07", "other", "2", "pass", 1, &[]),
        line("E", "01", "read-after-write", "1", "pass", 2, &["read-after-write"]),
        line("E", "01", "read-after-write", "2", "pass", 1, &[]),
        line("D", "01", "read-after-write", "1", "pass", 1, &[]),
        line("D", "01", "read-after-write", "2", "cannot-run", 1, &[]),
        line("D", "07", "other", "1", "pass", 1, &[]),
        line("D", "07", "other", "2", "pass", 1, &[]),
    ];
    let t = draft_tasks::table::table(&lines);
    assert!(t.contains("arm S: 4 trials, 4 scored, 0 arm cannot run this, 0 author failed"), "{t}");
    assert!(t.contains("defects per task at first attempt: 0.50 (2 of 4); read-after-write tasks 0.50 (1 of 2); other tasks 0.50 (1 of 2)"), "{t}");
    assert!(t.contains("passed: 3 of 4; repairs to pass: 0.33"), "{t}");
    assert!(t.contains("failures by cause: other (accept) 4 (1 at first attempt); read-after-write (accept) 1 (1 at first attempt)"), "{t}");
    assert!(t.contains("arm D: 4 trials, 3 scored, 1 arm cannot run this"), "{t}");
    assert!(t.contains("arm E: 2 trials, 2 scored"), "{t}");
    // S: seed 1 has 2 defects, seed 2 none (mean 1, range 2); D: none (mean 0, range 0).
    assert!(t.contains("author a, arm S: seed 1: 2 of 2, seed 2: 0 of 2 (mean 1.00, range 2)"), "{t}");
    assert!(t.contains("E minus D, summed over authors: 0.50; spread (each author's largest range across three arms, summed): 2; within the spread; keep snapshot reads with the refusal"), "{t}");
}

#[test]
fn e_is_the_comparison_and_s_bounds_the_spread() {
    let make = |arm: &str, seed: &str, bad: bool| json!({
        "arm": arm, "seed": seed, "author": "a", "task": "01", "kind": "read-after-write",
        "outcome": "pass", "pass": true, "pass_first": !bad, "attempts": if bad {2} else {1}, "failures": []
    });
    let mut lines = vec![];
    for seed in ["1", "2"] {
        lines.push(make("E", seed, true));
        lines.push(make("D", seed, false));
        lines.push(make("S", seed, false));
    }
    let table = draft_tasks::table::table(&lines);
    assert!(table.contains("D shows fewer defects beyond the spread"), "{table}");
    // This seed changes only S's repeat range. It must prevent the apparent D win.
    lines.last_mut().unwrap()["pass_first"] = json!(false);
    let table = draft_tasks::table::table(&lines);
    assert!(table.contains("within the spread; keep snapshot reads with the refusal"), "{table}");
    lines.retain(|l| l["arm"] != "E");
    assert!(draft_tasks::table::table(&lines).contains("E versus D unmeasured"));
}
