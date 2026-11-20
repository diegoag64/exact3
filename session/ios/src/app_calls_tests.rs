use super::*;
use exact_apple_tool::calls_wire::{AppCallExchange, AppCallRequest};
use exact_engine_api::{Cause, Reply, Verdict};
use serde_json::json;

fn calls(host: &mut Ios, delivery: Option<(&CapabilityInfo, Reply)>) -> AppCallExchange {
    let request = match delivery {
        Some((capability, reply)) => AppCallRequest::Deliver {
            capability: capability.clone(),
            reply,
        },
        None => AppCallRequest::Take,
    };
    host.call_exchange(request).unwrap()
}

fn exchange(host: &mut Ios, wire: Value) -> Value {
    let stream = host.stream.as_mut().expect("resident listener");
    writeln!(stream.get_mut(), "{wire}").unwrap();
    let mut line = Vec::new();
    exact_session_host::read_reply(stream, &mut line).unwrap();
    serde_json::from_slice(&line).unwrap()
}

fn shown(host: &mut Ios, id: &str, expected: &str) {
    let answer = host.exchange(&Record::Texts(id.into())).unwrap();
    assert!(
        matches!(answer, Answered::Texts(ref texts) if texts == &[expected]),
        "UIKit {id}: {answer:?}"
    );
}

fn answer(title: &str) -> Reply {
    Reply::Called(Ok(exact_plan::Value::record(vec![
        exact_plan::Value::from(title),
    ])
    .to_bytes()))
}

#[test]
#[ignore = "checks resident app calls against UIKit on one pooled simulator"]
fn resident_app_calls() {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    type Case = fn(&mut Ios, &caltrain::Scratch);

    let fixture = caltrain::Scratch::at(fixture_root());
    let (scratch, mut host) = launch(&fixture.0.join("app"));
    let cases: &[(&str, Case)] = &[
        ("ordered answers", ordered_answers),
        ("inline, late and aborted replies", refuse_inline_and_late),
        ("malformed responses", refuse_malformed_responses),
        ("UIKit tap", settle_uikit_tap),
        ("carrier restart and replay", restart_carrier),
        ("lost and truncated responses", retry_committed_delivery),
        ("listener work", check_listener_work),
        (
            "pending follow-up after replacement",
            adopt_pending_follow_up,
        ),
        ("exited listener", |host, _| {
            crate::typed_tests::exited_listener_refuses_build_and_reads(host);
        }),
    ];
    let mut failed = Vec::new();
    for (index, &(name, check)) in cases.iter().enumerate() {
        if index != 0 {
            host.seed.clear();
            host.journal.clear();
            host.restart(None).unwrap();
        }
        let start = Instant::now();
        if catch_unwind(AssertUnwindSafe(|| check(&mut host, &scratch))).is_err() {
            failed.push(name);
        }
        eprintln!("{name}: {:.3}s", start.elapsed().as_secs_f64());
    }
    assert!(failed.is_empty(), "app-call cases failed: {failed:?}");
}

fn ordered_answers(host: &mut Ios, _scratch: &caltrain::Scratch) {
    assert!(matches!(
        host.exchange(&Record::Open("/".into())),
        Ok(Answered::Opened(Ok(_)))
    ));
    let Ok(Answered::Build(build)) = host.send(Record::Build).result else {
        panic!("the calling resident did not answer why");
    };
    let selection = build.publication.unwrap().selection;
    assert_eq!(selection["catalogue"], "rust-app-calls");
    assert_eq!(selection["rust features"], "app-calls");
    assert!(selection["swift flag selection"].contains("-D APP_CALLS"));
    shown(host, "first", "Waiting");
    shown(host, "next", "Finding nearest");
    let opened = calls(host, None);
    let [first] = opened.released.as_slice() else {
        panic!("open released {:?}", opened.released)
    };
    assert_eq!(first.source, "greet");
    let delivered = calls(host, Some((&first.capability, answer("Hello First"))));
    assert_eq!(delivered.verdict, Some(Verdict::Accepted));
    shown(host, "first", "Hello First");
    let [next] = delivered.released.as_slice() else {
        panic!("first delivery released {:?}", delivered.released)
    };
    assert_eq!(next.source, "nearest");
    assert_eq!(
        next.args,
        exact_plan::Value::list(vec![exact_plan::Value::from("Hello First")]).to_bytes()
    );
    shown(host, "next", "Finding nearest");
    let delivered = calls(
        host,
        Some((&next.capability, answer("Station from the nearest reply"))),
    );
    assert_eq!(delivered.verdict, Some(Verdict::Accepted));
    assert!(delivered.released.is_empty());
    shown(host, "next", "Station from the nearest reply");
}

