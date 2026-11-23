use exact_explore::Law;
use exact_explore_runner::{
    Carrier, HostPolicy, Prepared, STREAM_REGRESSIONS, replay_checked, replay_checked_on,
};
use exact_model::{
    Command, DoorSubject, Kind, PressMode, Schedule, Status, Verdict, fixtures::Fixture,
};
use exact_runner::Runner;

fn replay(text: &str) {
    let schedule = Schedule::from_text(text).unwrap();
    let prepared = Prepared::compile(Fixture::Subscription).unwrap();
    for host in [HostPolicy::Discard, HostPolicy::Keep] {
        assert_eq!(
            replay_checked(&prepared.clone().with_host(host), &schedule),
            Ok(None),
            "host {host:?}"
        );
    }
}

#[test]
fn stream_skips_sequence() {
    replay(STREAM_REGRESSIONS[0].1);
}

#[test]
fn stream_repeats_sequence() {
    replay(STREAM_REGRESSIONS[1].1);
}

#[test]
fn stream_controls() {
    for (_, _, control) in STREAM_REGRESSIONS {
        replay(control);
    }
}

#[test]
fn seeded_unchecked_stream_reproduces_both_order_violations() {
    for host in [HostPolicy::Discard, HostPolicy::Keep] {
        let prepared = Prepared::compile(Fixture::Subscription)
            .unwrap()
            .with_host(host);
        for (name, text, control) in STREAM_REGRESSIONS {
            let schedule = Schedule::from_text(text).unwrap();
            let finding = replay_checked_on::<Runner<Carrier>>(&prepared, &schedule)
                .unwrap()
                .unwrap();
            assert_eq!(finding.law, Law::SubscriptionOrder, "{host:?} {name}");
            assert_eq!(finding.schedule, schedule);
            let control = Schedule::from_text(control).unwrap();
            assert_eq!(
                replay_checked_on::<Runner<Carrier>>(&prepared, &control),
                Ok(None)
            );
        }
    }
}

fn compare_projection(tail: &str) {
    let app = Fixture::Subscription;
    let prepared = Prepared::compile(app).unwrap();
    let commands = Schedule::from_text(&format!("exact-schedule 2 4 0\n{tail}"))
        .unwrap()
        .commands;
    for host in [HostPolicy::Discard, HostPolicy::Keep] {
        let prepared = prepared.clone().with_host(host);
        let mut actual = prepared.subject(PressMode::Posted);
        let mut expected = app.model();
        for command in app.setup().into_iter().chain(commands.iter().cloned()) {
            let runner = actual.actual_subject().unwrap();
            let parsed = runner.data_ref().parsed;
            let journal_at = runner.journal_start() + runner.journal().count();
            let want = expected.step(command.clone());
            let got = actual.try_step(command.clone()).unwrap();
            assert_eq!(got.verdict, want.verdict, "{host:?} {command:?}");
            assert_eq!(got.observation.state, want.observation.state, "{command:?}");
            assert_eq!(
                got.observation.requests, want.observation.requests,
                "{command:?}"
            );
            assert_eq!(
                got.observation.capabilities, want.observation.capabilities,
                "{command:?}"
            );
            assert!(actual.mismatches().is_empty(), "{:?}", actual.mismatches());
            let runner = actual.actual_subject().unwrap();
            let next: Vec<_> = want
                .observation
                .capabilities
                .iter()
                .filter_map(|c| match c.status {
                    Status::Pending { next }
                        if c.work.identity.kind() == Kind::Subscription
                            && c.work.identity.generation() == want.observation.generation =>
                    {
                        Some(next)
                    }
                    _ => None,
                })
                .collect();
            let committed: Vec<_> = runner
                .streams()
                .into_iter()
                .map(|(_, _, count)| count.messages)
                .collect();
            assert_eq!(committed, next, "{command:?}");
            if let Command::Deliver { ticket, completion } = command {
                let expected_parses = usize::from(matches!(
                    want.verdict,
                    Verdict::Accepted | Verdict::CommitRefused
                ));
                assert_eq!(runner.data_ref().parsed - parsed, expected_parses);
                if want.verdict == Verdict::OutOfOrder {
                    let duplicate = want.observation.capabilities.iter().any(|c| {
                        c.work.identity.ticket() == ticket
                            && matches!(c.status, Status::Pending { next } if completion.sequence < next)
                    });
                    let reason = if duplicate {
                        "duplicate sequence"
                    } else {
                        "sequence gap"
                    };
                    assert!(
                        runner
                            .journal()
                            .skip(journal_at.saturating_sub(runner.journal_start()))
                            .any(|line| line.contains("out of order:") && line.contains(reason))
                    );
                }
            }
        }
    }
}

#[test]
fn gap_waits_with_the_carrier_until_redelivery() {
    compare_projection("deliver 1 1 value 2\ndeliver 1 0 value 1\ndeliver 1 1 value 2\n");
}

#[test]
fn duplicate_after_a_gap_leaves_the_subscription_live() {
    compare_projection(
        "deliver 1 1 value 2\ndeliver 1 0 value 1\ndeliver 1 0 value 7\ndeliver 1 1 value 2\n",
    );
}

#[test]
fn retiring_an_owner_cancels_its_native_subscription() {
    compare_projection("deliver 1 0 value 1\nretire 2\ndeliver 1 1 value 7\n");
}

#[test]
fn refused_application_spends_the_subscription() {
    compare_projection(
        "deliver 1 0 value 1\nrefuse\ndeliver 1 1 value 2\ndeliver 1 1 value 7\ndeliver 1 2 value 7\n",
    );
}

#[test]
fn a_restarted_subscription_has_a_new_identity_and_starts_at_zero() {
    compare_projection(
        "deliver 1 0 value 1\nreload\ncall post 3 0\ndrain\ndeliver 1 0 value 7\ndeliver 2 1 value 7\ndeliver 2 0 value 2\n",
    );
}

#[test]
fn retiring_the_stream_owner_keeps_the_sessions_reply() {
    compare_projection("call post 0 1\ndrain\nretire 3\ndeliver 2 0 value 7\n");
}

#[test]
fn a_retained_subscription_cannot_deliver_into_a_restored_session() {
    replay(
        "exact-schedule 2 4 0
create 0 Visit 1
create 1 Component 2
create 2 Argument 3
call post 3 0
drain
end
restore
deliver 1 2 value 1
",
    );
}

#[test]
#[ignore = "awaits scoped delivery for retained one-shot replies"]
fn retained_one_shot_cannot_spend_the_replacement_streams_zero() {
    let prepared = Prepared::compile(Fixture::Subscription)
        .unwrap()
        .with_host(HostPolicy::Keep);
    let schedule = Schedule::from_text(
        "exact-schedule 2 4 0\ncreate 0 Visit 1\ncreate 1 Component 2\ncreate 2 Argument 3\ncall post 0 1\ndrain\nreload\ncall post 3 0\ndrain\ndeliver 1 0 value 99\ndeliver 2 0 value 7\n",
    )
    .unwrap();
    let mut actual = prepared.subject(PressMode::Posted);
    let mut expected = Fixture::Subscription.model();
    for command in schedule.commands {
        let want = expected.step(command.clone());
        let got = actual.try_step(command.clone()).unwrap();
        assert_eq!(got.verdict, want.verdict, "{command:?}");
        assert_eq!(got.observation.state, want.observation.state, "{command:?}");
    }
}
