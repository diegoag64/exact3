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

#[test]
fn s0_instance_key_recursive_components_lifetimes_and_aliasing() {
    // 1. Recursive Visit -> Component -> Component -> Argument creation + distinct slot-fill keys.
    let mut model = Fixture::Timer.model();
    assert_eq!(
        model
            .step(Command::Create {
                parent: 0,
                kind: OwnerKind::Visit,
                key: 1,
            })
            .verdict,
        Verdict::Accepted
    );
    let visit_id = model.observe().owners.last().unwrap().id;

    let parent_a = InstanceKey::new(visit_id, 10, vec!["row-a".into()], 1);
    let parent_b = InstanceKey::new(visit_id, 10, vec!["row-b".into()], 1);
    assert_ne!(parent_a.owner_key(), parent_b.owner_key());

    // Prefix-framing prevents ["a", "bc"] vs ["ab", "c"] aliasing.
    let path_1 = InstanceKey::new(visit_id, 10, vec!["a".into(), "bc".into()], 1);
    let path_2 = InstanceKey::new(visit_id, 10, vec!["ab".into(), "c".into()], 1);
    assert_ne!(path_1.owner_key(), path_2.owner_key());

    // Remount incarnation produces a distinct key while structural identity stays reload-compatible
    // only when declared local-slot types also match.
    let remount_a = InstanceKey::new(visit_id, 10, vec!["row-a".into()], 2);
    assert_ne!(parent_a.owner_key(), remount_a.owner_key());
    assert!(parent_a.reload_compatible(&remount_a));
    assert!(parent_a.reload_compatible_with_slots(
        &remount_a,
        &["string", "number"],
        &["string", "number"]
    ));
    assert!(!parent_a.reload_compatible_with_slots(&remount_a, &["string"], &["number"]));
    assert!(!parent_a.reload_compatible(&parent_b));

    assert_eq!(
        model.step(parent_a.create_command()).verdict,
        Verdict::Accepted
    );
    let comp_a = model.observe().owners.last().unwrap().id;
    assert_eq!(
        model.step(parent_b.create_command()).verdict,
        Verdict::Accepted
    );
    let comp_b = model.observe().owners.last().unwrap().id;
    assert_ne!(comp_a, comp_b);

    // Repeated slot-fill placements under comp_a produce distinct nested Component owners.
    let slot_row_1 = parent_a.child(comp_a, 21, Some("item-1".into()), 1);
    let slot_row_2 = parent_a.child(comp_a, 21, Some("item-2".into()), 1);
    let unkeyed_a = parent_a.child(comp_a, 22, None, 1);
    let unkeyed_b = parent_a.child(comp_a, 23, None, 1);
    assert_eq!(unkeyed_a.keyed_row_path, parent_a.keyed_row_path);
    assert_ne!(unkeyed_a.owner_key(), unkeyed_b.owner_key());
    assert_ne!(slot_row_1.owner_key(), slot_row_2.owner_key());
    assert_eq!(
        model.step(slot_row_1.create_command()).verdict,
        Verdict::Accepted
    );
    let child_1 = model.observe().owners.last().unwrap().id;
    assert_eq!(
        model.step(slot_row_2.create_command()).verdict,
        Verdict::Accepted
    );
    let child_2 = model.observe().owners.last().unwrap().id;
    assert_ne!(child_1, child_2);

    // Attach Argument owner under nested Component and issue a UI subscription capability.
    assert_eq!(
        model
            .step(Command::Create {
                parent: child_1,
                kind: OwnerKind::Argument,
                key: 1,
            })
            .verdict,
        Verdict::Accepted
    );
    let arg_1 = model.observe().owners.last().unwrap().id;
    // Argument still cannot parent any child.
    assert_eq!(
        model
            .step(Command::Create {
                parent: arg_1,
                kind: OwnerKind::Component,
                key: 1,
            })
            .verdict,
        Verdict::InvalidOwner
    );
    assert_eq!(
        model
            .step(Command::Call {
                call: Call::Posted,
                owner: arg_1,
                action: 0,
            })
            .verdict,
        Verdict::Queued
    );
    assert_eq!(model.step(Command::Drain).verdict, Verdict::Accepted);
    let ticket = model.observe().outbox.last().unwrap().identity.ticket;

    // 2. HiddenPaused on ancestor component holds completion unconsumed (`OwnerPaused`),
    // and resuming to Active delivers the exact original ticket (`Accepted`).
    assert_eq!(
        model
            .step(Command::Life {
                owner: comp_a,
                life: Life::HiddenPaused,
            })
            .verdict,
        Verdict::Accepted
    );
    assert_eq!(model.step(reply(ticket)).verdict, Verdict::OwnerPaused);
    assert_eq!(
        model
            .step(Command::Life {
                owner: comp_a,
                life: Life::Active,
            })
            .verdict,
        Verdict::Accepted
    );
    assert_eq!(model.step(reply(ticket)).verdict, Verdict::Accepted);

    // 3. Inactive on a nested component cancels pending UI completions (`OwnerInactive` while
    // inactive, `Cancelled` even after owner reactivation), while a fresh call after reactivation
    // succeeds; Retired permanently ends the mount incarnation (`OwnerGone`, owner cannot revive).
    let inactive_call = Command::Call {
        call: Call::Posted,
        owner: child_2,
        action: 0,
    };
    assert_eq!(model.step(inactive_call.clone()).verdict, Verdict::Queued);
    assert_eq!(model.step(Command::Drain).verdict, Verdict::Accepted);
    let inactive_ticket = model.observe().outbox.last().unwrap().identity.ticket;
    assert_eq!(
        model
            .step(Command::Life {
                owner: child_2,
                life: Life::Inactive,
            })
            .verdict,
        Verdict::Accepted
    );
    assert_eq!(
        model.step(reply(inactive_ticket)).verdict,
        Verdict::OwnerInactive
    );
    assert_eq!(
        model
            .step(Command::Life {
                owner: child_2,
                life: Life::Active,
            })
            .verdict,
        Verdict::Accepted
    );
    assert_eq!(
        model.step(reply(inactive_ticket)).verdict,
        Verdict::Cancelled
    );
    assert_eq!(model.step(inactive_call).verdict, Verdict::Queued);
    assert_eq!(model.step(Command::Drain).verdict, Verdict::Accepted);
    let reactivated_ticket = model.observe().outbox.last().unwrap().identity.ticket;
    assert_eq!(
        model.step(reply(reactivated_ticket)).verdict,
        Verdict::Accepted
    );

    let next_delivery = Command::Deliver {
        ticket,
        completion: Completion {
            sequence: 1,
            answer: Answer::Value(2),
        },
    };
    assert_eq!(
        model.step(Command::Retire(child_1)).verdict,
        Verdict::Accepted
    );
    assert_eq!(
        model.step(next_delivery.clone()).verdict,
        Verdict::OwnerGone
    );
    assert_eq!(
        model
            .step(Command::Life {
                owner: child_1,
                life: Life::Active,
            })
            .verdict,
        Verdict::OwnerGone
    );
    assert_eq!(
        model
            .step(Command::Life {
                owner: comp_a,
                life: Life::Active,
            })
            .verdict,
        Verdict::Accepted
    );
    assert_eq!(model.step(next_delivery).verdict, Verdict::OwnerGone);

    // 4. Durable work issued from a nested component is owned by session 0 and survives retirement.
    let mut durable = setup(Fixture::Durable);
    let nested = InstanceKey::new(2, 99, vec!["durable-child".into()], 1);
    assert_eq!(
        durable.step(nested.create_command()).verdict,
        Verdict::Accepted
    );
    let nested_id = durable.observe().owners.last().unwrap().id;
    let before_outbox = durable.observe().outbox.len();
    assert_eq!(
        durable
            .step(Command::Call {
                call: Call::Posted,
                owner: nested_id,
                action: 0,
            })
            .verdict,
        Verdict::Queued
    );
    assert_eq!(durable.step(Command::Drain).verdict, Verdict::Accepted);
    let issued = durable.observe().outbox[before_outbox].clone();
    assert_eq!(issued.identity.owner, 0);
    assert_eq!(
        durable.step(Command::Retire(nested_id)).verdict,
        Verdict::Accepted
    );
    assert_eq!(
        durable.step(reply(issued.identity.ticket)).verdict,
        Verdict::Accepted
    );
}
