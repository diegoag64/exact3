use crate::fixtures::Fixture;
use crate::*;

fn setup(app: Fixture) -> Model<Fixture> {
    let mut model = app.model();
    for command in app.setup() {
        model.step(command);
    }
    model
}
fn call(call: Call, action: u16) -> Command {
    Command::Call {
        call,
        owner: 3,
        action,
    }
}
fn reply(ticket: Ticket) -> Command {
    Command::Deliver {
        ticket,
        completion: Completion {
            sequence: 0,
            answer: Answer::Value(1),
        },
    }
}

#[test]
fn no_ordering_barrier_outlives_its_live_ticket() {
    let mut model = setup(Fixture::MutationRefetch);
    model.step(Command::Life {
        owner: 3,
        life: Life::Inactive,
    });
    model.step(Command::End);
    assert!(
        model
            .observe()
            .capabilities
            .iter()
            .all(|v| !v.transport_pending)
    );
    model.step(Command::Restore);
    assert_eq!(model.step(reply(1)).verdict, Verdict::WrongSession);
    let mut parent = 0;
    for kind in [OwnerKind::Visit, OwnerKind::Component, OwnerKind::Argument] {
        assert_eq!(
            model
                .step(Command::Create {
                    parent,
                    kind,
                    key: 1
                })
                .verdict,
            Verdict::Accepted
        );
        parent = model.observe().owners.last().unwrap().id;
    }
    model.step(Command::Call {
        call: Call::Posted,
        owner: parent,
        action: 0,
    });
    model.step(Command::Drain);
    assert_eq!(model.observe().outbox.len(), 2);
    assert!(model.observe().held.is_empty());
}

#[test]
fn suspended_press_is_retained_in_both_modes() {
    for (mode, earlier) in [PressMode::Posted, PressMode::Synchronous]
        .into_iter()
        .flat_map(|m| [(m, false), (m, true)])
    {
        let mut model = Model::new(Fixture::Counter, 100, mode);
        for command in Fixture::Counter.setup() {
            model.step(command);
        }
        if earlier {
            model.step(call(Call::Posted, 4));
        }
        model.step(Command::Suspend);
        assert_eq!(
            model.step(call(Call::Sync(SyncCall::Press), 0)).verdict,
            Verdict::Queued
        );
        model.step(Command::Resume);
        model.step(Command::Drain);
        model.step(Command::Drain);
        assert_eq!(model.observe().state[&0], if earlier { 3 } else { 1 });
    }
}

#[test]
fn full_queue_never_refuses_a_synchronous_member() {
    for member in SyncCall::ALL {
        let mut model = Model::new(Fixture::Counter, 100, PressMode::Synchronous);
        for command in Fixture::Counter.setup() {
            model.step(command);
        }
        for _ in 0..8 {
            model.step(call(Call::Posted, 4));
        }
        let response = model.step(call(Call::Sync(*member), 0));
        assert_eq!(response.verdict, Verdict::Accepted, "{member:?}");
        assert_eq!(response.waited.len(), 8);
        assert_eq!(model.observe().state[&0], 22_222_223);
    }
}

#[test]
fn final_slot_values_decide_whether_revision_advances() {
    let mut model = setup(Fixture::Counter);
    model.step(call(Call::Posted, 3));
    let before = model.observe();
    let response = model.step(Command::Drain);
    assert_eq!(response.records[0].proposal.writes.len(), 2);
    assert_eq!(response.observation.state, before.state);
    assert_eq!(response.observation.revision, before.revision);
}

#[test]
fn obsolete_attempt_drop_and_delivery_share_the_protocol_verdict() {
    let mut model = setup(Fixture::Durable);
    model.step(Command::End);
    model.step(Command::Restore);
    let mut other = model.clone();
    assert_eq!(
        model.step(Command::Drop(1)).verdict,
        other.step(reply(1)).verdict
    );
    assert_eq!(model.observe(), other.observe());
}

#[test]
fn request_issue_turn_names_the_ticket_release() {
    let mut model = setup(Fixture::MutationRefetch);
    model.step(call(Call::Posted, 1));
    model.step(Command::Drain);
    model.step(reply(1));
    let request = &model.observe().requests[1];
    assert_eq!(request.issued_turn, 7);
    assert!(model.records()[7].released.contains(&2));
    let mut durable = setup(Fixture::Durable);
    durable.step(Command::End);
    durable.step(Command::Restore);
    let request = &durable.observe().requests[0];
    assert_eq!(request.issued_turn, 6);
    assert!(durable.records()[6].released.contains(&2));
}

