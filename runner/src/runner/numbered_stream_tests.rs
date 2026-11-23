use super::*;
use crate::runner::reply::SubscriptionRefusal;

#[derive(Clone, Copy, PartialEq)]
enum Frame {
    Value,
    Wait,
    Refuse,
    Yield,
}

struct Numbered {
    frame: Frame,
    sibling: bool,
    timer: bool,
    overrun: bool,
    parsed: usize,
}

impl DataSource for Numbered {
    fn numbered_subscriptions() -> bool {
        true
    }

    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        unreachable!()
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        let request = crate::Request::get("https://example.test/events");
        Ok(match source {
            "feed" => Answer::stream(request),
            "second" if self.timer => Answer::Later(request.wake(10)),
            _ => Answer::Later(request),
        })
    }

    fn more_for(&mut self, _: Target) -> Vec<crate::Request> {
        if std::mem::take(&mut self.sibling) {
            vec![crate::Request::get("https://example.test/sibling")]
        } else {
            vec![]
        }
    }

    fn timer_before_reply(
        &mut self,
        _: &Store,
        _: InFlight<'_>,
        _: Option<u64>,
    ) -> Option<(u64, crate::Request)> {
        Some((1, crate::Request::continuation(2)))
    }

    fn parse_fetch_for(
        &mut self,
        _: Target,
        _: Option<u64>,
        store: &mut Store,
        source: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Option<Answer>, DataError> {
        match (source, outcome) {
            ("second", _) if self.overrun => Err(DataError::Overrun("second overran".into())),
            ("feed", Outcome::Message(frame)) => {
                self.parsed += 1;
                match self.frame {
                    Frame::Value => Ok(Some(Answer::Now(Value::Number(
                        frame.data.parse().unwrap(),
                    )))),
                    Frame::Wait => {
                        store.set("frame", &frame.data)?;
                        Ok(None)
                    }
                    Frame::Refuse => {
                        store.set("frame", &frame.data)?;
                        Err(DataError::Unavailable("mapper refused this frame".into()))
                    }
                    Frame::Yield => Ok(Some(Answer::Later(crate::Request::continuation(3)))),
                }
            }
            _ => Ok(Some(Answer::Now(Value::Number(0.)))),
        }
    }

    fn grants(&self) -> &str {
        "secret.keep frame"
    }
}

