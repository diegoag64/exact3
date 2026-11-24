#[path = "support/findings.rs"]
mod records;
#[path = "search/support.rs"]
mod support;

use exact_explore_engine::Harness;
use exact_explore_runner::{Prepared, search_checked_detailed};
use exact_model::{
    Answer, Call, Command, Completion, DoorSubject, Life, OwnerKind, PressMode, SyncCall, Verdict,
    fixtures::Fixture,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use support::{BOUND, Corpus, SEED, STEPS};

#[test]
fn ten_counterparts_at_runner_bounds() {
    let started = Instant::now();
    let mut total = (0, 0);
    let mut runner_total = (0, 0);
    let mut found = BTreeSet::new();
    let mut unrecorded = BTreeMap::new();
    let table = records::findings();
    for app in Fixture::ALL {
        let prepared = Prepared::compile(app).unwrap();
        let harness = Harness::new(&prepared).unwrap();
        let result = Corpus {
            harness: &harness,
            app,
        }
        .search();
        assert_eq!(result.exhaustive.bound, BOUND, "{app:?} exhaustive");
        assert_eq!(result.seeded.transitions, STEPS, "{app:?} seeded");
        let runner = search_checked_detailed(&prepared, app, BOUND, SEED, STEPS);
        let states = result.exhaustive.states + result.seeded.states;
        let edges = result.exhaustive.transitions + result.seeded.transitions;
        let runner_states = runner.exhaustive.states + runner.seeded.states;
        let runner_edges = runner.exhaustive.transitions + runner.seeded.transitions;
        total.0 += states;
        total.1 += edges;
        runner_total.0 += runner_states;
        runner_total.1 += runner_edges;
        println!(
            "{app:?}: engine ({states}, {edges}), runner ({runner_states}, {runner_edges}), {} unavailable kinds, {} failed edges",
            result.unavailable.len(),
            result.roots.len()
        );
        println!(
            "  exhaustive engine ({}, {}), runner ({}, {}), seeded engine ({}, {}), runner ({}, {})",
            result.exhaustive.states,
            result.exhaustive.transitions,
            runner.exhaustive.states,
            runner.exhaustive.transitions,
            result.seeded.states,
            result.seeded.transitions,
            runner.seeded.states,
            runner.seeded.transitions
        );
        for failure in result.roots {
            let law = format!("{:?}", failure.law);
            if found.insert((
                law.clone(),
                failure
                    .schedule
                    .commands
                    .iter()
                    .map(Command::to_text)
                    .collect::<Vec<_>>(),
                app as u16,
            )) && !table
                .iter()
                .any(|row| row.matches(app, &law, &failure.schedule.commands))
            {
                let text = failure.schedule.to_text();
                let key = (app as u16, law);
                let entry = unrecorded
                    .entry(key)
                    .or_insert_with(|| (0, text.clone(), failure.detail.clone()));
                entry.0 += 1;
                if text.len() < entry.1.len() {
                    entry.1 = text;
                    entry.2 = failure.detail;
                }
            }
        }
    }
    for ((app, law), (count, schedule, detail)) in &unrecorded {
        println!("Unrecorded {app} {law} ({count}): {detail}\n{schedule}");
    }
    println!(
        "Engine {total:?}, runner {runner_total:?}, {} distinct failing histories, {:.3}s",
        found.len(),
        started.elapsed().as_secs_f64()
    );
    assert!(total.0 >= 2_000 && total.1 >= 3_000);
    assert!(
        unrecorded.is_empty(),
        "{} unrecorded fixture and law pairs",
        unrecorded.len()
    );
}

fn post(owner: u64) -> Command {
    Command::Call {
        call: Call::Posted,
        owner,
        action: 0,
    }
}

fn reply(ticket: u64) -> Command {
    Command::Deliver {
        ticket,
        completion: Completion {
            sequence: 0,
            answer: Answer::Value(1),
        },
    }
}

#[test]
fn fixture_controls_take_the_representable_families() {
    let app = Fixture::RetiredReply;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut subject = harness.subject(PressMode::Posted);
    for command in app.setup() {
        subject.try_step(command).unwrap();
    }
    subject
        .try_step(Command::Create {
            parent: 2,
            kind: OwnerKind::Argument,
            key: 4,
        })
        .unwrap();
    assert_eq!(subject.try_step(post(4)).unwrap().verdict, Verdict::Queued);
    assert_eq!(subject.not_driven(), None);
    assert_eq!(
        subject.try_step(Command::Drain).unwrap().verdict,
        Verdict::Accepted
    );
    assert_eq!(
        subject.try_step(Command::Drop(1)).unwrap().verdict,
        Verdict::Accepted
    );
    assert_eq!(
        subject.try_step(reply(1)).unwrap().verdict,
        Verdict::Cancelled
    );
    assert_eq!(subject.try_step(reply(2)).unwrap().observation.state[&0], 1);

    let app = Fixture::Counter;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut subject = harness.subject(PressMode::Posted);
    for command in app.setup() {
        subject.try_step(command).unwrap();
    }
    assert_eq!(subject.try_step(post(3)).unwrap().verdict, Verdict::Queued);
    let response = subject
        .try_step(Command::Call {
            call: Call::Sync(SyncCall::Press),
            owner: 3,
            action: 4,
        })
        .unwrap();
    assert_eq!(response.verdict, Verdict::Accepted);
    assert_eq!(response.observation.state[&0], 12);
    assert_eq!(
        subject.try_step(Command::Drain).unwrap().verdict,
        Verdict::Idle
    );
}

#[test]
fn lifecycle_reload_and_checkpoint_refuse_without_touching_records() {
    for (app, command, why) in [
        (Fixture::Counter, Command::Suspend, "suspend"),
        (Fixture::Counter, Command::Resume, "resume"),
        (
            Fixture::RetiredReply,
            Command::Life {
                owner: 3,
                life: Life::HiddenPaused,
            },
            "pause",
        ),
        (Fixture::Timer, Command::Reload, "reload"),
        (Fixture::Durable, Command::Reload, "reload"),
        (Fixture::Subscription, reply(1), "stream"),
    ] {
        let prepared = Prepared::compile(app).unwrap();
        let harness = Harness::new(&prepared).unwrap();
        let mut subject = harness.subject(PressMode::Posted);
        for command in app.setup() {
            subject.try_step(command).unwrap();
        }
        let before = subject.observe();
        let records = subject.records();
        assert!(subject.try_step(command).unwrap_err().lacks.contains(why));
        assert_eq!(subject.observe(), before);
        assert_eq!(subject.records(), records);
    }
    let app = Fixture::Durable;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut model = app.model();
    for command in app.setup() {
        model.step(command);
    }
    let mut subject = harness.subject(PressMode::Posted);
    let before = subject.observe();
    let image = Command::RestoreFrom(Box::new(model.into_durable()));
    assert!(
        subject
            .try_step(image)
            .unwrap_err()
            .lacks
            .contains("checkpoint")
    );
    assert_eq!(subject.observe(), before);
    assert!(subject.records().is_empty());
}