fn fixture_root() -> PathBuf {
    exact_apple_tool::root().join(format!(
        "target/ios-app-call-fixture/{}",
        std::process::id()
    ))
}

fn launch(target: &Path) -> (caltrain::Scratch, Ios) {
    let scratch = caltrain::Scratch::new();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/call-fixture");
    // The staged data crate stays at the depth from which its runner path resolves.
    exact_session::copy_app(&app, target).unwrap();
    let host = scratch
        .launch_from("app-calls", target)
        .expect("launch the app-call fixture");
    (scratch, host)
}

fn refuse_inline_and_late(host: &mut Ios, _scratch: &caltrain::Scratch) {
    assert!(matches!(
        host.exchange(&Record::Open("/".into())),
        Ok(Answered::Opened(Ok(_)))
    ));
    let old = calls(host, None).released.remove(0);
    let before = host.at;
    let mixed = exchange(
        host,
        json!({
            "open": "/",
            "app_calls": {"deliver": {"capability": old.capability, "reply": answer("Inline")}}
        }),
    );
    assert!(
        mixed["error"].as_str().is_some_and(
            |error| error.contains("an app-call exchange must be a separate listener request")
        ),
        "{mixed}"
    );
    shown(host, "first", "Waiting");
    assert_eq!(host.at, before);
    assert!(calls(host, None).released.is_empty());

    assert!(matches!(
        host.exchange(&Record::Press("replace".into())),
        Ok(Answered::Input {
            verdict: Verdict::Accepted,
            ..
        })
    ));
    let changed = calls(host, None);
    assert_eq!(changed.cancelled, [old.capability.ticket]);
    let before = host.at;
    let turns_before = inspect(host).turns.len();
    let late = calls(host, Some((&old.capability, answer("Late"))));
    assert_eq!(late.verdict, Some(Verdict::Cancelled));
    assert!(late.released.is_empty());
    assert_eq!(host.at, before);
    assert_eq!(
        inspect(host).turns.len(),
        turns_before,
        "a late reply opened a phantom turn"
    );
    shown(host, "first", "Waiting");

    host.seed = "abort-app-call".into();
    host.restart(None).unwrap();
    assert!(matches!(
        host.exchange(&Record::Open("/".into())),
        Ok(Answered::Opened(Ok(_)))
    ));
    let call = calls(host, None).released.remove(0);
    let before = host.at;
    let abort = host
        .call_exchange(AppCallRequest::Deliver {
            capability: call.capability.clone(),
            reply: answer("Aborted"),
        })
        .err()
        .expect("the listener aborted before delivering");
    assert!(
        abort
            .message
            .contains("app-call delivery aborted before commit"),
        "{abort:?}"
    );
    shown(host, "first", "Waiting");
    assert_eq!(host.at, before);
    let inspection = host
        .call_exchange(AppCallRequest::Inspect)
        .unwrap()
        .inspection
        .unwrap();
    assert_eq!(inspection.calls[0].settled, None);
    assert!(!inspection
        .turns
        .iter()
        .any(|turn| turn.cause == Cause::Deliver(call.capability.ticket)));
}

