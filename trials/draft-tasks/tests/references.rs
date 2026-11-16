//! Every task's reference solution passes its acceptance script in its own
//! arm. A task whose reference fails is not a task.

use draft_tasks::accept::Verdict;
use draft_tasks::run::{attempt, Attempt};
use draft_tasks::tasks::{load, Arm, TASKS};

#[test]
fn all_24_references_pass() {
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
        for (arm, program) in [(Arm::S, &t.s), (Arm::D, &t.d)] {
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
    let (s, d) = (guide(Arm::S).unwrap(), guide(Arm::D).unwrap());
    let (sl, dl): (Vec<&str>, Vec<&str>) = (s.lines().collect(), d.lines().collect());
    let same_head = sl.iter().zip(&dl).take_while(|(a, b)| a == b).count();
    let same_tail = sl.iter().rev().zip(dl.iter().rev()).take_while(|(a, b)| a == b).count();
    let s_only = &sl[same_head..sl.len() - same_tail];
    let d_only = &dl[same_head..dl.len() - same_tail];
    assert!(s_only.len() <= 6 && d_only.len() <= 6, "{s_only:?} {d_only:?}");
    assert!(s_only[0].starts_with("**Reads inside an action.**") && d_only[0].starts_with("**Reads inside an action.**"));
    assert!(!s.contains("old(") && d.contains("old(count)"));
    let banned = ["experiment", "snapshot", "draft rule", "arm ", "other rule", "trial"];
    for (id, _) in TASKS {
        let t = load(id).unwrap();
        for text in [&s, &d, &t.brief] {
            let lower = text.to_lowercase();
            for w in banned {
                assert!(!lower.contains(w), "`{w}` in {id} or a guide");
            }
            assert!(!t.brief.contains("old("), "{id}");
        }
    }
}
