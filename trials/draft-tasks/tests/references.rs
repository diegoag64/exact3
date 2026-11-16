//! Every task's reference solution passes its acceptance script in its own
//! arm. A task whose reference fails is not a task.

use draft_tasks::accept::Verdict;
use draft_tasks::run::{attempt, Attempt};
use draft_tasks::tasks::{load, Arm, TASKS};

#[test]
fn all_36_references_pass() {
    let dir = std::env::temp_dir().join(format!("draft-tasks-refs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut failed = Vec::new();
    for (id, _) in TASKS {
        let t = match load(id) {
            Ok(t) => t,
            Err(e) => {
                failed.push(e);
                continue;
            }
        };
        for (arm, program) in [(Arm::S, &t.s), (Arm::D, &t.d), (Arm::E, &t.e)] {
            match attempt(&dir, arm, &t, program) {
                Ok(Attempt::Ran(_, Verdict::Pass)) => {}
                other => failed.push(format!("{id} {}: {other:?}", arm.name())),
            }
        }
    }
    std::fs::remove_dir_all(&dir).ok();
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

#[test]
fn the_guides_differ_only_in_the_rule_and_name_no_experiment() {
    use draft_tasks::tasks::guide;
    let s = guide(Arm::S).unwrap();
    let d = guide(Arm::D).unwrap();
    let e = guide(Arm::E).unwrap();
    let parts = |text: &str| {
        let (head, rest) = text.split_once("**Reads inside an action.**").unwrap();
        let (rule, tail) = rest.split_once("\n\n").unwrap();
        assert!(rule.lines().count() <= 6);
        (head.to_string(), rule.to_string(), tail.to_string())
    };
    let sp = parts(&s);
    for other in [&d, &e] {
        let op = parts(other);
        assert_eq!(sp.0, op.0);
        assert_eq!(sp.2, op.2);
        assert_ne!(sp.1, op.1);
    }
    assert!(!s.contains("old(") && d.contains("old(count)") && !e.contains("old("));
    assert!(e.contains("build error") && e.contains("let was = count") && e.contains("let next = count + 1"));
    let banned = ["experiment", "snapshot", "draft rule", "arm ", "other rule", "trial"];
    for (id, _) in TASKS {
        let t = load(id).unwrap();
        for text in [&s, &d, &e, &t.brief] {
            let lower = text.to_lowercase();
            for w in banned {
                assert!(!lower.contains(w), "`{w}` in {id} or a guide");
            }
            assert!(!t.brief.contains("old("), "{id}");
        }
    }
}

#[test]
fn activity_journal_mutations_are_refused() {
    let dir = std::env::temp_dir().join(format!("activity-seeds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut failures = Vec::new();
    for (id, _) in &TASKS[..6] {
        let t = load(id).unwrap();
        for (arm, program) in [(Arm::S, &t.s), (Arm::D, &t.d), (Arm::E, &t.e)] {
            let wrong_before = if arm == Arm::D { "current = auditLabel" } else { "current = eventAfter" };
            for (from, to) in [
                ("journal.concat([record])", "journal.concat([\"incorrect\"])"),
                (wrong_before, "current = eventBefore"),
                ("events + 1", "events + 2"),
            ] {
                assert!(program.contains(from));
                let seed = program.replace(from, to);
                if !matches!(attempt(&dir, arm, &t, &seed), Ok(Attempt::Ran(_, Verdict::Fail(_)))) {
                    failures.push(format!("{id} {}: {from} mutation was not an acceptance failure", arm.name()));
                }
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