fn restart_carrier(host: &mut Ios, _scratch: &caltrain::Scratch) {
    #[cfg(debug_assertions)]
    let starts_before = _scratch.1.count();
    assert!(matches!(
        host.send(Record::Open("/".into())).result,
        Ok(Answered::Opened(Ok(_)))
    ));
    shown(host, "next", "Station near Hello First");
    assert!(matches!(
        host.send(Record::Press("stop".into())).result,
        Ok(Answered::Input {
            verdict: Verdict::Accepted,
            ..
        })
    ));
    shown(host, "first", "Failed");
    let records = host
        .call_exchange(AppCallRequest::Inspect)
        .unwrap()
        .inspection
        .unwrap();
    assert!(
        records.calls.iter().any(|call| call.source == "greet"
            && call
                .settled
                .as_ref()
                .is_some_and(|status| status.starts_with("greet: the carrier ended"))),
        "{records:?}"
    );
    assert!(matches!(
        host.send(Record::Press("replace".into())).result,
        Ok(Answered::Input {
            verdict: Verdict::Accepted,
            ..
        })
    ));
    shown(host, "next", "Station near Hello Replacement");
    #[cfg(debug_assertions)]
    assert_eq!(
        _scratch.1.count() - starts_before,
        2,
        "the failed carrier and its replacement started"
    );
    let journal = host.journal.clone();
    host.restart(None).unwrap();
    host.play(&journal, |_, _, _| Ok(())).unwrap();
    shown(host, "next", "Station near Hello Replacement");
    #[cfg(debug_assertions)]
    assert_eq!(
        _scratch.1.count() - starts_before,
        2,
        "replay must use the journal's answers"
    );
}

fn changed_calls(host: &mut Ios, name: &str, open: bool) -> Vec<AppCallExchange> {
    let record = if open {
        Record::Open("/".into())
    } else {
        Record::Press("replace".into())
    };
    let acted = host.exchange(&record).unwrap();
    assert!(
        matches!(
            acted,
            Answered::Opened(Ok(_))
                | Answered::Input {
                    verdict: Verdict::Accepted,
                    ..
                }
        ),
        "{acted:?}"
    );
    let released = calls(host, None);
    assert_eq!(released.released.len(), 1);
    assert_eq!(released.released[0].source, "greet");
    let first = format!("Hello {name}");
    let followed = calls(
        host,
        Some((&released.released[0].capability, answer(&first))),
    );
    assert_eq!(followed.verdict, Some(Verdict::Accepted));
    assert_eq!(followed.released.len(), 1);
    assert_eq!(followed.released[0].source, "nearest");
    let final_text = format!("Station near {first}");
    let delivered = calls(
        host,
        Some((&followed.released[0].capability, answer(&final_text))),
    );
    assert_eq!(delivered.verdict, Some(Verdict::Accepted));
    assert!(delivered.released.is_empty());
    shown(host, "next", &final_text);
    vec![released, followed, delivered]
}

fn inspect(host: &mut Ios) -> exact_apple_tool::calls_wire::AppCallInspection {
    host.call_exchange(AppCallRequest::Inspect)
        .unwrap()
        .inspection
        .unwrap()
}

// One press changes one argument and releases two calls. Each exchange drains one turn.
// Each stage holds at most one pending ticket. The input allows sixteen visits and the
// deliveries twelve and eight, including the listener's settlement before each answer.
fn check_work(
    history: usize,
    batches: Vec<AppCallExchange>,
    turns: usize,
    elapsed: Duration,
) -> Result<(), String> {
    let sizes = batches
        .iter()
        .map(|batch| (batch.work.keys, batch.work.turns, batch.work.ticket_visits))
        .collect::<Vec<_>>();
    eprintln!("{history} retained app calls: {sizes:?}, {turns} turns, elapsed {elapsed:?}");
    if turns != 3
        || sizes
            .iter()
            .map(|&(keys, turns, _)| (keys, turns))
            .ne([(2, 1), (3, 1), (1, 1)])
    {
        return Err(format!(
            "one input and two delivery turns: {turns}, {sizes:?}"
        ));
    }
    if sizes
        .iter()
        .zip([16, 12, 8])
        .any(|(&(_, _, visits), bound)| visits > bound)
    {
        return Err(format!(
            "the engine visited issued ticket history: {sizes:?}"
        ));
    }
    Ok(())
}

