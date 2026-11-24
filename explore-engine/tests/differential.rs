#[path = "support/findings.rs"]
mod support;

use exact_explore_engine::Harness;
use exact_explore_runner::{HostPolicy, Prepared, catalogue_replays, differential::schedules};
use exact_model::{Schedule, fixtures::Fixture};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Instant,
};
use support::findings;

#[test]
fn comparable_runner_schedules() {
    let started = Instant::now();
    let mut tried = 0;
    let mut runner_admitted = 0;
    let mut matched = 0;
    let mut differed = 0;
    let mut cannot_take = 0;
    let mut not_driven = 0;
    let mut compared_steps = 0;
    let mut different_steps = 0;
    let mut skipped_steps = 0;
    let mut blocked_steps = 0;
    let mut scheduled_steps = 0;
    let mut gaps: BTreeMap<String, usize> = BTreeMap::new();
    let mut skipped: BTreeMap<&str, usize> = BTreeMap::new();
    let mut unrecorded = BTreeMap::new();
    let mut distinct = BTreeMap::new();
    let known = findings();
    let catalog = catalogue_replays().unwrap();
    let regressions = runner_regressions();
    let recovery: toml::Value = include_str!("../../explore-runner/known.toml")
        .parse()
        .unwrap();
    let recovery = recovery["gap"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| Schedule::from_text(row["schedule"].as_str().unwrap()).unwrap())
        .collect::<Vec<_>>();
    for app in Fixture::ALL {
        let prepared = Prepared::compile(app).unwrap();
        let setup_len = app.setup().len();
        for host in [HostPolicy::Discard, HostPolicy::Keep] {
            let prepared = prepared.clone().with_host(host);
            let harness = Harness::new(&prepared).unwrap();
            let named = catalog
                .iter()
                .filter(|(_, policy, s, _)| *policy == host && s.scenario == app as u16)
                .flat_map(|(_, _, s, control)| [s.clone(), control.clone()]);
            let cases = schedules(&prepared, 2).into_iter().chain(named).chain(
                recovery
                    .iter()
                    .chain(&regressions)
                    .filter(|s| s.scenario == app as u16)
                    .cloned(),
            );
            for case in cases {
                tried += 1;
                scheduled_steps += case.commands.len();
                let report = harness.compare(&prepared, &case);
                runner_admitted += usize::from(report.runner_cannot_take.is_none());
                compared_steps += report.compared;
                different_steps += report
                    .differences
                    .iter()
                    .map(|diff| diff.step)
                    .collect::<BTreeSet<_>>()
                    .len();
                skipped_steps += report.not_driven.len();
                blocked_steps += report.blocked_steps;
                for (_, reason) in &report.not_driven {
                    *skipped.entry(reason).or_default() += 1;
                }
                let blocked = [report.runner_cannot_take, report.engine_cannot_take];
                if !report.differences.is_empty() {
                    differed += 1;
                } else if blocked.iter().any(Option::is_some) {
                    cannot_take += 1;
                } else if report.compared == 0
                    || report.not_driven.iter().any(|(step, _)| *step >= setup_len)
                {
                    not_driven += 1;
                } else {
                    matched += 1;
                }
                for reason in blocked.into_iter().flatten() {
                    *gaps.entry(reason.lacks).or_default() += 1;
                }
                for diff in report.differences {
                    let prefix = &case.commands[..=diff.step];
                    *distinct.entry((app as u16, diff.kind.clone())).or_insert(0) += 1;
                    if !known.iter().any(|row| row.matches(app, &diff.kind, prefix)) {
                        let key = (app as u16, diff.kind);
                        let text = Schedule {
                            commands: prefix.to_vec(),
                            ..case.clone()
                        }
                        .to_text();
                        let entry = unrecorded
                            .entry(key)
                            .or_insert_with(|| (0, text.clone(), diff.detail.clone()));
                        entry.0 += 1;
                        if text.len() < entry.1.len() {
                            entry.1 = text;
                            entry.2 = diff.detail;
                        }
                    }
                }
            }
        }
    }
    for (why, count) in gaps {
        println!("cannot-take {count}: {why}");
    }
    for (why, count) in skipped {
        println!("not-driven {count}: {why}");
    }
    for ((app, kind), (count, schedule, detail)) in &unrecorded {
        println!("Unrecorded {app} {kind} ({count}): {detail}\n{schedule}");
    }
    println!(
        "Replay {tried} tried, {runner_admitted} runner-admitted, {matched} matched, {differed} differed, {cannot_take} cannot-take, {not_driven} not-driven"
    );
    println!(
        "Steps {scheduled_steps} scheduled, {compared_steps} compared, {} matched, {different_steps} differed, {skipped_steps} not-driven, {blocked_steps} cannot-take, {:.3}s",
        compared_steps - different_steps,
        started.elapsed().as_secs_f64()
    );
    println!("Observed difference kinds: {distinct:?}");
    assert_eq!(tried, matched + differed + cannot_take + not_driven);
    assert_eq!(
        scheduled_steps,
        compared_steps + skipped_steps + blocked_steps
    );
    assert!(
        matched >= 1_000 && compared_steps >= 15_000,
        "require a driven comparison over the generated corpus"
    );
    assert!(
        unrecorded.is_empty(),
        "{} unrecorded fixture and difference kinds",
        unrecorded.len()
    );
}

fn runner_regressions() -> Vec<Schedule> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../explore-runner/tests/regression");
    let mut paths = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("schedule" | "control")
            )
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths
        .iter()
        .map(|path| Schedule::from_text(&fs::read_to_string(path).unwrap()).unwrap())
        .collect()
}
