use crate::{captured, entries::arm};
use captured::both::{exact_session_free, exact_session_run, fire, read_deadline, E};
use exact_apple_session::captured_session::Session;
use exact_engine_api::*;
use exact_engine_interim::Interim;
use exact_scene::Metrics;
use std::{cell::Cell, ffi::c_void, rc::Rc};
type SelectedSession = Session<E>;
struct Measured;
impl Platform for Measured {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        let w = text.chars().count() as f32 * size * 0.5;
        Metrics {
            width: w,
            height: size * 1.2,
            baseline: size * 0.8,
        }
    }
}
fn list() -> (*mut c_void, Rc<Cell<f64>>) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-list/app.contract");
    let plan = contract::compile_path(&path).unwrap().encode();
    let links = Interim::required_links(&plan).unwrap();
    let engine = E::from_plan_inputs::<true>(
        &plan,
        3,
        Box::new(Measured),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
        links,
    )
    .unwrap();
    let mut session = Session::prepared::<true>(engine).unwrap();
    let clock = Rc::new(Cell::new(10_000.));
    let now = clock.clone();
    assert_eq!(
        session
            .engine()
            .unwrap()
            .engine
            .live_clock(Box::new(move || now.get())),
        Verdict::Accepted,
    );
    (Box::into_raw(Box::new(session)).cast(), clock)
}
fn typed(raw: *mut c_void, text: &str) -> Vec<String> {
    let s = unsafe { &mut *raw.cast::<SelectedSession>() };
    let field = match s.engine().unwrap().sync(Question::Find {
        test_id: "search".into(),
    }) {
        Ok(Answered::Node(Some(n))) => n,
        other => panic!("{other:?}"),
    };
    assert!(s.post(Event::Text {
        node: field,
        text: text.into()
    }));
    assert!(unsafe { exact_session_run(raw) });
    s.engine()
        .unwrap()
        .take_work()
        .into_iter()
        .map(|w| w.url)
        .collect()
}
fn deadline(raw: *mut c_void, now: f64) -> Option<(ArmedDeadline, f64)> {
    let (mut at, mut leeway) = (0.0, 0.0);
    let mut arm = std::ptr::null_mut();
    if !unsafe { read_deadline(raw, now, &mut at, &mut leeway, &mut arm) } {
        return None;
    }
    let deadline = unsafe { *arm };
    assert_eq!(at, deadline.time.at_ms);
    unsafe { captured::exact_armed_deadline_release(arm) };
    Some((deadline, leeway))
}

#[test]
fn the_wake_exports_refuse_early_and_ask_once() {
    let (raw, clock) = list();
    assert_eq!(
        deadline(raw, clock.get()),
        None,
        "an idle list arms nothing"
    );
    assert_eq!(typed(raw, "a"), ["https://list.example/rows/1"]);
    clock.set(10_100.0);
    assert!(typed(raw, "ab").is_empty());
    let (arm, leeway) = deadline(raw, clock.get()).unwrap();
    assert_eq!((arm.time.at_ms, leeway), (10_400., 30.));
    let mut ran = true;
    assert!(!unsafe { fire(raw, &arm, 10_399., &mut ran) });
    assert!(!ran, "an early reading records no turn");
    assert_eq!(deadline(raw, clock.get()), Some((arm, leeway)));

    clock.set(10_412.);
    assert!(unsafe { fire(raw, &arm, clock.get(), &mut ran) });
    assert!(ran);
    let session = unsafe { &mut *raw.cast::<SelectedSession>() };
    assert_eq!(
        session
            .engine()
            .unwrap()
            .take_work()
            .into_iter()
            .map(|work| work.url)
            .collect::<Vec<_>>(),
        ["https://list.example/search/ab"],
    );
    assert_eq!(deadline(raw, clock.get()), None);
    assert!(unsafe { fire(raw, &arm, clock.get(), &mut ran) });
    assert!(!ran, "the released arm cannot fire again");
    unsafe { exact_session_free(raw) };
}