fn check_listener_work(host: &mut Ios, _scratch: &caltrain::Scratch) {
    changed_calls(host, "First", true);
    for index in 1..=64 {
        let before = inspect(host);
        let started = Instant::now();
        let name = if index % 2 == 0 {
            "First"
        } else {
            "Replacement"
        };
        let batches = changed_calls(host, name, false);
        if [1, 8, 64].contains(&index) {
            let elapsed = started.elapsed();
            let after = inspect(host);
            assert_eq!(before.calls.len(), index * 2);
            assert_eq!(after.calls.len(), before.calls.len() + 2);
            check_work(
                before.calls.len(),
                batches,
                after.turns.len() - before.turns.len(),
                elapsed,
            )
            .unwrap();
        }
    }
    host.seed = "app-calls-scan-history".into();
    host.restart(None).unwrap();
    changed_calls(host, "First", true);
    let before = inspect(host);
    let started = Instant::now();
    let seeded = changed_calls(host, "Replacement", false);
    let elapsed = started.elapsed();
    let after = inspect(host);
    assert!(check_work(
        before.calls.len(),
        seeded,
        after.turns.len() - before.turns.len(),
        elapsed
    )
    .unwrap_err()
    .starts_with("the engine visited issued ticket history"));
}

fn retry_committed_delivery(host: &mut Ios, _scratch: &caltrain::Scratch) {
    for seed in ["truncate-app-call-answer", "drop-app-call-answer"] {
        recovered_delivery(host, seed);
    }
}

fn recovered_delivery(host: &mut Ios, seed: &str) {
    host.journal.clear();
    host.seed = seed.into();
    host.restart(None).unwrap();
    let opened = host.send(Record::Open("/".into()));
    assert!(
        matches!(opened.result, Ok(Answered::Opened(Ok(_)))),
        "{opened:?}"
    );
    shown(host, "next", "Station near Hello First");
    let journal = host.journal.clone();
    assert_eq!(journal.len(), 3, "{journal:?}");
    for (entry, source) in journal[1..].iter().zip(["greet", "nearest"]) {
        assert!(
            matches!(
                entry, replay::Entry::AppCall(call, Reply::Called(Ok(_)), Verdict::Accepted)
                if call.source == source
            ),
            "{entry:?}"
        );
    }
    let inspect = host
        .call_exchange(AppCallRequest::Inspect)
        .unwrap()
        .inspection
        .unwrap();
    assert_eq!(
        inspect
            .turns
            .iter()
            .filter(|turn| matches!(turn.cause, Cause::Deliver(_)))
            .count(),
        2,
        "{inspect:?}"
    );
    host.seed.clear();
    host.restart(None).unwrap();
    host.play(&journal, |_, _, _| Ok(())).unwrap();
    shown(host, "first", "Hello First");
    shown(host, "next", "Station near Hello First");
}

fn refuse_malformed_responses(host: &mut Ios, _scratch: &caltrain::Scratch) {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    assert!(matches!(
        host.exchange(&Record::Open("/".into())),
        Ok(Answered::Opened(Ok(_)))
    ));
    let before = host.at;
    assert!(before.applied > 0);
    let both = json!({
        "seq": 1,
        "error": "an ambiguous envelope",
        "appCalls": AppCallExchange::default(),
        "at": {"applied": 999, "presented": 999},
    });
    let mut outcomes = vec![];
    for malformed in ["[]".into(), "{".into(), both.to_string()] {
        let (client, peer) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let peer = std::thread::spawn(move || {
            let mut stream = BufReader::new(peer);
            let mut line = vec![];
            while exact_session_host::read_reply(&mut stream, &mut line).unwrap() != 0 {
                let wire: Value = serde_json::from_slice(&line).unwrap();
                assert_eq!(wire["seq"], 1);
                if writeln!(stream.get_mut(), "{malformed}").is_err() {
                    break;
                }
                line.clear();
            }
        });
        let listener = host.stream.replace(BufReader::new(client));
        let response = catch_unwind(AssertUnwindSafe(|| {
            host.call_exchange(AppCallRequest::Take)
        }));
        host.stream = listener;
        peer.join().unwrap();
        assert_eq!(host.at, before);
        outcomes.push(response.map(|r| r.err().map(|e| e.message)));
    }
    assert!(
        outcomes.iter().all(
            |r| matches!(r, Ok(Some(message)) if message.contains("invalid app-call response"))
        ),
        "{outcomes:?}"
    );
    assert_eq!(calls(host, None).released.len(), 1);
}

