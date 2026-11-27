#[path = "support/findings.rs"]
mod support;

use exact_explore_engine::Harness;
use exact_explore_runner::Prepared;
use exact_model::{
    Answer, Command, Completion, DoorSubject, PressMode, Schedule, Verdict, fixtures::Fixture,
};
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
fn cold_boot_pins_kept_slots_and_missing_recovery_attempts() {
    let mut checked = 0;
    for row in support::contracts()
        .into_iter()
        .filter(|row| row.law.as_deref() == Some("DurableOnceOrUnknown"))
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
            let mut model = app.model();
            let mut engine = harness.subject(PressMode::Posted);
            let (last, prefix) = case.commands.split_last().unwrap();
            assert_eq!(*last, Command::Restore);
            for command in prefix {
                let expected = model.step(command.clone());
                let actual = engine.try_step(command.clone()).unwrap();
                assert_eq!(expected.verdict, actual.verdict);
                assert_eq!(expected.observation.state, actual.observation.state);
            }
            let expected = model.step(last.clone());
            let actual = engine.try_step(last.clone()).unwrap();
            assert_eq!(expected.verdict, Verdict::Accepted);
            assert_eq!(actual.verdict, Verdict::Accepted);
            assert_eq!(engine.not_driven(), None);
            assert_eq!(
                actual.observation.state,
                Fixture::Counter.model().observe().state
            );
            assert!(actual.records.last().unwrap().released.is_empty());
            let model_released = &expected.records.last().unwrap().released;
            match row.name.as_str() {
                "cold-restore-loses-acknowledged-slot" => {
                    assert_eq!(expected.observation.state[&2], 1);
                    assert!(model_released.is_empty());
                }
                "cold-restore-loses-acknowledged-answer" => {
                    assert_eq!(expected.observation.state[&0], -1);
                    assert!(model_released.is_empty());
                }
                _ => {
                    assert_eq!(model_released, &[2]);
                    assert_eq!(engine.problems(), &["Engine issued no work for {2}"]);
                }
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 5);
}

#[test]
fn retired_clock_arms_keep_their_named_boundary_refusal() {
    assert_eq!(clock_contract(|_, verdict| verdict), (21, vec![]));
}

#[test]
fn clock_contract_refuses_a_changed_model_or_host_verdict() {
    for changed_side in [false, true] {
        let (checked, failures) = clock_contract(|is_model, verdict| {
            if is_model == changed_side {
                Verdict::Accepted
            } else {
                verdict
            }
        });
        assert_eq!(checked, 21);
        assert_eq!(failures.len(), 21);
        assert!(failures.iter().all(|failure| failure.contains("verdict/")));
        println!(
            "Clock verdict seed refused {} schedules: {}",
            failures.len(),
            failures[0]
        );
    }
}

fn clock_contract(
    report: impl Fn(bool, exact_model::Verdict) -> exact_model::Verdict,
) -> (usize, Vec<String>) {
    let rows = support::contracts().into_iter().filter(|row| {
        row.class == "interface-coarser-than-model" && row.fixtures == [Fixture::Timer]
    });
    let mut checked = 0;
    let mut failures = vec![];
    for row in rows {
        for &app in &row.fixtures {
            let runner = Prepared::compile(app).unwrap();
            let harness = Harness::new(&runner).unwrap();
            for (tail, control) in row
                .schedules()
                .map(|tail| (tail, false))
                .chain([(&*row.control, true)])
            {
                let mut model = app.model();
                let mut engine = harness.clock_subject(PressMode::Posted);
                let commands = row.commands(app, tail);
                let (last, prefix) = commands.split_last().expect("clock delivery");
                for command in prefix {
                    model.step(command.clone());
                    engine.try_step(command.clone()).unwrap();
                }
                let before = engine.observe().state;
                let expected = model.step(last.clone());
                let observed = engine.try_step(last.clone()).unwrap();
                assert_eq!(engine.not_driven(), None, "{}", row.name);
                assert_eq!(
                    observed.observation.state, expected.observation.state,
                    "{}",
                    row.name
                );
                if !control || observed.verdict == Verdict::OwnerGone {
                    assert_eq!(observed.observation.state, before, "{}", row.name);
                }
                if control {
                    assert_eq!(observed.verdict, expected.verdict, "{}", row.name);
                    continue;
                }
                checked += 1;
                let pair = format!(
                    "verdict/{:?}/{:?}",
                    report(true, expected.verdict),
                    report(false, observed.verdict)
                );
                if Some(pair.as_str()) != row.difference.as_deref() {
                    failures.push(format!(
                        "{}: expected {:?}, got {pair}",
                        row.name, row.difference
                    ));
                }
            }
        }
    }
    (checked, failures)
}

