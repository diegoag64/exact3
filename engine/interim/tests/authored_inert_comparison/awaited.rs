use super::*;

fn driver(engine: &mut Captured, name: &str) -> Node {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: name.into(),
    }) else {
        panic!("missing {name}");
    };
    node
}

fn page_inputs(shape: &Shape) -> [Event; 2] {
    let node = |kind| {
        shape
            .nodes()
            .find(|(_, site)| site.kind == kind)
            .unwrap()
            .1
            .node
    };
    [
        Event::Press {
            node: node(Kind::Button),
        },
        Event::Text {
            node: node(Kind::Field),
            text: "edit".into(),
        },
    ]
}

#[test]
#[ignore = "awaits admission for unstamped node-id press and text"]
fn unstamped_press_and_text_drop_under_an_inert_ancestor() {
    let (mut engine, shape) = fixture_with_writes(Navigation::Plain, true);
    engine.take_revision().unwrap().unwrap();
    set(&mut engine, &shape, 0, 1);
    let verdicts = page_inputs(&shape).map(|input| post(&mut engine, input));
    let writes = engine.state(&["n".into()]).unwrap();
    assert_eq!(
        (verdicts, writes.as_slice()),
        ([false, false], &["0".to_owned()][..]),
        "unstamped press and text under an inert ancestor"
    );
}

#[test]
fn unstamped_press_and_text_are_current_session_commands_on_a_covered_visit() {
    let (mut engine, shape) = fixture_with_writes(Navigation::Push, true);
    engine.take_revision().unwrap().unwrap();
    let covered = shape
        .nodes()
        .find(|&(i, site)| site.kind == Kind::Button && shape.covers(i))
        .unwrap()
        .1
        .node;
    assert!(matches!(page_inputs(&shape)[0], Event::Press { node } if node == covered));
    assert_eq!(
        page_inputs(&shape).map(|input| post(&mut engine, input)),
        [true, true]
    );
    assert_eq!(engine.state(&["n".into()]).unwrap(), ["2"]);
}

#[test]
#[ignore = "awaits live visit coverage on native activation without authored inert"]
fn a_native_activate_held_before_a_push_drops_after_coverage_changes() {
    let (mut engine, shape) = fixture_with_writes(Navigation::Push, true);
    assert!(post(&mut engine, Event::Back));
    let node = shape
        .nodes()
        .find(|&(i, site)| site.kind == Kind::Button && shape.covers(i))
        .unwrap()
        .1
        .node;
    let held = engine.take_revision().unwrap().unwrap();
    let generation = held
        .nodes
        .iter()
        .find(|n| n.node == node)
        .unwrap()
        .generation;
    let target = Target::new(held.header.revision, node, generation);
    let push = driver(&mut engine, "open-push");
    assert!(post(&mut engine, Event::Press { node: push }));
    let visit = engine.scene_facts().visits.last().unwrap().0;
    commit(
        &mut engine,
        &[Op::SetProp {
            id: shape.sites[shape.scope].node,
            prop: PropId::NavigationKey,
            value: visit.to_string().into(),
        }],
    );
    assert!(!send(&mut engine, target, Event::Press { node }));
    let accepted = send(
        &mut engine,
        target,
        Event::Native {
            target,
            kind: NativeEvent::Activate,
            request: 1,
            value: String::new(),
        },
    );
    assert_eq!(
        (accepted, engine.state(&["n".into()]).unwrap().as_slice()),
        (false, &["0".to_owned()][..]),
        "native Activate reached the covered visit"
    );
}

#[test]
#[ignore = "awaits nested toolbar ownership inside an active sheet"]
fn an_active_toolbar_sheet_offers_its_own_focus_target() {
    let (mut engine, shape) = fixture(Navigation::Sheet);
    let sheet = shape.scope;
    let outlet = shape.sites[sheet].parent.unwrap();
    let toolbar = |i: usize| Op::SetProp {
        id: shape.sites[i].node,
        prop: PropId::AccessibilityRole,
        value: "toolbar".into(),
    };
    commit(&mut engine, &[toolbar(outlet), toolbar(sheet)]);
    set(&mut engine, &shape, 0, 1 << outlet);
    let mut publisher = Publisher::new(7, 1).unwrap();
    let publication = engine
        .image_scene(|kernel, engine| publisher.publish(kernel, &engine.scene_facts()))
        .unwrap()
        .unwrap()
        .unwrap();
    let mut focus = Applied::default();
    focus.apply(&publication).unwrap();
    let button = shape
        .nodes()
        .find(|&(i, site)| site.kind == Kind::Button && shape.ancestors(i).any(|a| a == sheet))
        .unwrap()
        .1
        .node;
    let expected = engine
        .image_read(|k, _, _| k.node(button).unwrap().key.generation as u64)
        .map(|generation| FocusTarget::Mounted(generation << 32 | u64::from(button)));
    assert_eq!(
        find(&focus, Query::First, |_| true).unwrap(),
        expected,
        "active toolbar sheet"
    );
}