#[test]
fn the_leeway_is_a_tenth_of_the_wait_or_the_declared_tolerance() {
    let d = |at_ms, tolerance_ms| {
        Some(Deadline {
            at_ms,
            now_ms: 0.0,
            tolerance_ms,
        })
    };
    assert_eq!(arm(d(1_300.0, 0.0), 1_000.0), Some((1_300.0, 30.0)));
    assert_eq!(arm(d(1_300.0, 50.0), 1_000.0), Some((1_300.0, 50.0)));
    assert_eq!(
        arm(d(900.0, 0.0), 1_000.0),
        Some((900.0, 0.0)),
        "a past deadline wakes now"
    );
    assert_eq!(arm(None, 1_000.0), None);
}

#[test]
#[cfg(exact_native)]
#[ignore = "awaits a captured value completion that dispatches only the change reader"]
fn a_field_with_both_readers_observes_input_then_change() {
    let plan = contract::compile(
        r#"component App
  state during = ""
  state after = ""
  state edits = 0
  state changes = 0
  action edit(value: string)
    during = value
    edits = edits + 1
  action finish(value: string)
    after = value
    changes = changes + 1
  view
    input input=edit change=finish testId="field" aria-label="Field"
"#,
    )
    .unwrap()
    .encode();
    let mut engine = E::from_plan_inputs::<false>(
        &plan,
        3,
        Box::new(Measured),
        exact_engine_interim::DEFAULT_VIEWPORT,
        Interim::required_links(&plan).unwrap(),
    )
    .unwrap();
    engine.install_field_policy();
    engine.open("/").unwrap();
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "field".into(),
    }) else {
        panic!("the field was not shown");
    };
    let generation = revision
        .nodes
        .iter()
        .find(|n| n.node == node)
        .unwrap()
        .generation;
    let shown = engine.shown_identity();
    let slots = [
        "during".into(),
        "after".into(),
        "edits".into(),
        "changes".into(),
    ];
    assert_eq!(
        engine.post_shown(
            shown,
            h.revision,
            generation,
            Event::Text {
                node,
                text: "B".into(),
            },
        ),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&slots).unwrap(), ["\"B\"", "\"\"", "1", "0"]);
    let mut record = Observation::new(
        h.session,
        h.revision,
        h.generation,
        node,
        generation,
        0,
        exact_scene::Observed::Value as u32,
        exact_scene::Phase::Completed as u32,
    );
    record.value_count = 1;
    assert_eq!(
        engine.post(Event::Observed {
            record,
            value: b"B".to_vec(),
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&slots).unwrap(), ["\"B\"", "\"B\"", "1", "1"]);
}

#[cfg(exact_native)]
fn secure_field_session() -> (SelectedSession, ShownIdentity, exact_scene::Target) {
    field_session_with_reader(Some(true))
}

#[cfg(exact_native)]
fn field_session_with_reader(
    key: Option<bool>,
) -> (SelectedSession, ShownIdentity, exact_scene::Target) {
    let reader = match key {
        Some(true) => "key=save",
        Some(false) => "hover=show",
        None => "",
    };
    let plan = contract::compile(&format!(
        r#"component App
  state saved = ""
  action save(value: string)
    saved = value
  action show(entered: bool)
    saved = "hover"
  view
    input type="password" {reader} input=save testId="field" aria-label="Password"
"#,
    ))
    .unwrap()
    .encode();
    let links = Interim::required_links(&plan).unwrap();
    let mut engine = E::from_plan_inputs::<false>(
        &plan,
        3,
        Box::new(Measured),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
        links,
    )
    .unwrap();
    engine.install_field_policy();
    match key {
        Some(true) => engine.install_key_receiver(),
        Some(false) => engine.install_hover_receiver(),
        None => {}
    }
    let mut session = Session::prepared::<true>(engine).unwrap();
    let revision = session.take().unwrap();
    let mut shown = exact_scene::Snapshot::default();
    shown.apply(&revision).unwrap();
    let engine = session.engine().unwrap();
    let header = revision.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(
            header.session,
            header.revision,
            header.generation
        )),
        Verdict::Accepted
    );
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "field".into(),
    }) else {
        panic!("secure field was not mounted");
    };
    let target = exact_scene::Target::new(
        header.revision,
        node,
        shown.item(node).unwrap().node.generation,
    );
    let identity = engine.engine.shown_identity();
    (session, identity, target)
}

