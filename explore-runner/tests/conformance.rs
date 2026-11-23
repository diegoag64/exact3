use exact_explore::*;
use exact_explore_runner::*;
use exact_model::fixtures::Fixture;
use exact_model::*;

#[test]
fn all_contract_apps_compile_and_boot() {
    for app in Fixture::ALL {
        let prepared = Prepared::compile(app).expect("compile fixture");
        let mut subject = prepared.subject(PressMode::Posted);
        for command in app.setup() {
            subject.step(command);
        }
        assert!(
            subject.mismatches().is_empty(),
            "{app:?}: {:?}",
            subject.mismatches()
        );
        let schedule = Schedule {
            scenario: app as u16,
            seed: 0,
            commands: app.setup(),
        };
        assert_eq!(
            replay(&|mode| prepared.subject(mode), &schedule),
            None,
            "{app:?}"
        );
    }
}

#[test]
fn two_runners_do_not_share_state_or_transport() {
    let prepared = Prepared::compile(Fixture::RetiredReply).unwrap();
    let mut left = prepared.subject(PressMode::Posted);
    let mut right = prepared.subject(PressMode::Posted);
    for command in Fixture::RetiredReply.setup() {
        left.step(command.clone());
        right.step(command);
    }
    left.step(Command::Deliver {
        ticket: 1,
        completion: Completion {
            sequence: 0,
            answer: Answer::Value(1),
        },
    });
    assert_eq!(left.observe().state[&0], 1);
    assert_eq!(right.observe().state[&0], 0);
    right.step(Command::Deliver {
        ticket: 1,
        completion: Completion {
            sequence: 0,
            answer: Answer::Value(-1),
        },
    });
    assert_eq!(left.observe().state[&0], 1);
    assert_eq!(right.observe().state[&0], -1);
}

#[test]
fn catalogue_rows_reproduce_under_their_named_host_and_are_single_deletion_minimal() {
    let findings = known_findings().expect("known catalog");
    for known in findings {
        let app = Fixture::from_id(known.schedule.scenario).unwrap();
        assert!(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(&known.app)
                .is_file()
        );
        let prepared = Prepared::compile(app).unwrap().with_host(known.host);
        match known.class {
            FindingClass::Runner => assert_eq!(known.host, HostPolicy::Discard, "{}", known.name),
            FindingClass::InterfaceHazard => {
                assert_eq!(known.host, HostPolicy::Keep, "{}", known.name);
                assert_eq!(
                    replay_checked(
                        &prepared.clone().with_host(HostPolicy::Discard),
                        &known.schedule
                    ),
                    Ok(None),
                    "discarding host: {}",
                    known.name
                );
            }
        }
        let factory = |mode| prepared.subject(mode);
        assert_eq!(
            replay_checked(&prepared, &known.control),
            Ok(None),
            "control: {}",
            known.name
        );
        let finding = replay(&factory, &known.schedule).expect("known finding is observable");
        assert_eq!(format!("{:?}", finding.law), known.law, "{}", known.name);
        assert_eq!(
            shrink_checked(&prepared, finding.clone()).schedule,
            known.schedule,
            "{}",
            known.name
        );
        assert_eq!(
            replay(&|mode| Model::new(app, 100, mode), &known.schedule),
            None
        );
        for index in 0..finding.schedule.commands.len() {
            let mut smaller = finding.schedule.clone();
            smaller.commands.remove(index);
            assert!(
                !matches!(replay_checked(&prepared, &smaller), Ok(Some(f)) if f.law == finding.law),
                "{}",
                known.name
            );
        }
    }
}

#[test]
fn timer_retirement_cancels_the_native_task() {
    let app = Fixture::Timer;
    let prepared = Prepared::compile(app).unwrap();
    let mut schedule = Schedule {
        scenario: app as u16,
        seed: 0,
        commands: app.setup(),
    };
    schedule.commands.push(Command::Retire(1));
    schedule.commands.push(Command::Deliver {
        ticket: 1,
        completion: Completion {
            sequence: 0,
            answer: Answer::Value(1),
        },
    });
    assert_eq!(replay(&|mode| prepared.subject(mode), &schedule), None);
}

#[test]
fn gate_search_keeps_runner_findings_distinct_from_the_durable_interface_gap() {
    let mut observed_gaps = std::collections::BTreeSet::new();
    for app in Fixture::ALL {
        let prepared = Prepared::compile(app).unwrap();
        let result = search_checked_detailed(&prepared, app, 2, 4660, 80);
        assert!(result.exhaustive.transitions > 0 || result.empty_reason.is_some());
        for finding in [result.exhaustive.failure, result.seeded.failure]
            .into_iter()
            .flatten()
            .chain(result.root_findings)
        {
            let documented = known_findings().unwrap().iter().any(|f| {
                f.host == HostPolicy::Discard
                    && f.class == FindingClass::Runner
                    && f.matches(app, &finding.schedule, finding.law)
            });
            let recovery_gap = recovery_gap(&finding).is_some();
            assert!(documented || recovery_gap, "Untriaged {app:?}: {finding:?}");
            if recovery_gap {
                observed_gaps.insert(app as u16);
            }
            assert_eq!(
                shrink_checked(&prepared, finding.clone()).schedule,
                finding.schedule
            );
        }
    }
    assert_eq!(
        observed_gaps,
        [Fixture::Durable as u16, Fixture::DurableOrdered as u16].into()
    );
}

#[test]
fn accepted_runner_traces_match_refetch_reordering_streams_and_persistent_state() {
    let cases = [
        (
            Fixture::MutationRefetch,
            "deliver 1 0 value 1\ndeliver 2 0 value -1\n",
        ),
        (
            Fixture::Overlap,
            "deliver 2 0 value -1\ndeliver 1 0 value 1\n",
        ),
        (
            Fixture::Subscription,
            "deliver 1 0 value 1\ndeliver 1 1 value -1\n",
        ),
        (Fixture::Durable, "deliver 1 0 value 1\nend\nrestore\n"),
        (
            Fixture::RetiredReply,
            "deliver 1 0 value 1\ndeliver 1 0 value 1\n",
        ),
    ];
    for (app, tail) in cases {
        let prepared = Prepared::compile(app).unwrap();
        let mut schedule = Schedule {
            scenario: app as u16,
            seed: 0,
            commands: app.setup(),
        };
        schedule.commands.extend(
            Schedule::from_text(&format!("exact-schedule 2 {} 0\n{tail}", app as u16))
                .unwrap()
                .commands,
        );
        assert_eq!(
            replay(&|mode| prepared.subject(mode), &schedule),
            None,
            "{app:?}"
        );
    }
}

#[test]
fn a_refused_action_leaves_no_state_or_released_request() {
    let app = Fixture::RefusedCommit;
    let prepared = Prepared::compile(app).unwrap();
    let mut schedule = Schedule {
        scenario: app as u16,
        seed: 0,
        commands: app.setup(),
    };
    schedule.commands.extend([
        Command::RefuseNext,
        Command::Call {
            call: Call::Posted,
            owner: 3,
            action: 0,
        },
        Command::Drain,
    ]);
    assert_eq!(replay(&|mode| prepared.subject(mode), &schedule), None);
    let mut subject = prepared.subject(PressMode::Posted);
    for command in schedule.commands {
        subject.step(command);
    }
    assert_eq!(subject.observe().state[&0], 0);
    assert!(subject.observe().outbox.is_empty());
    assert!(subject.mismatches().is_empty());
}