#[test]
fn owner_creation_is_recorded_and_replays() {
    let model = setup(Fixture::Counter);
    let trace = trace_text(&model.records());
    assert_eq!(model.records().len(), 3);
    let mut replayed = Fixture::Counter.model();
    for record in parse_trace(&trace).unwrap() {
        assert!(matches!(record.input, Command::Create { .. }));
        replayed.step(record.input);
    }
    assert_eq!(replayed.observe(), model.observe());
    assert_eq!(trace_text(&replayed.records()), trace);
}

#[test]
fn record_replay_finds_omitted_historical_input() {
    let factory = |mode| {
        let mut model = Model::new(Fixture::Counter, 100, mode);
        model.fault = Some(crate::engine::Fault::HistoryRecord);
        model
    };
    let failure = crate::search::exhaustive(&factory, Fixture::Counter, 0)
        .failure
        .unwrap();
    assert_eq!(failure.law, crate::search::Law::RecordReplay);
    assert_eq!(failure.schedule.commands.len(), 2);
}

#[test]
fn reload_records_held_ui_cancellations_and_keeps_durable_intents() {
    for app in [Fixture::MutationRefetch, Fixture::DurableOrdered] {
        let mut model = setup(app);
        model.step(call(Call::Posted, 1));
        model.step(Command::Drain);
        let held = model.observe().held;
        assert_eq!(held.len(), 1);
        let response = model.step(Command::Reload);
        if app == Fixture::MutationRefetch {
            let schedule =
                Schedule::from_text(include_str!("../golden/cancelled.schedule")).unwrap();
            assert_eq!(
                schedule.commands,
                model
                    .records()
                    .iter()
                    .map(|r| r.input.clone())
                    .collect::<Vec<_>>()
            );
            assert_eq!(response.records[0].cancelled, vec![held[0].operation]);
            assert!(model.observe().held.is_empty());
            assert_eq!(model.observe().requests[1].outcome, Outcome::Unknown);
            assert_eq!(
                trace_text(&model.records()),
                include_str!("../golden/cancelled.trace")
            );
            assert_eq!(
                request_text(&model.observe().requests),
                include_str!("../golden/cancelled.requests")
            );
        } else {
            assert!(response.records[0].cancelled.is_empty());
            assert_eq!(model.observe().held, held);
        }
    }
}

#[test]
fn every_synchronous_member_drains_in_input_order() {
    let schedule = Schedule {
        scenario: Fixture::Counter as u16,
        seed: 7,
        commands: [
            Fixture::Counter.setup(),
            vec![call(Call::Posted, 4), call(Call::Sync(SyncCall::Resize), 0)],
        ]
        .concat(),
    };
    let factory = |mode| {
        let mut model = Model::new(Fixture::Counter, 100, mode);
        model.fault = Some(crate::engine::Fault::SyncOvertake);
        model
    };
    assert_eq!(
        crate::search::replay(&factory, &schedule).unwrap().law,
        crate::search::Law::SynchronousOrder
    );
    assert!(
        crate::search::replay(&|mode| Model::new(Fixture::Counter, 100, mode), &schedule).is_none()
    );
}

#[test]
fn full_suspended_queue_retains_synchronous_input_until_resume() {
    let mut model = Model::new(Fixture::Counter, 100, PressMode::Synchronous);
    for command in Fixture::Counter.setup() {
        model.step(command);
    }
    for _ in 0..8 {
        model.step(call(Call::Posted, 4));
    }
    model.step(Command::Suspend);
    assert_eq!(
        model.step(call(Call::Sync(SyncCall::Press), 0)).verdict,
        Verdict::Queued
    );
    assert_eq!(model.observe().queued.len(), 9);
    model.step(Command::Resume);
    for _ in 0..9 {
        model.step(Command::Drain);
    }
    assert_eq!(model.observe().state[&0], 22_222_223);
}

#[test]
fn latest_issue_link_survives_terminal_checkpoint_adoption() {
    let mut model = setup(Fixture::Durable);
    model.step(reply(1));
    let restored = Model::from_durable(Fixture::Durable, model.into_durable(), PressMode::Posted);
    assert_eq!(restored.observe().outbox.len(), 1);
    assert_eq!(restored.observe().requests[0].issued_turn, 0);
    assert_eq!(restored.records()[0].released, vec![1]);
    let mut replayed = Fixture::Durable.model();
    for record in parse_trace(&trace_text(&restored.records())).unwrap() {
        replayed.step(record.input);
    }
    assert_eq!(restored.observe(), replayed.observe());
}
