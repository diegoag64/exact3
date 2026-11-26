#[path = "support/findings.rs"]
mod support;

use exact_explore_engine::Harness;
use exact_explore_runner::Prepared;
use exact_model::{Command, Schedule};
use support::{check, extends, findings};

#[test]
fn finding_kind_does_not_authorize_an_unrelated_schedule() {
    let row = findings()
        .into_iter()
        .find(|row| row.name == "timer-drop-uses-owner-refusal")
        .unwrap();
    let app = row.fixtures[0];
    let kind = row.difference.as_deref().unwrap();
    let original = row.commands(app, &row.schedule);
    let mut extension = original.clone();
    extension.insert(extension.len() - 1, Command::Delay);
    assert!(row.matches(app, kind, &extension));
    let mut unrelated = extension;
    unrelated.retain(|step| *step != Command::Drop(1));
    // A fault with the same verdict pair and final input lacks the actual cancellation.
    assert!(!row.matches(app, kind, &unrelated));
    let mut later = original.clone();
    later.push(Command::Drain);
    assert!(!extends(&later, &original));
}

#[test]
fn cold_boot_reproduces_the_recorded_recovery_gaps() {
    let mut checked = 0;
    for row in findings()
        .into_iter()
        .filter(|row| row.class == "boundary-gap")
    {
        for &app in &row.fixtures {
            let runner = Prepared::compile(app).unwrap();
            let harness = Harness::new(&runner).unwrap();
            let schedule = |tail| Schedule {
                scenario: app as u16,
                seed: 0,
                commands: row.commands(app, tail),
            };
            let case = schedule(&row.schedule);
            let law = check(&harness, &case)
                .unwrap()
                .expect("recorded recovery failure");
            assert_eq!(
                Some(format!("{:?}", law.law).as_str()),
                row.law.as_deref(),
                "{}",
                row.name
            );
            if let Some(kind) = &row.difference {
                let report = harness.compare(&runner, &case);
                assert!(
                    report.differences.iter().any(|diff| diff.kind == *kind),
                    "{report:?}"
                );
            }
            assert_eq!(
                check(&harness, &schedule(&row.control)).unwrap(),
                None,
                "{}",
                row.name
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 5);
}
