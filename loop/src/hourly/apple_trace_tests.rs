use super::{commands_for, jobs_for, schedule, unit_for};
use crate::units::Units;
use std::{collections::BTreeMap, path::Path};

#[derive(serde::Deserialize)]
struct Observation {
    command: String,
    writes: Vec<String>,
    #[serde(default)]
    simctl: Vec<String>,
    #[serde(default)]
    slots: Option<usize>,
}

fn jobs(root: &Path) -> Vec<schedule::Job> {
    let units = Units::load(root, None).unwrap();
    let commands = commands_for(&units, crate::units::Platform::Macos);
    let mut jobs = jobs_for(&units, &commands);
    for (job, command) in jobs.iter_mut().zip(&commands) {
        if let Some(unit) = unit_for(&units, command) {
            job.command.clone_from(&unit.check);
        }
    }
    jobs
}

fn observations() -> Vec<Observation> {
    serde_json::from_str(include_str!("apple-trace.json")).unwrap()
}

fn follows(jobs: &[schedule::Job], reader: usize, writer: usize) -> bool {
    jobs[reader].after.iter().any(|&parent| parent == writer || follows(jobs, parent, writer))
}

fn conflicts(jobs: &[schedule::Job], observations: &[Observation]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut writers = BTreeMap::<&str, Vec<usize>>::new();
    for row in observations {
        let matches: Vec<_> = jobs
            .iter()
            .enumerate()
            .filter_map(|(i, job)| (job.command == row.command).then_some(i))
            .collect();
        let [i] = matches[..] else {
            errors.push(format!("refresh Apple trace for {:?}", row.command));
            continue;
        };
        for path in &row.writes {
            let previous = writers.entry(path).or_default();
            for &j in previous.iter() {
                if i != j
                    && !follows(jobs, i, j)
                    && !follows(jobs, j, i)
                    && schedule::next(jobs, &[i], &[j]).is_some()
                    && schedule::next(jobs, &[j], &[i]).is_some()
                {
                    errors.push(format!(
                        "{path}: {:?} can write beside {:?}",
                        jobs[i].command, jobs[j].command
                    ));
                }
            }
            previous.push(i);
        }
    }
    errors
}

pub(crate) fn shared_products(root: &Path) {
    let mut jobs = jobs(root);
    let observations = observations();
    let failures = conflicts(&jobs, &observations);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for row in &mut jobs {
        if row.command.contains("--test accessibility") {
            row.exclusive.retain(|r| r != "target/skelios/device-hello-release");
        }
    }
    let failures = conflicts(&jobs, &observations);
    assert!(
        failures.iter().any(|error| error.contains("device-hello-release/Bridge.h")
            && error.contains("--test accessibility")
            && error.contains("--test carrier")),
        "{failures:?}"
    );
}

fn unreserved_devices(
    jobs: &[schedule::Job],
    commands: impl IntoIterator<Item = String>,
) -> Vec<String> {
    commands
        .into_iter()
        .filter(|command| {
            !jobs.iter().any(|job| {
                job.command == *command && job.exclusive.iter().any(|r| r == "simulator")
            })
        })
        .collect()
}

fn undersized_slots(jobs: &[schedule::Job], observations: &[Observation]) -> Vec<String> {
    observations
        .iter()
        .filter_map(|row| Some((&row.command, row.slots?)))
        .filter(|(command, slots)| {
            !jobs.iter().any(|job| job.command == **command && job.simulator_slots >= *slots)
        })
        .map(|(command, slots)| format!("{command} needs {slots} simulator slots"))
        .collect()
}

pub(crate) fn simulator_resources(root: &Path) {
    let mut jobs = jobs(root);
    let image = jobs
        .iter()
        .find(|job| job.command.contains("--test images image_product_compares"))
        .unwrap()
        .command
        .clone();
    let observed = observations();
    let unsafe_rows = undersized_slots(&jobs, &observed);
    assert!(unsafe_rows.is_empty(), "{}", unsafe_rows.join("\n"));
    for (row, slots) in observed.iter().filter_map(|row| Some((row, row.slots?))) {
        let mut seed = jobs.clone();
        seed.iter_mut().find(|job| job.command == row.command).unwrap().simulator_slots = slots - 1;
        assert_eq!(
            undersized_slots(&seed, &observed),
            [format!("{} needs {slots} simulator slots", row.command)]
        );
    }
    let commands: Vec<_> = observed
        .into_iter()
        .filter(|row| row.simctl.iter().any(|call| matches!(call.as_str(), "create" | "boot")))
        .map(|row| row.command)
        .collect();
    assert!(commands.contains(&image), "the trace must include the image product's simulator");
    let unreserved = unreserved_devices(&jobs, commands.clone());
    assert!(unreserved.is_empty(), "simctl create or boot without simulator: {unreserved:?}");
    jobs.iter_mut()
        .find(|job| job.command == image)
        .unwrap()
        .exclusive
        .retain(|r| r != "simulator");
    assert_eq!(unreserved_devices(&jobs, commands), [image]);
}

#[test]
#[cfg(target_os = "macos")]
fn real_simctl_guard_refuses_unreserved_creation_and_boot() {
    let root = std::env::temp_dir();
    let mut guard = super::artifacts::Guard::new(&root, &root, false, 1).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let create = "xcrun simctl create slot-seed invalid-device-type invalid-runtime";
    let boot = "xcrun simctl boot 00000000-0000-0000-0000-000000000000";
    for command in [create, boot] {
        let seed = guard.shell(command, deadline).unwrap();
        assert_eq!(seed.code, Some(125));
        assert!(seed.log.contains("simulator-unreserved"), "{}", seed.log);
    }
    guard.simulator = true;
    let control = guard.shell("xcrun simctl list runtimes -j", deadline).unwrap();
    assert!(control.success, "{}", control.log);
    for command in [create, boot] {
        let refused = guard.shell(command, deadline).unwrap();
        assert!(
            !refused.success && !refused.log.contains("simulator-unreserved"),
            "{}",
            refused.log
        );
    }
}
