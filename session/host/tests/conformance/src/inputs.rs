//! Scroll and clock records over the journey fixture (LLP 1172.025 A2a).
use super::*;
use exact_session_host::ScrollMotion;

/// Compare the journey fixture on two independently launched hosts. Named refusals
/// are checked at their record and leave that record's behaviour uncompared.
pub fn conform_inputs(host: &mut impl Host, reference: &mut impl Host) -> Vec<Failure> {
    let mut failed = vec![];
    let mut step = |record: Record| {
        let expected = reference.send(record.clone());
        let actual = host.send(record.clone());
        let refuses = record
            .verb()
            .filter(|v| host.about().refuses.iter().any(|r| r == v));
        let fine = match refuses {
            Some(verb) => actual.result.as_ref().err().is_some_and(|d| {
                d.id == exact_session_host::About::refusal(host.about(), verb).id
                    && d.message.contains(verb)
            }),
            None => match (&actual.result, &expected.result) {
                (
                    Ok(Answered::Scrolled { position: a, .. }),
                    Ok(Answered::Scrolled { position: b, .. }),
                ) => a == b,
                (Ok(Answered::Clocked { now_ms: a }), Ok(Answered::Clocked { now_ms: b })) => {
                    a == b
                }
                (Ok(Answered::Requests(a)), Ok(Answered::Requests(b))) => {
                    a.len() == b.len()
                        && a.iter().zip(b).all(|(a, b)| {
                            let mut a = a.clone();
                            a.capability = b.capability.clone();
                            a == *b
                        })
                }
                (
                    Ok(Answered::Input { verdict: a, .. }),
                    Ok(Answered::Input { verdict: b, .. }),
                ) => a == b,
                (Ok(Answered::Opened(Ok(a))), Ok(Answered::Opened(Ok(b)))) => a == b,
                (Ok(Answered::Texts(a)), Ok(Answered::Texts(b))) => a == b,
                _ => false,
            },
        };
        if !fine {
            failed.push(Failure {
                step: format!("{record:?}"),
                what: "input record",
                host: format!("{actual:?}"),
                reference: format!("{expected:?}"),
            });
        }
    };
    step(Record::Open("/".into()));
    for _ in 0..2 {
        step(Record::Scroll {
            test_id: "products".into(),
            motion: ScrollMotion::End,
        });
        step(Record::Requests);
    }
    // Reply capabilities belong to each host; each completion uses its own authority.
    drop(step);
    for h in [
        &mut *host as &mut dyn Host,
        &mut *reference as &mut dyn Host,
    ] {
        if let Ok(Answered::Requests(work)) = h.send(Record::Requests).result {
            for w in work {
                let reply = Completion::Response {
                    status: 200,
                    headers: vec![],
                    body: b"1".to_vec(),
                };
                if !matches!(
                    h.send(Record::Reply {
                        capability: w.capability,
                        reply
                    })
                    .result,
                    Ok(Answered::Replied(Verdict::Accepted))
                ) {
                    failed.push(Failure {
                        step: "append".into(),
                        what: "input record",
                        host: "reply refused".into(),
                        reference: "accepted".into(),
                    });
                }
            }
        }
    }
    let record = Record::Scroll {
        test_id: "products".into(),
        motion: ScrollMotion::End,
    };
    let (a, b) = (host.send(record.clone()), reference.send(record));
    if !matches!((&a.result,&b.result), (Ok(Answered::Scrolled { position: a, .. }), Ok(Answered::Scrolled { position: b, .. })) if a == b)
    {
        failed.push(Failure {
            step: "next page".into(),
            what: "input record",
            host: format!("{a:?}"),
            reference: format!("{b:?}"),
        });
    }
    for h in [
        &mut *host as &mut dyn Host,
        &mut *reference as &mut dyn Host,
    ] {
        h.send(Record::Type {
            test_id: "search".into(),
            text: "a".into(),
        })
        .result
        .unwrap();
        h.send(Record::Type {
            test_id: "search".into(),
            text: "final".into(),
        })
        .result
        .unwrap();
    }
    for by_ms in [Some(299.0), Some(1.0), None] {
        let record = Record::Clock { by_ms };
        let (a, b) = (host.send(record), reference.send(Record::Clock { by_ms }));
        let refuses = host.about().refuses.iter().any(|v| v == "clock");
        let fine = if refuses {
            a.result
                .as_ref()
                .err()
                .is_some_and(|d| d.message.contains("clock"))
        } else {
            matches!((&a.result,&b.result), (Ok(Answered::Clocked { now_ms: a }), Ok(Answered::Clocked { now_ms: b })) if a == b)
        };
        if !fine {
            failed.push(Failure {
                step: "clock".into(),
                what: "input record",
                host: format!("{a:?}"),
                reference: format!("{b:?}"),
            });
        }
    }
    failed
}