#[test]
fn independent_mutation_slots_agree() {
    let rows = support::independent();
    let mut checked = 0;
    let mut failures = vec![];
    for row in rows {
        for &app in &row.fixtures {
            let runner = Prepared::compile(app).unwrap();
            let harness = Harness::new(&runner).unwrap();
            for tail in row.schedules().chain([row.control.as_str()]) {
                let commands = row.commands(app, tail);
                let steps = commands.len() - 3; // The three fixture-owner creations supply only the witness.
                let report = harness.compare(
                    &runner,
                    &Schedule {
                        scenario: app as u16,
                        seed: 0,
                        commands,
                    },
                );
                if report.compared != steps
                    || report.runner_cannot_take.is_some()
                    || report.engine_cannot_take.is_some()
                    || !report.differences.is_empty()
                {
                    failures.push(format!("{}: {report:?}", row.name));
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 5);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn stale_clock_work_leaves_the_replacement_armed() {
    let mut checked = 0;
    for row in support::contracts()
        .into_iter()
        .filter(|row| row.name.starts_with("replacement-timer-"))
    {
        let app = Fixture::Timer;
        let harness = Harness::new(&Prepared::compile(app).unwrap()).unwrap();
        let commands = row.commands(app, &row.schedule);
        let stale = commands.len() - 2;
        let mut model = app.model();
        let mut engine = harness.subject(PressMode::Posted);
        for (index, command) in commands.into_iter().enumerate() {
            let before = engine.observe().state;
            let expected = model.step(command.clone());
            let actual = engine.try_step(command.clone()).unwrap();
            match (index, &command) {
                (_, Command::Drop(1)) => {
                    assert_eq!(index, stale);
                    assert_eq!(expected.verdict, Verdict::Dropped);
                    assert_eq!(engine.not_driven(), Some("the arm has already retired"));
                    assert!(!engine.cancelled_work());
                    assert_eq!(actual.observation.state, before);
                }
                (_, Command::Deliver { ticket: 1, .. }) => {
                    assert_eq!(index, stale);
                    assert_eq!(expected.verdict, Verdict::Accepted);
                    assert_eq!(actual.verdict, Verdict::OwnerGone);
                    assert_eq!(engine.not_driven(), None);
                    assert_eq!(actual.observation.state, before);
                    let seeded = replacement_wake(&harness, &row, true);
                    assert_eq!(seeded, Err(Verdict::OwnerGone));
                }
                (_, Command::Deliver { ticket: 2, .. }) => {
                    assert_eq!(index, stale + 1);
                    assert_eq!(expected.verdict, Verdict::Accepted);
                    assert_eq!(engine.not_driven(), None);
                    assert_eq!(accepted_replacement(&actual, before[&0]), Ok(()));
                    println!(
                        "{}: replacement accepted; p0={}",
                        row.name, actual.observation.state[&0]
                    );
                }
                _ => {
                    assert_eq!(
                        actual.verdict, expected.verdict,
                        "{}: {command:?}",
                        row.name
                    );
                    assert_eq!(actual.observation.state, expected.observation.state);
                }
            }
            assert!(
                engine.problems().is_empty(),
                "{command:?}: {:?}",
                engine.problems()
            );
        }
        assert_eq!(replacement_wake(&harness, &row, false), Ok(()));
        checked += 1;
    }
    assert_eq!(checked, 2);
}

fn accepted_replacement(actual: &exact_model::Response, before: i64) -> Result<(), Verdict> {
    if actual.verdict != Verdict::Accepted {
        return Err(actual.verdict);
    }
    assert_eq!(actual.observation.state[&0], before - 1);
    Ok(())
}

fn replacement_wake(
    harness: &Harness,
    row: &support::Finding,
    disarm_after_stale: bool,
) -> Result<(), Verdict> {
    let mut engine = harness.subject(PressMode::Posted);
    let tail = if disarm_after_stale {
        &row.schedule
    } else {
        &row.control
    };
    let commands = row.commands(Fixture::Timer, tail);
    let (wake, prefix) = commands.split_last().unwrap();
    assert!(matches!(wake, Command::Deliver { ticket: 2, .. }));
    for command in prefix {
        engine.try_step(command.clone()).unwrap();
    }
    if disarm_after_stale {
        let dropped = engine.try_step(Command::Drop(2)).unwrap();
        assert_eq!(dropped.verdict, Verdict::Accepted);
        assert!(engine.cancelled_work());
    }
    let before = engine.observe().state[&0];
    let actual = engine.try_step(wake.clone()).unwrap();
    assert_eq!(engine.not_driven(), None);
    accepted_replacement(&actual, before)
}

#[test]
fn durable_reload_and_checkpoint_import_pin_the_model_and_boundary() {
    // The census refuses a new boundary input; this refuses an explorer that starts
    // driving either step through an existing one, and a model that stops recovering.
    let app = Fixture::Durable;
    let runner = Prepared::compile(app).unwrap();
    let harness = Harness::new(&runner).unwrap();
    let setup = app.setup();
    let reply = Command::Deliver {
        ticket: 1,
        completion: Completion {
            sequence: 0,
            answer: Answer::Value(1),
        },
    };
    let mut model = app.model();
    let mut engine = harness.subject(PressMode::Posted);
    for command in &setup {
        model.step(command.clone());
        engine.try_step(command.clone()).unwrap();
    }
    let image = model.clone().into_durable();
    let old_generation = model.observe().generation;
    let reloaded = model.step(Command::Reload);
    assert_eq!(reloaded.verdict, Verdict::Accepted);
    assert_eq!(reloaded.observation.generation, old_generation + 1);
    assert!(reloaded.records.last().unwrap().released.is_empty());
    assert_unchanged_refusal(&mut engine, Command::Reload, "no code reload");
    for delivered in [model.step(reply.clone()), engine.try_step(reply).unwrap()] {
        assert_eq!(delivered.verdict, Verdict::Accepted);
        assert_eq!(delivered.observation.state[&0], 1);
    }

    let mut model = app.model();
    let mut engine = harness.subject(PressMode::Posted);
    model.step(Command::End);
    engine.try_step(Command::End).unwrap();
    let import = Command::RestoreFrom(Box::new(image));
    let recovered = model.step(import.clone());
    assert_eq!(recovered.verdict, Verdict::Accepted);
    assert_eq!(recovered.records.last().unwrap().released, [1, 2]);
    assert!(!recovered.observation.ended);
    assert_unchanged_refusal(&mut engine, import, "no durable checkpoint import");
    assert!(engine.observe().ended);
    let reopened = engine.try_step(Command::Restore).unwrap();
    assert_eq!(reopened.verdict, Verdict::Accepted);
    assert!(reopened.records.last().unwrap().released.is_empty());
}

fn assert_unchanged_refusal(
    engine: &mut exact_explore_engine::Subject<'_>,
    command: Command,
    reason: &str,
) {
    let before = engine.observe();
    let records = engine.records();
    let refusal = engine.try_step(command).unwrap_err();
    assert!(refusal.lacks.contains(reason), "{refusal}");
    assert_eq!(engine.observe(), before);
    assert_eq!(engine.records(), records);
}

#[test]
fn refusing_a_second_send_keeps_the_first_reply_live() {
    let app = Fixture::RetiredReply;
    let runner = Prepared::compile(app).unwrap();
    let harness = Harness::new(&runner).unwrap();
    let mut engine = harness.subject(PressMode::Posted);
    let mut model = app.model();
    for command in app.setup().into_iter().chain([
        Command::RefuseNext,
        Command::Call {
            call: exact_model::Call::Posted,
            owner: 3,
            action: 0,
        },
    ]) {
        model.step(command.clone());
        engine.try_step(command).unwrap();
    }
    let initial = engine.observe().state;
    let actual = engine.try_step(Command::Drain).unwrap();
    assert_eq!(actual.verdict, Verdict::CommitRefused);
    assert_eq!(actual.verdict, model.step(Command::Drain).verdict);
    assert_eq!(actual.observation.state, initial);
    assert!(actual.records.last().unwrap().released.is_empty());
    assert!(engine.problems().is_empty());

    let reply = Command::Deliver {
        ticket: 1,
        completion: Completion {
            sequence: 0,
            answer: Answer::Value(1),
        },
    };
    let expected = model.step(reply.clone());
    let actual = engine.try_step(reply).unwrap();
    assert_eq!(expected.verdict, Verdict::Accepted);
    assert_eq!(actual.verdict, expected.verdict);
    assert_eq!(actual.observation.state, expected.observation.state);
    assert_eq!(actual.observation.state[&0], 1);
}

#[test]
fn session_suspension_schedule_and_control_agree() {
    let row = support::comparisons()
        .into_iter()
        .find(|row| row.name == "session-suspend-resume")
        .unwrap();
    let mut matched = 0;
    let mut suspended = 0;
    for app in row.fixtures.iter().copied() {
        for (label, tail) in [("schedule", &row.schedule), ("control", &row.control)] {
            let prepared = Prepared::compile(app).unwrap();
            let harness = Harness::new(&prepared).unwrap();
            let mut model = app.model();
            let mut engine = harness.subject(PressMode::Posted);
            for command in row.commands(app, tail) {
                let expected = model.step(command.clone());
                let actual = engine.try_step(command.clone()).unwrap();
                assert_eq!(actual.verdict, expected.verdict, "{app:?} {command:?}");
                assert_eq!(actual.observation.state, expected.observation.state);
                assert_eq!(actual.observation.queued, expected.observation.queued);
                assert!(engine.problems().is_empty(), "{:?}", engine.problems());
                if actual.verdict == Verdict::Suspended {
                    suspended += 1;
                }
            }
            assert_eq!(engine.observe().state[&0], 1);
            println!("{} {app:?} {label} AGREE", row.name);
            matched += 1;
        }
    }
    assert_eq!((matched, suspended), (4, 4));
}

#[test]
fn armed_timer_reload_has_no_live_plan_replacement_input() {
    let row = support::contracts()
        .into_iter()
        .find(|row| row.name == "armed-timer-reload")
        .unwrap();
    assert_eq!(row.fixtures, [Fixture::Timer]);
    let app = row.fixtures[0];
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut model = app.model();
    let mut engine = harness.subject(PressMode::Posted);
    let commands = row.commands(app, &row.schedule);
    let (setup, schedule) = commands.split_at(app.setup().len());
    for command in setup {
        let expected = model.step(command.clone());
        let actual = engine.try_step(command.clone()).unwrap();
        assert_eq!(actual.verdict, expected.verdict);
        assert_eq!(actual.observation.state, expected.observation.state);
    }
    assert_eq!(model.observe().capabilities.len(), 1);
    let before = engine.observe();
    let recorded = engine.records();
    let [reload, wake] = schedule else {
        panic!("reload with one captured wake");
    };
    assert_eq!(*reload, Command::Reload);
    let reloaded = model.step(reload.clone());
    assert_eq!(reloaded.verdict, Verdict::Accepted);
    assert_eq!(reloaded.observation.generation, before.generation + 1);
    let refused = engine.try_step(reload.clone()).unwrap_err();
    assert!(refused.lacks.contains("no code reload"));
    assert_eq!(engine.observe(), before);
    assert_eq!(engine.records(), recorded);
    let stale = model.step(wake.clone());
    assert_eq!(stale.verdict, Verdict::StaleGeneration);
    assert_eq!(stale.observation.state, before.state);
    let fired = engine.try_step(wake.clone()).unwrap();
    assert_eq!(fired.verdict, Verdict::Accepted);
    assert_eq!(fired.observation.state[&0], 1);
    assert_control_agrees(&row, app, &harness);
}

#[test]
fn ordered_stream_messages_have_no_numbered_receiver() {
    let row = support::contracts()
        .into_iter()
        .find(|row| row.name == "ordered-stream-message")
        .unwrap();
    assert_eq!(row.fixtures, [Fixture::Subscription]);
    let app = row.fixtures[0];
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut model = app.model();
    let mut engine = harness.subject(PressMode::Posted);
    let commands = row.commands(app, &row.schedule);
    let (setup, schedule) = commands.split_at(app.setup().len());
    for command in setup {
        let expected = model.step(command.clone());
        let actual = engine.try_step(command.clone()).unwrap();
        assert_eq!(actual.verdict, expected.verdict);
        assert_eq!(actual.observation.state, expected.observation.state);
    }
    let before = engine.observe();
    let recorded = engine.records();
    let [out_of_order, first, second] = schedule else {
        panic!("reject a gap and then accept two numbered messages in order");
    };
    for (command, verdict) in [
        (out_of_order, Verdict::OutOfOrder),
        (first, Verdict::Accepted),
        (second, Verdict::Accepted),
    ] {
        assert_eq!(model.step(command.clone()).verdict, verdict);
        let refused = engine.try_step(command.clone()).unwrap_err();
        assert!(refused.lacks.contains("no numbered stream receiver"));
        assert_eq!(engine.observe(), before);
        assert_eq!(engine.records(), recorded);
    }
    assert_eq!(model.observe().state[&0], 11);
    assert_eq!(model.observe().state[&1], 12);
    assert_control_agrees(&row, app, &harness);
}

fn assert_control_agrees(row: &support::Finding, app: Fixture, harness: &Harness) {
    let mut engine = harness.subject(PressMode::Posted);
    let mut model = app.model();
    for command in row.commands(app, &row.control) {
        let expected = model.step(command.clone());
        let actual = engine.try_step(command.clone()).unwrap();
        assert_eq!(actual.verdict, expected.verdict, "{command:?}");
        assert_eq!(actual.observation.state, expected.observation.state);
        assert!(engine.problems().is_empty(), "{:?}", engine.problems());
    }
    assert_eq!(engine.observe().state[&0], 1);
}

#[test]
fn declared_stream_transport_is_refused_during_build() {
    let source = |scheme| {
        format!(
            r#"
shape Update
  message: string
source updates() as shape Update
  url "{scheme}://example.test/updates"

component App
  resource value = updates() as shape Update else empty()
  view
    text value.message
"#
        )
    };
    let build = |scheme| {
        let file = contract_syntax::parse(&source(scheme)).unwrap();
        let checked = contract_types::check(&file, contract_lower::tags::style).unwrap();
        let analysis = contract_analyze::check(&checked).unwrap();
        contract_lower::lower(&checked, &analysis, None)
    };
    assert_eq!(build("https").unwrap().fetches.len(), 1);
    let refused = build("wss").unwrap_err();
    assert!(format!("{refused:?}").contains("the URL's scheme is `https` or `http`, not `wss`"));
}

#[test]
fn a_law_failure_before_a_refused_step_is_kept() {
    let row = findings()
        .into_iter()
        .find(|row| row.name == "cold-restore-loses-primary-durable-work")
        .unwrap();
    let app = Fixture::Durable;
    let harness = Harness::new(&Prepared::compile(app).unwrap()).unwrap();
    let failing = row.commands(app, &row.schedule);
    let case = Schedule {
        scenario: app as u16,
        seed: 0,
        commands: [failing.clone(), vec![Command::Reload]].concat(),
    };
    let failure = check(&harness, &case).expect("the failure before the refused reload");
    let failure = failure.expect("the recorded law failure");
    assert_eq!(format!("{:?}", failure.law), "DurableOnceOrUnknown");
    assert_eq!(failure.schedule.commands, failing);
    // A refused step with no failure before it is still the refusal.
    let refused = Schedule {
        commands: [app.setup(), vec![Command::Reload]].concat(),
        ..case
    };
    let reason = check(&harness, &refused).unwrap_err();
    assert!(reason.lacks.contains("code reload"), "{reason:?}");
}