fn settle_uikit_tap(host: &mut Ios, _scratch: &caltrain::Scratch) {
    host.seed = "tap-app-call-from-uikit".into();
    host.restart(None).unwrap();
    assert!(matches!(
        host.send(Record::Open("/".into())).result,
        Ok(Answered::Opened(Ok(_)))
    ));
    shown(host, "next", "Station near Hello First");
    assert_eq!(inspect(host).calls.len(), 2);

    let until = Instant::now() + Duration::from_secs(2);
    loop {
        let first = host.exchange(&Record::Texts("first".into())).unwrap();
        if matches!(first, Answered::Texts(ref texts) if texts == &["Waiting"]) {
            break;
        }
        assert!(
            Instant::now() < until,
            "UIKit did not take the independent tap: {first:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let observed = host.send(Record::Texts("next".into()));
    assert!(
        matches!(observed.result, Ok(Answered::Texts(ref texts)) if texts == &["Station near Hello Replacement"]),
        "{observed:?}"
    );
}

fn adopt_pending_follow_up(host: &mut Ios, scratch: &caltrain::Scratch) {
    use exact_session_host::{Applied, StagedStyle};
    use std::cell::Cell;

    #[cfg(debug_assertions)]
    let starts_before = scratch.1.count();
    let fixture = fixture_root().join("app");
    let built = exact_session::built_carrier()(&fixture).unwrap();
    let first = Cell::new(true);
    let marker = scratch.0.join("nearest-pending");
    let wrote = marker.clone();
    let starts = Box::new(move || {
        let mut command = built();
        if first.replace(false) {
            command.env("EXACT_TEST_HOLD_NEAREST", &wrote);
        }
        command
    });
    host.carrier = Some(carrier::Carrier::new(starts, scratch.1.clone()));

    let open = host.record_event(Record::Open("/".into()));
    assert!(matches!(open, Ok(Answered::Opened(Ok(_)))), "{open:?}");
    host.settle_through_release("nearest").unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !marker.is_file() {
        assert!(
            Instant::now() < deadline,
            "the original carrier did not start nearest"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    shown(host, "next", "Finding nearest");
    let before = inspect(host);
    assert_eq!(before.calls.len(), 2);
    assert_eq!(before.calls[1].source, "nearest");
    assert_eq!(before.calls[1].settled, None);

    let edit = Record::SetStyle {
        test_id: "replace".into(),
        property: "opacity".into(),
        value: "0.65".into(),
    };
    let source = fs::read(fixture.join("app.contract")).unwrap();
    let digest = exact_session_host::revision_of(&[], &source);
    let at = host.at;
    let refused = host.staged_style(
        edit.clone(),
        &digest,
        Box::new(|| Err("seeded style commit refusal".into())),
    );
    let Err((revision, error)) = refused else {
        panic!("the staged commit accepted its refusal seed");
    };
    assert_eq!(revision, at);
    assert!(
        error.message.contains("seeded style commit refusal"),
        "{error:?}"
    );
    assert_eq!(inspect(host).calls[1].settled, None);
    #[cfg(debug_assertions)]
    assert_eq!(
        scratch.1.count() - starts_before,
        1,
        "the refused candidate ran no carrier"
    );

    let edited = host.send(edit);
    assert!(
        matches!(edited.result, Ok(Answered::StyleSet(Applied::Replayed))),
        "{edited:?}"
    );
    let next = host.send(Record::Texts("next".into()));
    assert!(
        matches!(next.result, Ok(Answered::Texts(ref texts)) if texts == &["Station near Hello First"]),
        "{next:?}"
    );
    #[cfg(debug_assertions)]
    assert_eq!(
        scratch.1.count() - starts_before,
        2,
        "only the adopted host starts a fresh carrier"
    );
    assert_eq!(inspect(host).calls[1].settled.as_deref(), Some("answered"));
}
