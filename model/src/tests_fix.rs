use crate::fixtures::Fixture;
use crate::*;

fn call(action: u16) -> Command {
    Command::Call {
        call: Call::Posted,
        owner: 3,
        action,
    }
}
fn life(owner: u64, life: Life) -> Command {
    Command::Life { owner, life }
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
fn law(app: Fixture, commands: Vec<Command>) {
    let schedule = Schedule {
        scenario: app as u16,
        seed: 7,
        commands: [app.setup(), commands].concat(),
    };
    assert_eq!(
        crate::search::replay(&|press| Model::new(app, 100, press), &schedule),
        None
    );
}
#[test]
fn retirement_survives_ancestor_lifecycle() {
    law(
        Fixture::Timer,
        vec![
            Command::Retire(3),
            life(1, Life::Inactive),
            life(1, Life::Active),
            life(3, Life::Active),
        ],
    );
}
#[test]
fn queued_calls_follow_lifetime() {
    law(
        Fixture::Counter,
        vec![
            call(0),
            life(3, Life::HiddenPaused),
            Command::Drain,
            life(3, Life::Active),
            Command::Drain,
        ],
    );
    law(
        Fixture::Counter,
        vec![
            call(0),
            life(1, Life::Inactive),
            life(3, Life::Active),
            Command::Drain,
        ],
    );
}
#[test]
fn cancellation_ignores_unrelated_paused_work() {
    law(
        Fixture::Timer,
        vec![
            Command::Create {
                parent: 0,
                kind: OwnerKind::Visit,
                key: 2,
            },
            life(3, Life::HiddenPaused),
            Command::Retire(4),
        ],
    );
}
#[test]
fn ordering_holds_before_issuance() {
    law(
        Fixture::MutationRefetch,
        vec![call(1), Command::Drain, reply(1)],
    );
}
#[test]
fn stale_send_clears_its_barrier() {
    law(
        Fixture::MutationRefetch,
        vec![Command::Reload, call(1), Command::Drain, reply(1), reply(2)],
    );
}
#[test]
fn repeated_restore_cancels_all_obsolete_attempts() {
    law(
        Fixture::Durable,
        vec![
            Command::End,
            Command::Restore,
            Command::End,
            Command::Restore,
            reply(3),
            Command::Drop(2),
        ],
    );
}
#[test]
fn press_waits_behind_posted_input() {
    law(
        Fixture::Counter,
        vec![
            call(0),
            Command::Call {
                call: Call::Sync(SyncCall::Press),
                owner: 3,
                action: 0,
            },
        ],
    );
}
#[test]
fn destroyed_session_trace_replays() {
    let mut original = Fixture::Durable.model();
    for c in Fixture::Durable.setup() {
        original.step(c);
    }
    let restored =
        Model::from_durable(Fixture::Durable, original.into_durable(), PressMode::Posted);
    let mut replay = Fixture::Durable.model();
    for r in parse_trace(&trace_text(&restored.records())).unwrap() {
        replay.step(r.input);
    }
    assert_eq!(
        trace_text(&restored.records()),
        trace_text(&replay.records())
    );
    assert_eq!(restored.observe(), replay.observe());
}

#[test]
fn reload_cancels_held_ui_work() {
    law(
        Fixture::MutationRefetch,
        vec![call(1), Command::Drain, Command::Reload, reply(1)],
    );
}

#[test]
fn restored_and_waited_goldens_roundtrip_and_replay() {
    for (schedule, golden) in [
        (
            include_str!("../golden/restored.schedule"),
            include_str!("../golden/restored.trace"),
        ),
        (
            include_str!("../golden/waited.schedule"),
            include_str!("../golden/waited.trace"),
        ),
    ] {
        let schedule = Schedule::from_text(schedule).unwrap();
        let app = Fixture::from_id(schedule.scenario).unwrap();
        assert_eq!(
            crate::search::replay(&|press| Model::new(app, 100, press), &schedule),
            None
        );
        let mut model = app.model();
        for command in schedule.commands {
            model.step(command);
        }
        assert_eq!(trace_text(&model.records()), golden);
        assert_eq!(parse_trace(golden).unwrap(), model.records());
        if app == Fixture::Durable {
            let requests = include_str!("../golden/restored.requests");
            assert_eq!(request_text(&model.observe().requests), requests);
            assert_eq!(parse_requests(requests).unwrap(), model.observe().requests);
        }
    }
}

#[test]
fn cancelled_send_finishes_after_reactivation() {
    let app = Fixture::MutationRefetch;
    law(
        app,
        vec![
            life(3, Life::Inactive),
            life(3, Life::Active),
            call(1),
            Command::Drain,
            reply(1),
            reply(2),
        ],
    );
    let mut model = app.model();
    for c in app.setup().into_iter().chain([
        life(3, Life::Inactive),
        life(3, Life::Active),
        call(1),
        Command::Drain,
    ]) {
        model.step(c);
    }
    assert_eq!(model.observe().outbox.len(), 1);
    assert_eq!(model.step(reply(1)).verdict, Verdict::Cancelled);
    assert_eq!(model.observe().outbox.len(), 2);
    assert_eq!(model.step(reply(2)).verdict, Verdict::Accepted);
}

#[test]
fn held_durable_work_survives_destruction_and_reorders_only_after_send() {
    let app = Fixture::DurableOrdered;
    let mut model = app.model();
    for c in app.setup().into_iter().chain([call(1), Command::Drain]) {
        model.step(c);
    }
    assert_eq!(model.observe().held.len(), 1);
    let mut restored = Model::from_durable(app, model.into_durable(), PressMode::Posted);
    assert_eq!(restored.observe().held.len(), 1);
    assert_eq!(restored.observe().outbox.len(), 2);
    restored.step(reply(2));
    assert_eq!(restored.observe().held.len(), 0);
    assert_eq!(restored.observe().outbox.len(), 3);
    assert_eq!(restored.step(reply(3)).verdict, Verdict::Accepted);
}

#[test]
fn paused_held_intents_resume_instead_of_escaping_or_disappearing() {
    law(
        Fixture::MutationRefetch,
        vec![
            call(1),
            Command::Drain,
            life(1, Life::HiddenPaused),
            Command::Drop(1),
            life(1, Life::Active),
            reply(2),
        ],
    );
}

#[test]
fn valid_turns_accept_without_scheduled_refusal() {
    for app in Fixture::ALL {
        law(app, vec![call(0), Command::Drain]);
    }
}

#[test]
fn synchronous_wait_records_multiple_effect_turns_and_their_checkpoints() {
    law(
        Fixture::RefusedCommit,
        vec![
            call(0),
            call(0),
            Command::Call {
                call: Call::Sync(SyncCall::Agent),
                owner: 3,
                action: 0,
            },
        ],
    );
}

#[test]
fn checkpoint_codec_rejects_orphaned_capabilities() {
    let mut model = Fixture::Durable.model();
    for c in Fixture::Durable.setup() {
        model.step(c);
    }
    let mut image = model.into_durable();
    assert_eq!(DurableState::from_text(&image.to_text()).unwrap(), image);
    image.requests.clear();
    assert!(
        DurableState::from_text(&image.to_text())
            .unwrap_err()
            .contains("Invalid durable capability")
    );
}

#[test]
fn press_modes_settle_equally_after_posted_overload_retry() {
    let mut commands = vec![call(0); 8];
    commands.push(Command::Call {
        call: Call::Sync(SyncCall::Press),
        owner: 3,
        action: 0,
    });
    law(Fixture::Counter, commands);
}
