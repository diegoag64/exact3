use super::*;
use exact_engine_api::reply_authority::{Comparison, ReplyEpoch};

const TARGET: u64 = 7;

fn reader_subject(retained: usize) -> (Captured, ShownIdentity, Target) {
    let bytes = contract::compile(&format!(
        r#"component App
  state count = 0
  state visible = true
  state off = false
  state inert = false
  action hearKey(value: string)
    count = count + 1
  action hearHover(entered: bool)
    count = count + 1
  action remove
    visible = false
  action disable
    off = true
  action putAside
    inert = true
  view
    column
      button "Remove" press=remove testId="remove"
      button "Disable" press=disable testId="disable"
      button "Inert" press=putAside testId="inert"
      column inert=inert
        if visible
          input type="password" key=hearKey hover=hearHover disabled=off testId="owner" aria-label="owner"
        input testId="unread" aria-label="unread"
      for row in range({retained}) key=row
        text `${{row}}`
"#,
    ))
    .unwrap()
    .encode();
    let mut engine = Captured::from_captured_plan::<false>(
        &bytes,
        TARGET,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    engine.install_field_policy();
    engine.install_key_receiver();
    engine.install_hover_receiver();
    engine.open("/").unwrap();
    let shown = engine.take_revision().unwrap().unwrap();
    let h = shown.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let target = find_target(&mut engine, "owner");
    let identity = engine.shown_identity();
    (engine, identity, target)
}

fn find_target(engine: &mut Captured, id: &str) -> Target {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() }) else {
        panic!("missing {id}");
    };
    let shown = engine.scene.snapshot();
    Target::new(
        shown.header.revision,
        node,
        shown.item(node).unwrap().node.generation,
    )
}

fn fire(
    engine: &mut Captured,
    identity: ShownIdentity,
    target: Target,
    kind: NativeEvent,
) -> Verdict {
    let verdict = engine.post_shown(
        identity,
        target.revision,
        target.generation,
        Event::Native {
            target,
            kind,
            request: 0,
            value: if kind == NativeEvent::Key {
                "a\nKeyA\nfalse\nfalse".into()
            } else {
                String::new()
            },
        },
    );
    if verdict == Verdict::Queued {
        engine.run()
    } else {
        verdict
    }
}

fn change(engine: &mut Captured, id: &str) {
    let node = find_target(engine, id).node;
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
}

enum Fault {
    Session,
    Generation,
    Construction,
    Target(Seed),
}

fn refuse(kind: NativeEvent, fault: &Fault, omit: bool) -> (Verdict, usize) {
    let (mut engine, mut identity, mut target) = reader_subject(8);
    let omitted = match fault {
        Fault::Session => {
            identity.construction.session += 1;
            Some(Comparison::Session)
        }
        Fault::Generation => {
            identity.construction.generation += 1;
            Some(Comparison::Generation)
        }
        Fault::Construction => {
            identity.construction.stamp = ReplyEpoch::default().construction(TARGET).stamp;
            Some(Comparison::Stamp)
        }
        Fault::Target(seed) => {
            match seed {
                Seed::ReaderRevision => target.revision += 1,
                Seed::ReaderGeneration => target.generation += 1,
                Seed::ReaderLive => change(&mut engine, "remove"),
                Seed::ReaderDisabled => change(&mut engine, "disable"),
                Seed::ReaderInert => change(&mut engine, "inert"),
                Seed::ReaderCovered => engine
                    .runner
                    .as_mut()
                    .unwrap()
                    .kernel_mut()
                    .set_host_cover(target.node, Some(exact_kernel::HostCover::Whole))
                    .unwrap(),
                Seed::ReaderHandler => target = find_target(&mut engine, "unread"),
                _ => unreachable!("named reader comparison"),
            }
            if omit {
                engine.seed_native(*seed);
            }
            None
        }
    };
    if omit {
        engine.replies.as_mut().unwrap().omit = omitted;
    }
    let before = engine.turns(0).len();
    let verdict = fire(&mut engine, identity, target, kind);
    (verdict, engine.turns(0).len() - before)
}

