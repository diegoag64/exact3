use exact_explore::{Law, replay};
use exact_explore_runner::*;
use exact_model::fixtures::Fixture;
use exact_model::*;
use std::panic::{AssertUnwindSafe, catch_unwind};

fn schedule(app: Fixture, tail: &str) -> Schedule {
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
    schedule
}

fn cannot_step(app: Fixture, command: Command, name: &str) {
    let prepared = Prepared::compile(app).unwrap();
    let mut subject = prepared.subject(PressMode::Posted);
    for c in app.setup() {
        subject.step(c);
    }
    let result = catch_unwind(AssertUnwindSafe(|| subject.step(command)));
    let error = result.expect_err("an undriven transition must be named, not simulated");
    let message = error
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| error.downcast_ref::<&str>().copied())
        .unwrap();
    assert!(message.contains(name), "{message}");
}

#[test]
fn suspension_and_resume_are_named_unavailable_inputs() {
    for app in Fixture::ALL {
        cannot_step(app, Command::Suspend, "suspend");
        cannot_step(app, Command::Resume, "resume");
    }
}

#[test]
fn paused_work_is_a_named_unavailable_input() {
    cannot_step(
        Fixture::RetiredReply,
        Command::Life {
            owner: 3,
            life: Life::HiddenPaused,
        },
        "HiddenPaused",
    );
}

#[test]
fn dropping_a_request_forgets_the_native_ticket() {
    let app = Fixture::RetiredReply;
    let prepared = Prepared::compile(app).unwrap();
    let s = schedule(app, "drop 1\ndeliver 1 0 value 1\n");
    assert_eq!(replay(&|mode| prepared.subject(mode), &s), None);
}

#[test]
fn dropping_a_timer_disarms_the_native_task() {
    let app = Fixture::Timer;
    let prepared = Prepared::compile(app).unwrap();
    assert_eq!(
        replay(
            &|mode| prepared.subject(mode),
            &schedule(app, "drop 1\ndeliver 1 0 value 1\n")
        ),
        None
    );
}

#[test]
fn a_retaining_host_discards_explicitly_dropped_transport() {
    for app in [Fixture::Durable, Fixture::Unrecoverable] {
        let prepared = Prepared::compile(app).unwrap().with_host(HostPolicy::Keep);
        let cancelled = schedule(app, "drop 1\nreload\ndeliver 1 0 value 1\n");
        assert_eq!(replay_checked(&prepared, &cancelled), Ok(None));
    }
}

#[test]
fn root_requests_do_not_claim_child_retirement_coverage() {
    cannot_step(Fixture::RetiredReply, Command::Retire(2), "retire");
}

#[test]
fn retiring_an_unrelated_owner_keeps_the_active_sender_mounted() {
    let app = Fixture::Counter;
    let prepared = Prepared::compile(app).unwrap();
    assert_eq!(
        replay(
            &|mode| prepared.subject(mode),
            &schedule(app, "create 0 Visit 99\nretire 4\ncall post 3 0\ndrain\n")
        ),
        None
    );
}

#[test]
fn secondary_reply_refusal_is_observed_at_the_runner() {
    let app = Fixture::Overlap;
    let prepared = Prepared::compile(app).unwrap();
    let s = schedule(app, "refuse\ndeliver 2 0 value 1\n");
    let mut subject = prepared.subject(PressMode::Posted);
    let mut last = None;
    for c in s.commands {
        last = Some(subject.step(c));
    }
    let response = last.unwrap();
    assert_eq!(response.verdict, Verdict::CommitRefused);
    assert_eq!(response.observation.state[&0], 0);
}

/// The runner spends a timer firing whose commit is refused, and the law
/// asks exactly that (LLP 1172.005 E12).
#[test]
fn a_refused_timer_is_spent_in_the_runner_and_keeps_the_law() {
    let app = Fixture::Timer;
    let prepared = Prepared::compile(app).unwrap();
    let mut subject = prepared.subject(PressMode::Posted);
    for command in schedule(app, "refuse\ndeliver 1 0 value 1\n").commands {
        subject.step(command);
    }
    let observed = subject.observe();
    assert_eq!(observed.capabilities[0].status, Status::Consumed);
    assert_eq!(
        observed.requests[0].outcome,
        Outcome::Refused(Verdict::CommitRefused)
    );
    assert_eq!(
        replay(
            &|mode| prepared.subject(mode),
            &schedule(app, "refuse\ndeliver 1 0 value 1\ndeliver 1 0 value 1\n")
        ),
        None
    );
}