fn boot_numbered(sibling: bool, timer: bool, overrun: bool) -> Runner<Numbered> {
    let other = if sibling {
        ""
    } else {
        "  resource first = first() as shape number\n  resource second = second() as shape number\n"
    };
    let plan = contract::compile(&format!(
        "component App\n{other}  state on = true\n  state divisor = 1\n  derive guard = 1 / divisor\n  resource feed = feed() when on as shape number\n  action stop(refuse: bool)\n    on = false\n    divisor = refuse ? 0 : 1\n  action start\n    on = true\n  view\n    text `${{feed}}/${{guard}}`\n"
    ))
    .unwrap();
    Runner::boot(
        plan,
        Numbered {
            frame: Frame::Value,
            sibling,
            timer,
            overrun,
            parsed: 0,
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn frame(data: &str) -> Message {
    Message {
        data: data.into(),
        ..Message::default()
    }
}

#[test]
fn numbered_ticket_survives_timer_reticket_before_it() {
    let mut r = boot_numbered(false, true, false);
    let issued = r.take_requests();
    assert_eq!(
        issued.iter().map(|r| r.target.as_str()).collect::<Vec<_>>(),
        ["first", "second", "feed"]
    );
    let deliver = r.bind_subscription(3).unwrap();
    r.advance(10.).unwrap();
    assert_eq!(
        r.pending.iter().map(|r| r.ticket).collect::<Vec<_>>(),
        [1, 4, 3]
    );
    assert!(deliver(&mut r, 0, frame("7")).unwrap().is_some());
    assert_eq!(r.resource("feed"), Some(&Value::Number(7.)));
}

#[test]
fn numbered_ticket_survives_overrun_reticket_before_it() {
    let mut r = boot_numbered(false, false, true);
    let issued = r.take_requests();
    assert_eq!(
        issued.iter().map(|r| r.target.as_str()).collect::<Vec<_>>(),
        ["first", "second", "feed"]
    );
    let deliver = r.bind_subscription(3).unwrap();
    r.fulfill(
        2,
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: vec![],
        }),
    )
    .unwrap();
    assert!(r.is_reask_wait(4));
    assert_eq!(
        r.pending.iter().map(|r| r.ticket).collect::<Vec<_>>(),
        [1, 4, 3]
    );
    assert!(deliver(&mut r, 0, frame("7")).unwrap().is_some());
    assert_eq!(r.resource("feed"), Some(&Value::Number(7.)));
}

#[test]
fn numbered_commit_advances_while_sibling_request_is_out() {
    let mut r = boot_numbered(true, false, false);
    assert_eq!(r.take_requests().len(), 2);
    let deliver = r.bind_subscription(1).unwrap();
    r.data().frame = Frame::Wait;
    assert!(deliver(&mut r, 0, frame("7")).unwrap().is_some());
    assert_eq!(r.store.get("frame"), Some("7"));
    assert!(r.holds(2));
    assert!(matches!(
        deliver(&mut r, 0, frame("99")),
        Err(SubscriptionRefusal::Duplicate)
    ));
    assert_eq!(r.store.get("frame"), Some("7"));
    assert!(deliver(&mut r, 1, frame("8")).unwrap().is_some());
    assert_eq!(r.store.get("frame"), Some("8"));
    assert_eq!(r.data_ref().parsed, 2);
}

#[test]
fn numbered_refusal_returns_cause_and_spends_the_binding() {
    let mut r = boot_numbered(false, false, false);
    let deliver = r.bind_subscription(3).unwrap();
    deliver(&mut r, 0, frame("7")).unwrap();
    r.data().frame = Frame::Refuse;
    let refusal = deliver(&mut r, 1, frame("8")).unwrap_err();
    assert!(
        matches!(
            refusal,
            SubscriptionRefusal::Commit(RunnerError::Data {
                ref resource,
                error: DataError::Unavailable(ref reason),
            }) if resource == "feed" && reason == "mapper refused this frame"
        ),
        "{refusal:?}"
    );
    assert_eq!(r.resource("feed"), Some(&Value::Number(7.)));
    assert!(r.failed_resources()[0]
        .1
        .contains("mapper refused this frame"));
    assert_eq!(r.store.get("frame"), None);
    assert!(!r.holds(3));
    assert!(matches!(
        deliver(&mut r, 1, frame("9")),
        Err(SubscriptionRefusal::Consumed)
    ));

    assert_eq!(r.data_ref().parsed, 2);
}

#[test]
fn numbered_gap_returns_the_same_message_for_retry() {
    let mut r = boot_numbered(false, false, false);
    let deliver = r.bind_subscription(3).unwrap();
    let later = frame("746831");
    let body = later.data.as_ptr();
    let SubscriptionRefusal::Gap {
        next: 0,
        message: returned,
    } = deliver(&mut r, 1, later).unwrap_err()
    else {
        panic!("a gap must return its message");
    };
    assert_eq!(returned.data.as_ptr(), body);
    deliver(&mut r, 0, frame("7")).unwrap();
    deliver(&mut r, 1, returned).unwrap();
    assert_eq!(r.resource("feed"), Some(&Value::Number(746831.)));
}

#[test]
fn numbered_mapper_resume_keeps_the_committed_sequence() {
    let mut r = boot_numbered(false, false, false);
    r.take_requests();
    let deliver = r.bind_subscription(3).unwrap();
    r.data().frame = Frame::Yield;
    deliver(&mut r, 0, frame("7")).unwrap();
    assert_eq!(r.streams()[0].2.messages, 1);
    let [turn]: [_; 1] = r.take_requests().try_into().unwrap();
    let Err(SubscriptionRefusal::Settling(next)) = deliver(&mut r, 1, frame("8")) else {
        panic!("the next message waits with its carrier");
    };
    r.fulfill(
        turn.ticket,
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: vec![],
        }),
    )
    .unwrap();
    assert_eq!(r.streams()[0].2.messages, 1);
    r.data().frame = Frame::Value;
    deliver(&mut r, 1, next).unwrap();
    assert_eq!(r.resource("feed"), Some(&Value::Number(8.)));
}

