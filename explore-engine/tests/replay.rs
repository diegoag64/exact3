use exact_explore::replay;
use exact_explore_engine::Harness;
use exact_explore_runner::Prepared;
use exact_model::{Call, Command, DoorSubject, PressMode, Schedule, fixtures::Fixture};

#[test]
fn counter_press_replays_through_the_boundary() {
    let app = Fixture::Counter;
    let prepared = Prepared::compile(app).unwrap();
    let mut commands = app.setup();
    commands.extend([
        Command::Call {
            call: Call::Posted,
            owner: 3,
            action: 0,
        },
        Command::Drain,
    ]);
    let schedule = Schedule {
        scenario: app as u16,
        seed: 0,
        commands,
    };
    let harness = Harness::new(&prepared).unwrap();
    let mut engine = harness.subject(PressMode::Posted);
    let mut runner = prepared.subject(PressMode::Posted);
    for command in &schedule.commands {
        let runner = runner.try_step(command.clone()).unwrap();
        let engine = engine.step(command.clone());
        assert_eq!(engine.observation.state, runner.observation.state);
        assert_eq!(engine.verdict, runner.verdict);
    }
    assert_eq!(engine.observe().state[&0], 1);
    assert_eq!(
        replay(&|mode| harness.subject(mode), &schedule).map(|f| f.law),
        replay(&|mode| prepared.subject(mode), &schedule).map(|f| f.law)
    );
}

#[test]
fn released_calls_and_timer_arms_reach_their_issuing_engine() {
    for app in [Fixture::RetiredReply, Fixture::Timer, Fixture::Overlap] {
        let prepared = Prepared::compile(app).unwrap();
        let harness = Harness::new(&prepared).unwrap();
        let mut subject = harness.subject(PressMode::Posted);
        let mut runner = prepared.subject(PressMode::Posted);
        for command in app.setup().into_iter().chain([Command::Deliver {
            ticket: 1,
            completion: exact_model::Completion {
                sequence: 0,
                answer: exact_model::Answer::Value(1),
            },
        }]) {
            let expected = runner.try_step(command.clone()).unwrap();
            let actual = subject.try_step(command.clone()).unwrap();
            assert_eq!(
                (actual.verdict, actual.observation.state),
                (expected.verdict, expected.observation.state),
                "{app:?}: {command:?}; {:?}",
                subject.problems(),
            );
        }
        assert_eq!(subject.observe().state[&0], 1, "{app:?}");
        assert!(
            subject.problems().is_empty(),
            "{app:?}: {:?}",
            subject.problems()
        );
    }
}

#[test]
fn refusal_after_post_does_not_hide_the_queued_turn() {
    let app = Fixture::Counter;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut commands = app.setup();
    commands.extend([
        Command::Call {
            call: Call::Posted,
            owner: 3,
            action: 0,
        },
        Command::RefuseNext,
        Command::Drain,
    ]);
    let schedule = Schedule {
        scenario: app as u16,
        seed: 0,
        commands,
    };
    let report = harness.compare(&prepared, &schedule);
    assert!(report.engine_cannot_take.is_some(), "{report:?}");
    let mut subject = harness.subject(PressMode::Posted);
    for command in &schedule.commands[..schedule.commands.len() - 2] {
        subject.try_step(command.clone()).unwrap();
    }
    let before = subject.observe();
    let records = subject.records();
    assert!(subject.try_step(Command::RefuseNext).is_err());
    assert_eq!(subject.observe(), before);
    assert_eq!(subject.records(), records);
    assert_eq!(subject.step(Command::Drain).observation.state[&0], 1);
}

#[test]
fn replacing_a_mutation_releases_new_work_and_cancels_the_old_call() {
    use exact_model::{Answer, Completion, Verdict};
    let app = Fixture::RetiredReply;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut subject = harness.subject(PressMode::Posted);
    for command in app.setup() {
        subject.try_step(command).unwrap();
    }
    assert_eq!(
        subject
            .step(Command::Call {
                call: Call::Posted,
                owner: 3,
                action: 0
            })
            .verdict,
        Verdict::Queued
    );
    assert_eq!(subject.step(Command::Drain).verdict, Verdict::Accepted);
    let deliver = |ticket| Command::Deliver {
        ticket,
        completion: Completion {
            sequence: 0,
            answer: Answer::Value(1),
        },
    };
    assert_eq!(subject.step(deliver(1)).verdict, Verdict::Cancelled);
    assert_eq!(subject.observe().state[&0], 0);
    assert_eq!(subject.step(deliver(2)).verdict, Verdict::Accepted);
    assert_eq!(subject.observe().state[&0], 1);
}

#[test]
fn ninth_press_gets_its_verdict_from_the_engine() {
    let app = Fixture::Counter;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut subject = harness.subject(PressMode::Posted);
    for command in app.setup() {
        subject.try_step(command).unwrap();
    }
    let post = Command::Call {
        call: Call::Posted,
        owner: 3,
        action: 2,
    };
    for _ in 0..16 {
        assert_eq!(
            subject.try_step(post.clone()).unwrap().verdict,
            exact_model::Verdict::Queued
        );
    }
    assert_eq!(
        subject.try_step(post).unwrap().verdict,
        exact_model::Verdict::QueueFull
    );
}

#[test]
fn a_trapped_press_returns_the_engines_commit_refusal() {
    use exact_model::Verdict;

    let app = Fixture::Counter;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut subject = harness.subject(PressMode::Posted);
    for command in app.setup() {
        subject.try_step(command).unwrap();
    }
    assert_eq!(
        subject
            .step(Command::Call {
                call: Call::Posted,
                owner: 3,
                action: 1
            })
            .verdict,
        Verdict::Queued,
    );
    assert_eq!(subject.step(Command::Drain).verdict, Verdict::CommitRefused);
    assert_eq!(subject.observe().state[&0], 0);
    assert_eq!(subject.step(Command::Drain).verdict, Verdict::Idle);
}

#[test]
fn active_sender_can_stay_active_with_an_input_queued() {
    let app = Fixture::Counter;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut subject = harness.subject(PressMode::Posted);
    for command in app.setup().into_iter().chain([
        Command::Call {
            call: Call::Posted,
            owner: 3,
            action: 2,
        },
        Command::Life {
            owner: 3,
            life: exact_model::Life::Active,
        },
        Command::Drain,
    ]) {
        assert!(subject.try_step(command.clone()).is_ok(), "{command:?}");
    }
}

#[test]
fn observation_stays_at_the_host_boundary() {
    let host = include_str!("../src/host.rs");
    let subject = include_str!("../src/lib.rs");
    for code in [host, subject] {
        for forbidden in ["exact_engine_interim", ".construction", ".map_firing("] {
            assert!(!code.contains(forbidden), "host read {forbidden}");
        }
    }
    assert!(
        !host.contains("arm.owner"),
        "the host must use the captured arm as a value"
    );
}