#[test]
fn a_timer_noop_cannot_bind_later_work_to_an_old_deadline() {
    let app = Fixture::Timer;
    let prepared = Prepared::compile(app).unwrap();
    assert_eq!(
        replay(
            &|mode| prepared.subject(mode),
            &schedule(
                app,
                "call post 3 2\ndrain\ndeliver 1 0 value 1\ncall post 3 0\ndrain\ndeliver 2 0 value 1\n"
            )
        ),
        None
    );
}

// The gate must identify the scenario and complete schedule, not just its law.
fn catalogued(app: Fixture, schedule: &Schedule, law: Law) -> bool {
    known_findings()
        .unwrap()
        .iter()
        .any(|row| row.matches(app, schedule, law))
}

#[test]
fn an_unmatched_schedule_cannot_borrow_a_catalogued_law() {
    let s = schedule(Fixture::Overlap, "refuse\ndeliver 2 0 value 17\n");
    assert!(!catalogued(Fixture::Overlap, &s, Law::RefusedCheckpoint));
}

#[test]
fn unavailable_inputs_leave_no_simulated_transition() {
    let prepared = Prepared::compile(Fixture::RetiredReply).unwrap();
    let mut subject = prepared.subject(PressMode::Posted);
    let before = subject.observe();
    let trace = subject.records();
    for command in [
        Command::Suspend,
        Command::Resume,
        Command::Life {
            owner: 0,
            life: Life::HiddenPaused,
        },
    ] {
        assert!(subject.try_step(command).is_err());
        assert_eq!(subject.observe(), before);
        assert_eq!(subject.records(), trace);
    }
}

#[test]
fn contract_rejects_work_declared_on_the_unmounting_child() {
    let source = include_str!("../apps/retired-reply.contract");
    for declaration in [
        "  mutation child as shape Reply\n",
        "  resource child = reply() as shape Reply\n",
        "  task child mount\n    after(1, start)\n",
    ] {
        let source = source.replace(
            "component Sender\n",
            &format!("component Sender\n{declaration}"),
        );
        let error = contract::compile(&source)
            .expect_err("child work must be rejected")
            .to_string();
        assert!(error.contains("only the root"), "{error}");
    }
}

#[test]
fn an_unmatched_recovery_schedule_cannot_borrow_the_named_gap() {
    let failure = exact_explore::Failure {
        law: Law::DurableOnceOrUnknown,
        detail: "different recovery input".into(),
        schedule: schedule(Fixture::Durable, "end\nrestore\ndeliver 99 0 value 1\n"),
    };
    assert_eq!(recovery_gap(&failure), None);
}

#[test]
fn synchronous_drain_checks_every_action_before_changing_anything() {
    let app = Fixture::RetiredReply;
    let prepared = Prepared::compile(app).unwrap();
    for (tail, action) in [
        ("call post 3 0\ncall post 3 0\n", 2),
        (
            "deliver 1 0 value 1\ncall post 3 0\ncall post 3 0\ncall post 3 0\n",
            2,
        ),
        ("deliver 1 0 value 1\ncall post 3 0\ncall post 3 0\n", 0),
    ] {
        let mut subject = prepared.subject(PressMode::Posted);
        for command in schedule(app, tail).commands {
            subject.try_step(command).unwrap();
        }
        let before = subject.observe();
        let trace = subject.records();
        let command = Command::Call {
            call: Call::Sync(SyncCall::Agent),
            owner: 3,
            action,
        };
        assert!(subject.try_step(command).is_err());
        assert_eq!(subject.observe(), before);
        assert_eq!(subject.records(), trace);
        assert!(subject.mismatches().is_empty());
        assert_eq!(
            subject.try_step(Command::Delay).unwrap().verdict,
            Verdict::Delayed
        );
    }
}

#[test]
fn reactivating_a_timer_owner_does_not_revive_cancelled_work() {
    let prepared = Prepared::compile(Fixture::Timer).unwrap();
    assert_eq!(
        replay_checked(
            &prepared,
            &schedule(
                Fixture::Timer,
                "life 3 Inactive\nlife 3 Active\ndeliver 1 0 value 1\n"
            )
        ),
        Ok(None)
    );
}