#[test]
fn captured_key_and_hover_refuse_each_bad_identity_and_eligibility() {
    for kind in [
        NativeEvent::Key,
        NativeEvent::HoverEnter,
        NativeEvent::HoverLeave,
    ] {
        for (fault, expected) in [
            (Fault::Session, Verdict::WrongSession),
            (Fault::Generation, Verdict::StaleGeneration),
            (Fault::Construction, Verdict::StaleGeneration),
            (Fault::Target(Seed::ReaderRevision), Verdict::Dropped),
            (Fault::Target(Seed::ReaderGeneration), Verdict::Dropped),
            (Fault::Target(Seed::ReaderLive), Verdict::Dropped),
            (Fault::Target(Seed::ReaderDisabled), Verdict::Dropped),
            (Fault::Target(Seed::ReaderInert), Verdict::Dropped),
            (Fault::Target(Seed::ReaderCovered), Verdict::Dropped),
            (Fault::Target(Seed::ReaderHandler), Verdict::Dropped),
        ] {
            assert_eq!(refuse(kind, &fault, false), (expected, 0));
            let (verdict, turns) = refuse(kind, &fault, true);
            assert_eq!(
                turns, 1,
                "{kind:?}, {expected:?}: the seed reached dispatch ({verdict:?})"
            );
            eprintln!("{kind:?} {expected:?}: correct 0 turns, omission {turns} ({verdict:?})");
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn reader_admission_does_not_walk_retained_nodes() {
    for rows in [8, 64] {
        for kind in [
            NativeEvent::Key,
            NativeEvent::HoverEnter,
            NativeEvent::HoverLeave,
        ] {
            let accept = |seed| {
                let (mut engine, identity, target) = reader_subject(rows);
                engine.seed_native(seed);
                let before = engine.scene.input_work();
                let started = std::time::Instant::now();
                assert_eq!(fire(&mut engine, identity, target, kind), Verdict::Accepted);
                let [walks, builds] = engine.scene.input_work();
                let counts = [walks - before[0], builds - before[1]];
                assert_eq!(engine.turns(0).len(), 2);
                eprintln!("{rows} retained rows, {kind:?}, {seed:?}: {counts:?} walks and temporary revisions, 1 turn, {:?}", started.elapsed());
                counts
            };
            assert_eq!(accept(Seed::None), [0, 0]);
            assert_eq!(accept(Seed::ReaderWalk), [1, 1]);
        }
    }
}

fn key(target: Target, value: String) -> Event {
    Event::Native {
        target,
        kind: NativeEvent::Key,
        request: 0,
        value,
    }
}

#[test]
fn captured_key_bounds_utf8_before_queueing() {
    let record = "é".repeat(128);
    assert_eq!(record.len(), MAX_NATIVE_KEY_BYTES);
    for (seed, expected) in [
        (Seed::None, Verdict::AppRefused),
        (Seed::KeyLength, Verdict::Queued),
    ] {
        let (mut engine, identity, target) = reader_subject(8);
        engine.seed_native(seed);
        let oversized = key(target, format!("{record}x"));
        assert_eq!(
            engine.post_shown(identity, target.revision, target.generation, oversized),
            expected,
            "257 bytes must be refused at posting unless the bound is seeded out",
        );
        if seed == Seed::KeyLength {
            continue;
        }
        assert_eq!(engine.run(), Verdict::Idle);
        assert_eq!(engine.turns(0).len(), 1);
        assert_eq!(
            engine.post_shown(
                identity,
                target.revision,
                target.generation,
                key(target, record.clone())
            ),
            Verdict::Queued,
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(engine.turns(0).len(), 2);
    }
}

#[test]
fn key_payload_is_absent_from_turn_trace() {
    let secret = "private-chord";
    let record = |seed| {
        let (mut engine, identity, target) = reader_subject(8);
        engine.seed_native(seed);
        let input = key(target, format!("{secret}\nKeyA\nfalse\nfalse"));
        assert_eq!(
            engine.post_shown(identity, target.revision, target.generation, input),
            Verdict::Queued,
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(engine.turns(0).len(), 2);
        engine.turns(1).pop().unwrap()
    };
    let payload_absent = |turn: &Turn| {
        matches!(
            &turn.cause,
            Cause::Event(Event::Native { kind: NativeEvent::Key, value, .. }) if value.is_empty()
        ) && !format!("{turn:?}").contains(secret)
    };
    assert!(
        payload_absent(&record(Seed::None)),
        "the recorded key retained its input"
    );
    assert!(
        !payload_absent(&record(Seed::KeyRecord)),
        "the trace check must detect a retained key"
    );
}

#[test]
fn captured_text_reaches_a_change_only_reader() {
    let bytes = contract::compile(
        r#"component App
  state value = "A"
  action finish(draft: string)
    value = draft
  view
    input value=value change=finish testId="owner" aria-label="Owner"
"#,
    )
    .unwrap()
    .encode();
    let open = || {
        let mut engine = Captured::from_captured_plan::<false>(
            &bytes,
            TARGET,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Links::ALL,
        )
        .unwrap();
        engine.install_field_policy();
        engine.open("/").unwrap();
        let h = engine.take_revision().unwrap().unwrap().header;
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
        engine
    };
    let mut engine = open();
    let target = find_target(&mut engine, "owner");
    let identity = engine.shown_identity();
    let input = Event::Text {
        node: target.node,
        text: "B".into(),
    };
    assert_eq!(
        engine.post_shown(identity, target.revision, target.generation, input.clone()),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine.runner.as_ref().unwrap().slot("value"),
        Some(&Value::str("B"))
    );
    assert_eq!(engine.turns(0).len(), 2);
    let mut engine = open();
    engine.shown_identity();
    assert_eq!(find_target(&mut engine, "owner"), target);
    let turns = engine.turns(0).len();
    assert_eq!(
        engine.post_shown(identity, target.revision, target.generation, input),
        Verdict::StaleGeneration
    );
    assert_eq!(engine.run(), Verdict::Idle);
    assert_eq!(engine.turns(0).len(), turns);
}

#[test]
fn queued_readers_resolve_an_outlet_change_without_a_new_visit() {
    let bytes = contract::compile(
        r#"routes nav
  home "/"
    detail "/detail"
component App
  state separate = true
  state heard = 0
  action show
    nav = push(nav, "/detail")
  action cover
    separate = false
  action key(name: string)
    heard = heard + 1
  action hover(entered: bool)
    heard = heard + 1
  view
    main navigationBack="back"
      button "Show" press=show testId="show"
      button "Cover" press=cover testId="cover"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}`
            input key=key hover=hover testId="owner" aria-label="Owner"
        else if separate
          column navigationBack="back"
            column navigationKey=`${e.id}`
              text "Detail"
        else
          column navigationKey=`${e.id}`
            text "Detail"
"#,
    )
    .unwrap()
    .encode();
    for kind in [
        NativeEvent::Key,
        NativeEvent::HoverEnter,
        NativeEvent::HoverLeave,
    ] {
        let mut engine = Captured::from_captured_plan::<false>(
            &bytes,
            TARGET,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Links::ALL,
        )
        .unwrap();
        engine.install_key_receiver();
        engine.install_hover_receiver();
        engine.open("/").unwrap();
        let publish = |engine: &mut Captured| {
            let h = engine.take_revision().unwrap().unwrap().header;
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
        };
        publish(&mut engine);
        change(&mut engine, "show");
        publish(&mut engine);
        let target = find_target(&mut engine, "owner");
        assert!(!engine.scene.snapshot().inert(target.node));
        let visits = engine.at.visits.clone();
        assert_eq!(visits.len(), 2);
        let cover = find_target(&mut engine, "cover");
        let owner = engine.shown_identity();
        assert_eq!(
            engine.post_shown(
                owner,
                cover.revision,
                cover.generation,
                Event::Press { node: cover.node }
            ),
            Verdict::Queued
        );
        let input = Event::Native {
            target,
            kind,
            request: 0,
            value: if kind == NativeEvent::Key {
                "a".into()
            } else {
                String::new()
            },
        };
        assert_eq!(
            engine.post_shown(owner, target.revision, target.generation, input),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(engine.at.visits, visits);
        let kernel = engine.runner.as_ref().unwrap().kernel();
        assert_eq!(
            kernel.node(target.node).unwrap().key.generation,
            target.generation
        );
        assert!(
            !engine.scene.snapshot().inert(target.node),
            "there was no intervening publication"
        );
        let mut fresh = exact_scene::Producer::new(TARGET, 1).unwrap();
        fresh
            .publish(kernel, &engine.at.scene_facts())
            .unwrap()
            .unwrap();
        assert!(
            fresh.snapshot().inert(target.node),
            "the outlet now covers the original node"
        );
        let turns = engine.turns(0).len();
        assert_eq!(engine.run(), Verdict::Dropped, "{kind:?}");
        assert_eq!(engine.turns(0).len(), turns);
    }
}
