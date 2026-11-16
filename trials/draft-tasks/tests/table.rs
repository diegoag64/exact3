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
    // S: seed 1 has 2 defects, seed 2 none (mean 1, range 2); D: none (mean 0, range 0).
    assert!(t.contains("author a, arm S: seed 1: 2 of 2, seed 2: 0 of 2 (mean 1.00, range 2)"), "{t}");
    assert!(t.contains("S minus D, summed over authors: 1.00; spread (each author's larger range across repeats, summed): 2; within the spread"), "{t}");
}