#[test]
fn subscription_secondary_reply_is_a_one_shot_with_the_same_accumulator() {
    let app = Fixture::Subscription;
    let prepared = Prepared::compile(app).unwrap();
    let s = schedule(app, "call post 3 1\ndrain\ndeliver 2 0 value 1\n");
    assert_eq!(replay_checked(&prepared, &s), Ok(None));
    let mut subject = prepared.subject(PressMode::Posted);
    for command in s.commands {
        subject.try_step(command).unwrap();
    }
    assert_eq!(subject.observe().state[&1], 1);
    assert_eq!(
        subject
            .try_step(Command::Deliver {
                ticket: 2,
                completion: Completion {
                    sequence: 0,
                    answer: Answer::Value(1)
                }
            })
            .unwrap()
            .verdict,
        Verdict::Consumed
    );
}

#[test]
fn replacing_a_runner_discards_old_request_and_timer_bindings() {
    for (app, tail) in [
        (
            Fixture::RetiredReply,
            "reload\ncall post 3 0\ndrain\ndeliver 1 0 value 1\n",
        ),
        (
            Fixture::RetiredReply,
            "end\nrestore\ncreate 0 Visit 1\ncreate 4 Component 2\ncreate 5 Argument 3\ncall post 6 0\ndrain\ndeliver 1 0 value 1\n",
        ),
        (
            Fixture::Timer,
            "end\nrestore\ncreate 0 Visit 1\ncreate 4 Component 2\ncreate 5 Argument 3\ncall post 6 0\ndrain\ndeliver 1 0 value 1\n",
        ),
    ] {
        let prepared = Prepared::compile(app).unwrap();
        assert_eq!(
            replay_checked(&prepared, &schedule(app, tail)),
            Ok(None),
            "{app:?}"
        );
    }
}

#[test]
fn a_failing_recovery_root_does_not_skip_exhaustive_exploration() {
    let app = Fixture::Durable;
    let prepared = Prepared::compile(app).unwrap();
    let result = search_checked_detailed(&prepared, app, 2, 4660, 0);
    assert!(result.exhaustive.transitions > 0, "{:?}", result.exhaustive);
    assert_eq!(result.exhaustive.bound, 2);
    assert_eq!(result.root_findings.len(), 1);
    assert_eq!(
        recovery_gap(&result.root_findings[0]).as_deref(),
        Some("durable-operation-recovery")
    );
    assert_eq!(result.empty_reason, None);
    let zero = search_checked_detailed(&prepared, app, 0, 4660, 0);
    assert_eq!(zero.exhaustive.transitions, 0);
    assert!(zero.empty_reason.unwrap().contains("zero"));
}

#[test]
fn an_admitted_synchronous_wait_runs_independent_slots_in_order() {
    for tail in [
        "deliver 1 0 value 1\ncall post 3 0\ncall Agent 3 1\ndeliver 2 0 value 1\ndeliver 3 0 value 1\n",
        "refuse\ncall post 3 0\ncall Agent 3 2\ndeliver 1 0 value 1\n",
    ] {
        let app = Fixture::RetiredReply;
        assert_eq!(
            replay_checked(&Prepared::compile(app).unwrap(), &schedule(app, tail)),
            Ok(None)
        );
    }
}

fn replacement_schedule(fixture: Fixture, text: &str, host: HostPolicy) {
    let prepared = Prepared::compile(fixture).unwrap().with_host(host);
    let schedule = Schedule::from_text(text).unwrap();
    assert_eq!(replay_checked(&prepared, &schedule), Ok(None), "{host:?}");
}

macro_rules! replacement {
    ($name:ident, $fixture:ident, $file:literal) => {
        #[test]
        fn $name() {
            for host in [HostPolicy::Keep, HostPolicy::Discard] {
                replacement_schedule(
                    Fixture::$fixture,
                    include_str!(concat!("regression/", $file, ".control")),
                    host,
                );
                replacement_schedule(
                    Fixture::$fixture,
                    include_str!(concat!("regression/", $file, ".schedule")),
                    host,
                );
            }
        }
    };
}

replacement!(
    replacement_generation_ticket,
    RetiredReply,
    "generation-ticket-alias"
);
replacement!(
    replacement_mutation_refetch,
    MutationRefetch,
    "mutation-refetch-generation-ticket-alias"
);
replacement!(
    replacement_restored_request,
    RetiredReply,
    "restored-request-ticket-alias"
);
replacement!(
    replacement_restored_timer,
    Timer,
    "restored-timer-instance-alias"
);

#[test]
fn replacement_after_refused_timer() {
    for host in [HostPolicy::Discard, HostPolicy::Keep] {
        replacement_schedule(
            Fixture::Timer,
            include_str!("regression/refused-timer-reload.schedule"),
            host,
        );
    }
}
