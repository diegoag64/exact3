#[path = "support/findings.rs"]
mod support;

use exact_explore_engine::Harness;
use exact_explore_runner::Prepared;
use exact_model::{Command, Schedule};
use support::{check, extends, findings, minimize};

#[test]
fn named_engine_defect_still_reproduces_and_control_passes() {
    let mut checked = 0;
    for row in findings()
        .into_iter()
        .filter(|row| row.class == "engine-defect")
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
            let control = schedule(&row.control);
            let observes = |schedule: &Schedule| {
                let comparison = harness.compare(&runner, schedule);
                comparison.differences.iter().any(|diff| {
                    diff.step + 1 == schedule.commands.len()
                        && Some(diff.kind.as_str()) == row.difference.as_deref()
                })
            };
            assert!(
                observes(&case),
                "{} {app:?}: {:?}",
                row.name,
                harness.compare(&runner, &case)
            );
            assert_eq!(
                minimize(case.clone(), observes),
                case,
                "{} {app:?}",
                row.name
            );
            let control = harness.compare(&runner, &control);
            assert!(
                control.differences.is_empty() && control.compared > 0,
                "{}: {control:?}",
                row.name
            );
            checked += 1;
        }
    }
    println!("{checked} minimized trapped replies and controls");
    assert_eq!(checked, 6);
}

#[test]
fn finding_kind_does_not_authorize_an_unrelated_schedule() {
    let row = findings()
        .into_iter()
        .find(|row| row.class == "engine-defect")
        .unwrap();
    let app = row.fixtures[0];
    let kind = row.difference.as_deref().unwrap();
    let original = row.commands(app, &row.schedule);
    let mut extension = original.clone();
    extension.insert(extension.len() - 1, Command::Delay);
    assert!(row.matches(app, kind, &extension));
    let mut unrelated = extension;
    unrelated.retain(|step| *step != Command::RefuseNext);
    // A fault with the same verdict pair and final input lacks the actual refusal trigger.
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