#[test]
fn numbered_cancellation_releases_the_yielded_turn_only_on_acceptance() {
    for issued in [false, true] {
        let mut r = boot_numbered(false, false, false);
        let deliver = r.bind_subscription(3).unwrap();
        r.take_requests();
        r.data().frame = Frame::Yield;
        deliver(&mut r, 0, frame("7")).unwrap();
        let [(_, turn)]: [_; 1] = r.mapper_turn_tickets().try_into().unwrap();
        if issued {
            assert_eq!(r.take_requests()[0].ticket, turn);
        }

        r.act("stop", vec![Value::Bool(true)]).unwrap_err();
        assert!(r.holds(3));
        assert!(r.holds(turn));
        assert_eq!(r.mapper_turns.records(), 1);
        assert!(r.take_explicit_aborts().is_empty());

        r.act("stop", vec![Value::Bool(false)]).unwrap();
        assert!(!r.holds(3));
        assert!(!r.holds(turn));
        assert_eq!(
            r.mapper_turns.records(),
            0,
            "the carrier never delivers the turn"
        );
        assert!(
            r.take_requests().is_empty(),
            "cancelled work cannot leave the runner"
        );
    }
}

#[test]
fn numbered_subscription_lookup_probes_at_most_each_request_once() {
    let runner = boot_numbered(false, false, false);
    let mut pending = vec![runner.pending[0].clone(); 64];
    for (index, request) in pending.iter_mut().enumerate() {
        request.ticket = index as u64 + 1;
    }

    let within_bound = |probes, pending| probes <= pending;

    for size in [8, 64] {
        let requests = &pending[..size];
        let target = requests.last().unwrap().ticket;
        let start = std::time::Instant::now();
        let mut probes = 0;
        let found = crate::runner::reply::subscription_request(requests, target, |request| {
            probes += 1;
            request.ticket
        });
        let elapsed = start.elapsed();
        assert_eq!(found.map(|request| request.ticket), Some(target));
        assert!(within_bound(probes, size));
        let mut seed_probes = 0;
        let mut key = |request: &PendingReq| {
            seed_probes += 1;
            request.ticket
        };
        assert!(crate::runner::reply::subscription_request(requests, target, &mut key).is_some());
        let seeded = crate::runner::reply::subscription_request(requests, target, key);
        assert_eq!(seeded.map(|request| request.ticket), Some(target));
        assert!(
            !within_bound(seed_probes, size),
            "a second probe per request exceeds the bound"
        );
        println!("{size} pending: {probes} comparisons, {seed_probes} seeded, {elapsed:?}");
    }
}

#[test]
fn restarting_one_numbered_stream_in_place_revokes_its_old_ticket() {
    let mut runner = boot_numbered(false, false, false);
    let old_ticket = 3;
    let old_delivery = runner.bind_subscription(old_ticket).unwrap();
    let frame = |data: &str| Message {
        data: data.into(),
        ..Message::default()
    };
    old_delivery(&mut runner, 0, frame("7")).unwrap();
    assert_eq!(runner.resource("feed"), Some(&Value::Number(7.)));

    runner.act("stop", vec![Value::Bool(false)]).unwrap();
    runner.act("start", vec![]).unwrap();
    let new_ticket = runner.streams()[0].1;
    assert_ne!(old_ticket, new_ticket);
    let new_delivery = runner.bind_subscription(new_ticket).unwrap();
    assert!(matches!(
        old_delivery(&mut runner, 1, frame("99")),
        Err(SubscriptionRefusal::Ended)
    ));
    assert!(new_delivery(&mut runner, 1, frame("99")).is_err());
    new_delivery(&mut runner, 0, frame("8")).unwrap();
    assert_eq!(runner.resource("feed"), Some(&Value::Number(8.)));
    assert_eq!(runner.streams()[0].2.messages, 1);
}