#[cfg(exact_native)]
fn post_key(
    session: &mut SelectedSession,
    identity: &ShownIdentity,
    target: &exact_scene::Target,
    key: &[u8],
) -> (bool, bool) {
    let mut queued = false;
    let accepted = unsafe {
        captured::both::exact_session_native(
            (session as *mut SelectedSession).cast(),
            target,
            identity,
            exact_scene::NativeEvent::Key as u32,
            0,
            key.as_ptr(),
            key.len(),
            &mut queued,
        )
    };
    (accepted, queued)
}

#[test]
#[cfg(exact_native)]
fn oversized_key_is_refused_without_disclosing_it_in_diagnostics() {
    let (mut session, shown, target) = secure_field_session();
    let key = "é".repeat(128);
    let oversized = format!("{key}x");
    assert_eq!(
        post_key(&mut session, &shown, &target, oversized.as_bytes()),
        (false, false)
    );
    let diagnostic = std::str::from_utf8(session.error_output()).unwrap();
    assert!(diagnostic.contains("256"));
    assert!(!diagnostic.contains(&key));
    assert_eq!(session.engine().unwrap().run(), Verdict::Idle);
    assert_eq!(
        post_key(&mut session, &shown, &target, key.as_bytes()),
        (true, true)
    );
    assert!(session.run());
    assert_eq!(session.engine().unwrap().turns(0).len(), 2);
}

#[test]
#[cfg(exact_native)]
fn oversized_native_key_is_refused_with_no_key_receiver() {
    for reader in [Some(false), None] {
        let (mut session, shown, target) = field_session_with_reader(reader);
        for oversized in [[b'A'; 257], [0xff; 257]] {
            assert_eq!(
                post_key(&mut session, &shown, &target, &oversized),
                (false, false)
            );
            let diagnostic = std::str::from_utf8(session.error_output()).unwrap();
            assert!(diagnostic.contains("256"), "{diagnostic}");
            assert_eq!(session.engine().unwrap().run(), Verdict::Idle);
            assert_eq!(session.engine().unwrap().turns(0).len(), 1);
        }
        let engine = session.engine().unwrap();
        let input = Event::Native {
            target,
            kind: exact_scene::NativeEvent::Key,
            request: 0,
            value: "A".repeat(257),
        };
        assert_eq!(
            engine
                .engine
                .post_shown(shown, target.revision, target.generation, input),
            Verdict::AppRefused
        );
        assert_eq!(engine.run(), Verdict::Idle);
    }
}

#[test]
#[cfg(exact_native)]
fn secure_key_payload_is_absent_from_session_recorder_json() {
    let (mut session, shown, target) = secure_field_session();
    let key = "private-chord";
    assert_eq!(
        post_key(&mut session, &shown, &target, key.as_bytes()),
        (true, true)
    );
    let turn = assert_private_turn(&mut session, key);
    assert_eq!(turn["cause"]["Event"]["Native"]["kind"], "Key");
    assert_eq!(turn["cause"]["Event"]["Native"]["value"], "");
}

#[test]
#[cfg(exact_native)]
fn secure_text_payload_is_absent_from_session_recorder_json() {
    let (mut session, shown, target) = secure_field_session();
    let text = "private-edit";
    let mut queued = false;
    assert!(unsafe {
        captured::both::text(
            (&mut session as *mut SelectedSession).cast(),
            &target,
            &shown,
            text.as_ptr(),
            text.len(),
            &mut queued,
        )
    });
    assert!(queued);
    let turn = assert_private_turn(&mut session, text);
    assert_eq!(
        turn["cause"]["Event"]["Shown"]["input"]["Text"]["node"],
        target.node
    );
    assert_eq!(turn["cause"]["Event"]["Shown"]["input"]["Text"]["text"], "");
}

#[cfg(exact_native)]
fn assert_private_turn(session: &mut SelectedSession, payload: &str) -> serde_json::Value {
    assert!(session.run());
    let record = session
        .drive(&serde_json::json!({ "inspect": true }))
        .unwrap();
    let turn = &record["turns"][1];
    assert_eq!(turn["verdict"], "Accepted");
    assert_eq!(turn["writes"][0]["slot"], "saved");
    assert!(
        !turn["writes"].to_string().contains(payload),
        "the write exposes secure input"
    );
    assert!(
        !record.to_string().contains(payload),
        "the recorder exposes secure input"
    );
    turn.clone()
}
