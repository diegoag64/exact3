//! Guide omission, recording and aggregation are checked independently.
use draft_tasks::tasks::{guide_for, load, Arm, Guide};
use serde_json::json;

#[test]
fn omission_removes_the_rule_for_every_arm() {
    let guides: Vec<_> = [Arm::S, Arm::D, Arm::E].map(|a| guide_for(a, Guide::NoRule).unwrap()).into();
    assert_eq!(guides[0], guides[1]);
    assert_eq!(guides[1], guides[2]);
    assert!(!guides[0].contains("Reads inside an action"));
    assert!(!guides[0].contains("old("));
    // Seed: retaining one arm's rule must fail the same equality check.
    assert_ne!(guides[0], guide_for(Arm::D, Guide::Full).unwrap());
    assert!(Guide::parse("missing").is_err());
}

#[test]
fn a_trial_records_the_condition_and_uses_it_on_repairs() {
    let task = load("01").unwrap();
    let dir = std::env::temp_dir().join(format!("condition-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fixed"), &task.e).unwrap();
    std::fs::write(dir.join("first"), &task.s).unwrap();
    let command = format!("if grep -q 'Reads inside an action'; then exit 9; elif test \"$DRAFT_TASKS_ATTEMPT\" = 1; then cat '{}'; else cat '{}'; fi", dir.join("first").display(), dir.join("fixed").display());
    let line = draft_tasks::trial::run_with_guide(Arm::E, Guide::NoRule, &task, "1", &command, Some("fixture"), &dir).unwrap();
    assert_eq!(line["condition"], "norule");
    assert_eq!(line["attempts"], 2);
    assert_eq!(line["pass"], true);
    let lost = draft_tasks::trial::run_with_guide(Arm::E, Guide::NoRule, &task, "lost", "cat >/dev/null; exit 7", Some("fixture"), &dir).unwrap();
    assert_eq!(lost["outcome"], "author-failed");
    assert_eq!(lost["author_pids"].as_array().unwrap().len(), 1);
    let repair = draft_tasks::trial::repair_prompt_for(Arm::E, Guide::NoRule, &task, "bad", "refusal").unwrap();
    assert!(!repair.contains("Reads inside an action"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn conditions_and_authors_are_never_pooled() {
    let mut lines = vec![];
    for condition in ["full", "norule"] {
        for author in ["author-1", "author-2"] {
            for seed in ["1", "2", "3"] {
                for arm in ["S", "D", "E"] {
                    let bad = condition == "norule" && author == "author-1" && arm == "E";
                    lines.push(json!({"condition":condition,"author":author,"arm":arm,"seed":seed,"task":"01","kind":"read-after-write",
                        "outcome":"pass","pass":true,"pass_first":!bad,"attempts":if bad {2} else {1},
                        "failures":if bad {vec![json!({"attempt":1,"kind":"compile","cause":"read-after-write"})]} else {vec![]}}));
                }
            }
        }
    }
    let table = draft_tasks::table::table(&lines);
    assert!(table.contains("condition full"));
    assert!(table.contains("condition norule"));
    assert!(table.contains("author author-1"));
    assert!(table.contains("author author-2"));
    assert!(table.contains("first-attempt silent / refused / other: 0 / 3 / 0"), "{table}");
    assert!(table.contains("one-repair recoveries after refusal: 3"), "{table}");
    let two: Vec<_> = lines.iter().filter(|l| l["seed"] != "3").cloned().collect();
    assert!(draft_tasks::table::table(&two).contains("incomplete or unmatched repeats; no conclusion"));
    let mut duplicate = lines.clone(); duplicate.push(lines[0].clone());
    assert!(draft_tasks::table::table(&duplicate).contains("incomplete or unmatched repeats; no conclusion"));
    // Seed: a missing cell must prevent a decision, even if the means differ.
    lines.pop();
    assert!(draft_tasks::table::table(&lines).contains("incomplete or unmatched repeats; no conclusion"));
}