#[test]
#[ignore = "awaits live descendant names in the painted accessibility reader"]
fn an_inert_separate_descendant_does_not_name_a_reachable_button() {
    use exact_kernel::{Kernel, NodeType};
    let mut kernel = Kernel::with_monospace();
    let prop = |id, prop, value| Op::SetProp { id, prop, value };
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::Pressable,
                },
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::Text,
                },
                Op::CreateView {
                    id: 3,
                    node_type: NodeType::View,
                },
                Op::CreateView {
                    id: 4,
                    node_type: NodeType::Text,
                },
                Op::SetChildren {
                    id: 1,
                    children: vec![2, 3],
                },
                Op::SetChildren {
                    id: 3,
                    children: vec![4],
                },
                prop(2, PropId::Text, "Public".into()),
                prop(3, PropId::Inert, true.into()),
                prop(4, PropId::Text, "Private".into()),
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    let mut producer = exact_scene::Producer::new(7, 1).unwrap();
    producer
        .publish(&kernel, &Default::default())
        .unwrap()
        .unwrap();
    let snapshot = producer.snapshot();
    assert_eq!(snapshot.name(1).as_deref(), Some("Public"));
    assert_eq!(snapshot.row::<Text>(4).unwrap().1, "Private");
    let read = exact_painted::read_accessibility(snapshot).unwrap();
    assert!(read[0].reachable);
    assert_eq!(read[0].name, "Public", "painted accessibility name");
}

fn cover_held_visit(engine: &mut Captured, shape: &Shape) {
    let push = driver(engine, "open-push");
    assert!(post(engine, Event::Press { node: push }));
    let visit = engine.scene_facts().visits.last().unwrap().0;
    commit(
        engine,
        &[Op::SetProp {
            id: shape.sites[shape.scope].node,
            prop: PropId::NavigationKey,
            value: visit.to_string().into(),
        }],
    );
    assert!(engine.take_revision().unwrap().is_none());
}

#[test]
#[ignore = "awaits live visit coverage for native callbacks without authored inert"]
fn native_callbacks_held_before_a_push_drop_on_the_covered_visit() {
    let (mut engine, shape) = fixture_with_writes(Navigation::Push, true);
    assert!(post(&mut engine, Event::Back));
    let held = engine.take_revision().unwrap().unwrap();
    let events = [
        (Kind::Link, NativeEvent::Navigate, "/sheet"),
        (Kind::Button, NativeEvent::Close, ""),
        (Kind::Button, NativeEvent::RequestClose, ""),
        #[cfg(exact_canvas_field_events)]
        (Kind::Field, NativeEvent::Focus, ""),
        #[cfg(exact_canvas_field_events)]
        (Kind::Field, NativeEvent::Blur, ""),
    ];
    cover_held_visit(&mut engine, &shape);
    let mut delivered = Vec::new();
    for (site, kind, value) in events {
        let node = shape
            .nodes()
            .find(|&(i, at)| at.kind == site && shape.covers(i))
            .unwrap()
            .1
            .node;
        let generation = held
            .nodes
            .iter()
            .find(|item| item.node == node)
            .unwrap()
            .generation;
        let target = Target::new(held.header.revision, node, generation);
        if send(
            &mut engine,
            target,
            Event::Native {
                target,
                kind,
                request: 1,
                value: value.into(),
            },
        ) {
            delivered.push(kind);
        }
    }
    assert!(
        delivered.is_empty(),
        "covered native callbacks delivered: {delivered:?}"
    );
}

#[test]
#[ignore = "awaits live visit coverage for completed edits without authored inert"]
fn completed_edits_held_before_a_push_drop_on_the_covered_visit() {
    let mut results = Vec::new();
    for kind in [Observed::Value, Observed::Composition] {
        let (mut engine, shape) = fixture_with_writes(Navigation::Push, true);
        assert!(post(&mut engine, Event::Back));
        let held = engine.take_revision().unwrap().unwrap();
        let node = shape
            .nodes()
            .find(|&(i, at)| at.kind == Kind::Field && shape.covers(i))
            .unwrap()
            .1
            .node;
        let generation = held
            .nodes
            .iter()
            .find(|item| item.node == node)
            .unwrap()
            .generation;
        let target = Target::new(held.header.revision, node, generation);
        if kind == Observed::Composition {
            assert!(scroll_transitions::observation(
                &mut engine,
                target,
                1,
                kind,
                Phase::Began,
                "draft"
            ));
        }
        cover_held_visit(&mut engine, &shape);
        let accepted =
            scroll_transitions::observation(&mut engine, target, 1, kind, Phase::Completed, "edit");
        let writes = engine.state(&["n".into()]).unwrap();
        results.push((accepted, writes));
    }
    assert_eq!(
        results,
        [(false, vec!["0".into()]), (false, vec!["0".into()])]
    );
}
