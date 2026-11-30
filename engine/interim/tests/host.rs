//! The host seam runs from delivered plan bytes, with no source files.
use exact_engine_api::*;
use exact_engine_interim::Interim;
use exact_scene::{Snapshot, Text};
use std::{cell::RefCell, rc::Rc};

fn viewport() -> Viewport {
    Viewport {
        width: 390.,
        height: 844.,
        font: 17.,
    }
}
type Calls = Rc<RefCell<Vec<(String, f32, f32)>>>;
struct Measured(Calls);
impl Platform for Measured {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        self.0.borrow_mut().push((text.into(), size, width));
        Metrics {
            width: 40.,
            height: size * 2.,
            baseline: size,
        }
    }
}
fn engine() -> (Interim, Calls) {
    let plan = contract::compile("component App\n  state draft = \"start\"\n  action edit(v: string)\n    draft = v\n  view\n    column\n      input value=draft input=edit testId=\"field\" aria-label=\"Draft\"\n      text draft\n").unwrap();
    let calls = Rc::new(RefCell::new(vec![]));
    let host = Box::new(Measured(calls.clone()));
    let engine = Interim::from_plan(
        &plan.encode(),
        7,
        host,
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    (engine, calls)
}
fn field(e: &mut Interim) -> u32 {
    let Answered::Node(Some(n)) = e
        .sync(Question::Find {
            test_id: "field".into(),
        })
        .unwrap()
    else {
        panic!()
    };
    n
}
fn ack(r: &Revision) -> Acknowledgement {
    Acknowledgement::new(r.header.session, r.header.revision, r.header.generation)
}
fn edit(e: &mut Interim, node: u32, text: &str) {
    assert_eq!(
        e.post(Event::Text {
            node,
            text: text.into()
        }),
        Verdict::Queued
    );
    assert_eq!(e.run(), Verdict::Accepted);
}
#[test]
fn plan_boot_measures_through_the_host_and_has_no_source_map() {
    let (mut e, calls) = engine();
    e.open("/").unwrap();
    let n = field(&mut e);
    let r = e.take_revision().unwrap().unwrap();
    assert!(!calls.borrow().is_empty());
    assert!(calls.borrow().iter().all(|(_, size, _)| *size == 17.));
    assert!(r.nodes.iter().any(|n| n.height == 34.));
    assert_eq!(e.sync(Question::Site { node: n }), Err(Verdict::AppRefused));
    assert_eq!(e.sync(Question::Sources), Ok(Answered::Texts(vec![])));
    assert_eq!(
        e.sync(Question::SetToken {
            name: "ink".into(),
            value: "red".into()
        }),
        Err(Verdict::AppRefused)
    );
}
#[test]
fn withheld_writes_coalesce_against_the_acknowledged_revision_and_equal_a_walk() {
    let (mut e, _) = engine();
    e.open("/").unwrap();
    let n = field(&mut e);
    let first = e.take_revision().unwrap().unwrap();
    let mut snapshot = Snapshot::default();
    snapshot.apply(&first).unwrap();
    edit(&mut e, n, "first");
    assert!(e.take_revision().unwrap().is_none());
    edit(&mut e, n, "second");
    assert!(e.take_revision().unwrap().is_none());
    assert_eq!(e.acknowledge(ack(&first)), Verdict::Accepted);
    let change = e.take_revision().unwrap().unwrap();
    assert_eq!(change.header.base, first.header.revision);
    assert_eq!(change.header.whole, 0);
    snapshot.apply(&change).unwrap();
    assert_eq!(Some(snapshot.tables()), e.walk().unwrap());
    assert_eq!(
        snapshot
            .tables()
            .sides
            .texts
            .values()
            .filter(|(_, t)| t == "second")
            .count(),
        2
    );
    assert!(snapshot.row::<Text>(n).is_some());
}
#[test]
fn acknowledgement_checks_session_generation_and_taken_identity() {
    let (mut e, _) = engine();
    assert_eq!(
        e.acknowledge(Acknowledgement::new(7, 1, 1)),
        Verdict::OutOfOrder
    );
    e.open("/").unwrap();
    let r = e.take_revision().unwrap().unwrap();
    assert_eq!(
        e.acknowledge(Acknowledgement::new(8, r.header.revision, 1)),
        Verdict::WrongSession
    );
    assert_eq!(
        e.acknowledge(Acknowledgement::new(7, r.header.revision, 2)),
        Verdict::StaleGeneration
    );
    assert_eq!(
        e.acknowledge(Acknowledgement::new(7, r.header.revision + 1, 1)),
        Verdict::OutOfOrder
    );
    assert!(e.take_revision().unwrap().is_none());
    assert_eq!(e.acknowledge(ack(&r)), Verdict::Accepted);
}
#[test]
fn resize_drains_posted_input_and_refuses_nonpositive_or_nonfinite_components() {
    let (mut e, calls) = engine();
    e.open("/").unwrap();
    let n = field(&mut e);
    let r = e.take_revision().unwrap().unwrap();
    assert_eq!(e.acknowledge(ack(&r)), Verdict::Accepted);
    e.post(Event::Text {
        node: n,
        text: "queued".into(),
    });
    let small = Viewport {
        width: 320.,
        height: 568.,
        font: 21.,
    };
    assert_eq!(e.resize(small), Verdict::Accepted);
    assert_eq!(e.run(), Verdict::Idle);
    let r = e.take_revision().unwrap().unwrap();
    assert_eq!(
        r.nodes
            .iter()
            .find(|n| n.node == r.children[0])
            .unwrap()
            .width,
        320.
    );
    assert!(calls.borrow().iter().any(|(_, size, _)| *size == 21.));
    assert_eq!(
        e.sync(Question::Text { node: n }),
        Ok(Answered::Texts(vec!["queued".into()]))
    );
    assert_eq!(e.acknowledge(ack(&r)), Verdict::Accepted);
    for bad in [0., -1., f32::NAN, f32::INFINITY] {
        for v in [
            Viewport {
                width: bad,
                ..small
            },
            Viewport {
                height: bad,
                ..small
            },
            Viewport { font: bad, ..small },
        ] {
            let measured = calls.borrow().len();
            assert_eq!(e.resize(v), Verdict::AppRefused);
            assert!(e.take_revision().unwrap().is_none());
            assert_eq!(calls.borrow().len(), measured);
        }
    }
}

#[test]
fn shown_input_keeps_its_cause_and_drops_unresolvable_or_noninput_targets() {
    let (mut e, _) = engine();
    e.open("/").unwrap();
    let n = field(&mut e);
    let r = e.take_revision().unwrap().unwrap();
    let generation = r.nodes.iter().find(|row| row.node == n).unwrap().generation;
    let input = Event::Text {
        node: n,
        text: "shown".into(),
    };
    let shown = Event::Shown {
        revision: r.header.revision,
        generation,
        input: Box::new(input.clone()),
    };
    e.post(shown.clone());
    assert_eq!(e.run(), Verdict::Accepted);
    assert_eq!(e.turns(1)[0].cause, Cause::Event(shown));
    for (revision, generation, input) in [
        (r.header.revision + 1, generation, input.clone()),
        (r.header.revision, generation + 1, input),
        (
            r.header.revision,
            generation,
            Event::Press { node: u32::MAX },
        ),
        (r.header.revision, generation, Event::Back),
    ] {
        let event = Event::Shown {
            revision,
            generation,
            input: Box::new(input),
        };
        let from = e.turns(0).len() as u64;
        e.post(event);
        assert_eq!(e.run(), Verdict::Dropped);
        assert!(e.turns(from).is_empty());
    }
}

#[test]
fn text_queries_preserve_password_masking_and_descendant_order() {
    let plan = contract::compile("component App\n  view\n    column testId=\"root\"\n      text \"Before\"\n      input type=\"password\" value=\"secret\" aria-label=\"Password\"\n      text \"After\"\n").unwrap();
    let mut e = Interim::from_plan(
        &plan.encode(),
        7,
        Box::new(Measured(Rc::default())),
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    e.open("/").unwrap();
    let Answered::Node(Some(node)) = e
        .sync(Question::Find {
            test_id: "root".into(),
        })
        .unwrap()
    else {
        panic!("root");
    };
    assert_eq!(
        e.sync(Question::Text { node }),
        Ok(Answered::Texts(vec![
            "Before".into(),
            exact_runner::agent::MASKED.into(),
            "After".into()
        ]))
    );
}

#[test]
fn an_unpublished_scene_refusal_drops_shown_and_observed_edits() {
    use exact_scene::{Observed, Phase};
    let plan = contract::compile(
        r#"component App
  state role = "group"
  state draft = "start"
  state presses = 0
  state divisor = 1
  action changeRole
    role = "unknown-scene-role"
  action hit
    presses = presses + 1
  action abort
    presses = presses + 100
    divisor = 0
  action edit(value: string)
    draft = value
  view
    column
      button press=changeRole testId="change-role"
        text "Change role"
      button press=hit testId="target"
        text "Press"
      button press=abort testId="abort"
        text "Abort"
      input value=draft input=edit testId="field" aria-label="Draft"
      column role=role
        text "Other content"
      for item in range(1 / divisor) key=item
        text "Stable"
"#,
    )
    .unwrap();
    let mut engine = Interim::from_plan(
        &plan.encode(),
        7,
        Box::new(Measured(Rc::default())),
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    engine.open("/").unwrap();
    let node = field(&mut engine);
    let r = engine.take_revision().unwrap().unwrap();
    assert_eq!(engine.acknowledge(ack(&r)), Verdict::Accepted);
    let generation = r
        .nodes
        .iter()
        .find(|row| row.node == node)
        .unwrap()
        .generation;
    let shown = |text: &str| Event::Shown {
        revision: r.header.revision,
        generation,
        input: Box::new(Event::Text {
            node,
            text: text.into(),
        }),
    };
    let observed = |byte| {
        let mut record = Observation::new(
            r.header.session,
            r.header.revision,
            r.header.generation,
            node,
            generation,
            1,
            Observed::Value as u32,
            Phase::Completed as u32,
        );
        record.value_count = 1;
        Event::Observed {
            record,
            value: vec![byte],
        }
    };
    for event in [shown("a"), observed(b'b')] {
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    assert_eq!(engine.state(&["draft".into()]).unwrap(), ["\"b\""]);
    let Ok(Answered::Node(Some(abort))) = engine.sync(Question::Find {
        test_id: "abort".into(),
    }) else {
        panic!("abort control must mount");
    };
    assert_eq!(engine.post(Event::Press { node: abort }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::CommitRefused);
    assert_eq!(engine.state(&["presses".into()]).unwrap(), ["0"]);

    let Ok(Answered::Node(Some(change))) = engine.sync(Question::Find {
        test_id: "change-role".into(),
    }) else {
        panic!("role control must mount");
    };
    assert_eq!(engine.post(Event::Press { node: change }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let Ok(Answered::Node(Some(target))) = engine.sync(Question::Find {
        test_id: "target".into(),
    }) else {
        panic!("press target must mount");
    };
    assert_eq!(
        engine.post(Event::Shown {
            revision: r.header.revision,
            generation: r
                .nodes
                .iter()
                .find(|row| row.node == target)
                .unwrap()
                .generation,
            input: Box::new(Event::Press { node: target }),
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Dropped);
    assert_eq!(engine.state(&["presses".into()]).unwrap(), ["0"]);
    for event in [shown("c"), observed(b'd')] {
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Dropped);
        assert_eq!(engine.state(&["draft".into()]).unwrap(), ["\"b\""]);
    }
    let error = engine.take_revision().unwrap_err();
    assert!(
        error.contains("role `unknown-scene-role` is not in"),
        "{error}"
    );
}

fn find(engine: &mut impl Engine, test_id: &str) -> u32 {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: test_id.into(),
    }) else {
        panic!("missing {test_id}");
    };
    node
}

fn scene_generation(revision: &Revision, node: u32) -> u32 {
    revision
        .nodes
        .iter()
        .find(|item| item.node == node)
        .unwrap()
        .generation
}

fn held_press(revision: &Revision, node: u32) -> Event {
    Event::Shown {
        revision: revision.header.revision,
        generation: scene_generation(revision, node),
        input: Box::new(Event::Press { node }),
    }
}

#[cfg(exact_native)]
fn held_edit(revision: &Revision, node: u32) -> Event {
    let h = revision.header;
    let mut record = Observation::new(
        h.session,
        h.revision,
        h.generation,
        node,
        scene_generation(revision, node),
        1,
        exact_scene::Observed::Value as u32,
        exact_scene::Phase::Completed as u32,
    );
    record.value_count = 1;
    Event::Observed {
        record,
        value: b"x".into(),
    }
}

#[cfg(exact_native)]
fn assert_walk_admission(
    engine: &Interim<impl exact_engine_interim::Answering>,
    revision: &Revision,
    press: u32,
    field: u32,
    expected_press: Verdict,
    expected_edit: Verdict,
) {
    let mut walk = exact_scene::Producer::new(revision.header.session, 1).unwrap();
    walk.walked(engine.walk().unwrap().unwrap()).unwrap();
    let live = walk.snapshot();
    let target = exact_scene::Target::new(0, press, scene_generation(revision, press));
    assert_eq!(
        live.resolve(&target).is_ok(),
        expected_press == Verdict::Accepted
    );
    let edit = live
        .item(field)
        .is_some_and(|item| item.node.generation == scene_generation(revision, field));
    assert_eq!(edit, expected_edit == Verdict::Accepted);
}

#[cfg(all(exact_native, exact_canvas_draw))]
#[test]
fn an_appearance_commit_updates_coverage_before_publication() {
    use exact_engine_interim::{Calling, Declared, Drawing, Links};
    let plan = contract::compile(
        r#"routes nav
  home "/"
    detail "/detail"

shape Preferences
  prefersColorScheme: string

component App
  resource appearance = exactViewport() as shape Preferences
  state presses = 0
  state draft = ""
  action showDetail
    nav = push(nav, path("detail"))
  action hit
    presses = presses + 1
  action edit(value: string)
    draft = value
  view
    column navigationBack="back"
      canvas surface=rectangle(2) width=20 height=10
      for visit in stack(nav) key=visit.id
        if visit.name == "home"
          column navigationKey=`${visit.id}`
            button press=showDetail testId="open"
              text "Open"
            button press=hit testId="target"
              text "Press"
            input value=draft input=edit testId="field" aria-label="Draft"
        if visit.name == "detail" and appearance.prefersColorScheme == "dark"
          column navigationKey=`${visit.id}`
            text "Detail"
"#,
    )
    .unwrap()
    .encode();
    let core = Calling::<Declared>::new(
        &plan,
        7,
        Box::new(Measured(Rc::default())),
        viewport(),
        Links::ALL,
    )
    .unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    engine.open("/").unwrap();
    let open = find(&mut engine, "open");
    let target = find(&mut engine, "target");
    let field = find(&mut engine, "field");
    assert_eq!(engine.post(Event::Press { node: open }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let revision = engine.take_canvas_revision().unwrap().unwrap();
    let press = held_press(&revision.scene, target);
    let edit = held_edit(&revision.scene, field);
    assert_eq!(
        engine.acknowledge_canvas(&revision.acknowledgement),
        Verdict::Accepted
    );
    #[cfg(debug_assertions)]
    let before = engine.binding_stamp_checks();
    for (dark, verdict) in [(true, Verdict::Dropped), (false, Verdict::Accepted)] {
        assert!(engine.set_platform_dark(dark).unwrap());
        assert_walk_admission(
            &engine,
            &revision.scene,
            target,
            field,
            verdict,
            Verdict::Accepted,
        );
        assert_eq!(engine.post(press.clone()), Verdict::Queued);
        assert_eq!(engine.run(), verdict, "dark={dark}");
        assert_eq!(engine.post(edit.clone()), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted, "dark={dark}");
    }
    #[cfg(debug_assertions)]
    assert_eq!(engine.binding_stamp_checks() - before, 4);
}

#[cfg(exact_native)]
#[test]
fn an_inset_resize_updates_coverage_in_both_directions_before_publication() {
    let plan = contract::compile(
        r#"routes nav
  home "/"
    detail "/detail"

shape Viewport
  width: number

component App
  state presses = 0
  state draft = ""
  resource viewport = exactViewport() as shape Viewport
  action showDetail
    nav = push(nav, path("detail"))
  action hit
    presses = presses + 1
  action edit(value: string)
    draft = value
  view
    column navigationBack="back"
      for visit in stack(nav) key=visit.id
        if visit.name == "home"
          column navigationKey=`${visit.id}`
            button press=showDetail testId="open"
              text "Open"
            button press=hit testId="target"
              text "Press"
            input value=draft input=edit testId="field" aria-label="Draft"
        if visit.name == "detail" and viewport.width >= 400
          column navigationKey=`${visit.id}`
            text "Detail"
"#,
    )
    .unwrap();
    let mut engine = Interim::from_plan(
        &plan.encode(),
        7,
        Box::new(Measured(Rc::default())),
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    engine.open("/").unwrap();
    let open = find(&mut engine, "open");
    let target = find(&mut engine, "target");
    let field = find(&mut engine, "field");
    assert_eq!(engine.post(Event::Press { node: open }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let revision = engine.take_revision().unwrap().unwrap();
    let stamp = ack(&revision);
    assert_eq!(engine.acknowledge(stamp), Verdict::Accepted);
    let press = held_press(&revision, target);
    let edit = held_edit(&revision, field);
    #[cfg(debug_assertions)]
    let before = engine.binding_stamp_checks();
    assert_eq!(engine.post(press.clone()), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    for (width, verdict, presses) in [
        (500., Verdict::Dropped, "1"),
        (390., Verdict::Accepted, "2"),
    ] {
        assert_eq!(
            engine.resize_with_insets(
                Viewport {
                    width,
                    ..viewport()
                },
                SafeAreaInsets {
                    top: 12.,
                    ..SafeAreaInsets::default()
                },
            ),
            Verdict::Accepted
        );
        assert_walk_admission(
            &engine,
            &revision,
            target,
            field,
            verdict,
            Verdict::Accepted,
        );
        assert_eq!(engine.post(press.clone()), Verdict::Queued);
        assert_eq!(engine.run(), verdict, "width {width}");
        assert_eq!(engine.post(edit.clone()), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted, "width {width}");
        assert_eq!(engine.state(&["presses".into()]).unwrap(), [presses]);
    }
    assert_eq!(
        engine.resize(Viewport {
            font: 22.,
            ..viewport()
        }),
        Verdict::Accepted
    );
    assert_walk_admission(
        &engine,
        &revision,
        target,
        field,
        Verdict::Accepted,
        Verdict::Accepted,
    );
    assert_eq!(engine.post(press), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.post(edit), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    #[cfg(debug_assertions)]
    assert_eq!(engine.binding_stamp_checks() - before, 7);
}

#[test]
fn a_shown_press_is_dropped_when_its_row_leaves_the_window() {
    for rows in [32, 256, 2048] {
        window_exit(rows);
    }
}

fn window_exit(rows: u32) {
    let source = [
        r#"component App
  state presses = 0
  state draft = ""
  action hit
    presses = presses + 1
  action edit(value: string)
    draft = value
  view
    list virtualized=true height=96 width=320 estimated-item-height=32 testId="list"
      for row in range("#,
        &rows.to_string(),
        r#") key=row
        column height=32
          button press=hit testId=`row-${row}`
            text `Row ${row}`
          input value=draft input=edit testId=`field-${row}` aria-label="Draft"
"#,
    ]
    .concat();
    let plan = contract::compile(&source).unwrap();
    let mut engine = Interim::from_plan(
        &plan.encode(),
        7,
        Box::new(Measured(Rc::default())),
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    engine.open("/").unwrap();
    let r = engine.take_revision().unwrap().unwrap();
    assert_eq!(engine.acknowledge(ack(&r)), Verdict::Accepted);
    let row = find(&mut engine, "row-0");
    let list = find(&mut engine, "list");
    let press = held_press(&r, row);
    #[cfg(exact_native)]
    let field = find(&mut engine, "field-0");
    #[cfg(exact_native)]
    assert_walk_admission(
        &engine,
        &r,
        row,
        field,
        Verdict::Accepted,
        Verdict::Accepted,
    );
    assert_eq!(engine.post(press.clone()), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    #[cfg(exact_native)]
    {
        assert_eq!(engine.post(held_edit(&r, field)), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    assert_eq!(
        engine.post(Event::Scroll {
            node: list,
            motion: ScrollMotion::Offset(f64::from(rows - 3) * 32.),
            position: None,
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let walked = engine.walk().unwrap().unwrap();
    assert!(!walked.items.iter().any(|item| item.node.node == row));
    #[cfg(exact_native)]
    assert_walk_admission(&engine, &r, row, field, Verdict::Dropped, Verdict::Dropped);
    assert_eq!(engine.post(press), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Dropped);
    #[cfg(exact_native)]
    {
        assert_eq!(engine.post(held_edit(&r, field)), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Dropped);
    }
    assert_eq!(engine.state(&["presses".into()]).unwrap(), ["1"]);
}

#[cfg(exact_native)]
#[test]
fn a_one_button_native_bar_uses_the_authored_press_handler() {
    let source = r#"routes nav
  home "/"

component App
  state presses = 0
  state mode = "none"
  action showBar
    mode = "auto"
  action hit
    presses = presses + 1
  view
    column navigationBack="back"
      for visit in stack(nav) key=visit.id
        column navigationKey=`${visit.id}` navigationBar=mode
          header
            button press=hit testId="target"
              text "Press"
          button press=showBar testId="mode"
            text "Show bar"
"#;
    let plan = contract::compile(source).unwrap().encode();
    let mut engine = Interim::from_plan(
        &plan,
        7,
        Box::new(Measured(Rc::default())),
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    engine.open("/").unwrap();
    let target = find(&mut engine, "target");
    let mode = find(&mut engine, "mode");
    let revision = engine.take_revision().unwrap().unwrap();
    assert_eq!(engine.acknowledge(ack(&revision)), Verdict::Accepted);
    let press = held_press(&revision, target);
    assert_eq!(engine.post(press.clone()), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.post(Event::Press { node: mode }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let mut walk = exact_scene::Producer::new(7, 1).unwrap();
    walk.walked(engine.walk().unwrap().unwrap()).unwrap();
    assert!(walk.snapshot().inert(target));
    assert_eq!(engine.post(press), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Dropped);
    assert_eq!(engine.state(&["presses".into()]).unwrap(), ["1"]);
}

#[cfg(exact_native)]
#[test]
fn a_refused_scroll_turn_has_the_walks_header_verdict() {
    for rows in [8, 64, 512] {
        compare_refused_scroll(rows);
    }
}

#[cfg(exact_native)]
fn compare_refused_scroll(rows: usize) {
    let plan = contract::compile(&format!(
        r#"routes nav
  home "/"

component App
  state bar = "none"
  state divisor = 1
  state presses = 0
  action seek
    bar = "auto"
    divisor = 0
    scrollIntoView("feed", 80)
  action hit
    presses = presses + 1
  view
    column navigationBack="back"
      for visit in stack(nav) key=visit.id
        column navigationKey=`${{visit.id}}` navigationBar=bar
          header
            button press=hit testId="target"
              text "Hit"
          button press=seek testId="seek"
            text "Seek"
          list id="feed" virtualized=true height=60 estimated-item-height=20
            for j in range(100) key=j
              column
                text `${{j}}`
                for probe in range(1 / (j == 80 ? divisor : 1)) key=probe
                  text "probe"
          for row in range({rows}) key=row
            text `${{row}}`
"#,
    ))
    .unwrap();
    let mut engine = Interim::from_plan(
        &plan.encode(),
        7,
        Box::new(Measured(Rc::default())),
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    engine.open("/").unwrap();
    let seek = find(&mut engine, "seek");
    let press = find(&mut engine, "target");
    let revision = engine.take_revision().unwrap().unwrap();
    assert_eq!(engine.acknowledge(ack(&revision)), Verdict::Accepted);
    assert_eq!(engine.post(Event::Press { node: seek }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::CommitRefused);
    let mut walk = exact_scene::Producer::new(7, 1).unwrap();
    walk.walked(engine.walk().unwrap().unwrap()).unwrap();
    let target = exact_scene::Target::new(0, press, scene_generation(&revision, press));
    assert!(
        walk.snapshot().resolve(&target).is_err(),
        "the walk must cover the header"
    );
    #[cfg(debug_assertions)]
    let before = engine.binding_stamp_checks();
    for _ in 0..2 {
        assert_eq!(engine.post(held_press(&revision, press)), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Dropped, "{rows} retained rows");
    }
    #[cfg(debug_assertions)]
    assert_eq!(engine.binding_stamp_checks() - before, 1);
    assert_eq!(engine.state(&["presses".into()]).unwrap(), ["0"]);
}

#[cfg(exact_native)]
#[test]
fn generated_host_commits_compare_held_input_with_the_walk() {
    use exact_kernel::{BlockAxis, HostBlock, HostCover, NodeType, Op, PropId};

    for rows in [8, 64, 512] {
        let source = format!(
            r#"routes nav
  home "/"
    detail "/detail"

component App
  state draft = ""
  action open
    nav = push(nav, path("detail"))
  action edit(value: string)
    draft = value
  action hit
    let value = 1
  view
    column navigationBack="back" testId="outlet"
      for visit in stack(nav) key=visit.id
        if visit.name == "home"
          column navigationKey=`${{visit.id}}` testId="home"
            button press=open testId="open"
              text "Open"
            button press=hit testId="target"
              text "Hit"
            input value=draft input=edit testId="field" aria-label="Draft"
            text "Label" testId="label" color="ink"
            for row in range({rows}) key=row
              text `${{row}}`
"#,
        );
        let app = tempfile::tempdir().unwrap();
        let contract_path = app.path().join("app.contract");
        let design_path = app.path().join("app.forma");
        std::fs::write(&contract_path, &source).unwrap();
        let compile = |ink| {
            std::fs::write(&design_path, format!("forma t\n\ntheme\n  ink = {ink}\n")).unwrap();
            contract::compile_path_mapped(&contract_path)
                .unwrap()
                .0
                .encode()
        };
        let plan = compile("#112233");
        let mut engine = Interim::from_plan(
            &plan,
            7,
            Box::new(Measured(Rc::default())),
            viewport(),
            exact_engine_interim::Links::ALL,
        )
        .unwrap();
        engine.open("/").unwrap();
        let open = find(&mut engine, "open");
        let press = find(&mut engine, "target");
        let field = find(&mut engine, "field");
        let home = find(&mut engine, "home");
        let label = find(&mut engine, "label");
        let outlet = find(&mut engine, "outlet");
        assert_eq!(engine.post(Event::Press { node: open }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let revision = engine.take_revision().unwrap().unwrap();
        assert_eq!(engine.acknowledge(ack(&revision)), Verdict::Accepted);
        let press_event = held_press(&revision, press);
        let edit_event = held_edit(&revision, field);
        let check = |engine: &mut Interim, stage, admitted| {
            assert_walk_admission(engine, &revision, press, field, admitted, Verdict::Accepted);
            #[cfg(debug_assertions)]
            let stamp_hits = engine.binding_stamp_checks();
            assert_eq!(engine.post(press_event.clone()), Verdict::Queued);
            assert_eq!(engine.run(), admitted, "{rows} rows, {stage}");
            assert_eq!(engine.post(edit_event.clone()), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted, "{rows} rows, {stage}");
            #[cfg(debug_assertions)]
            assert_eq!(
                engine.binding_stamp_checks() - stamp_hits,
                2,
                "{rows} rows, {stage}"
            );
        };
        let accepted = Verdict::Accepted;
        let dropped = Verdict::Dropped;
        let commit = |engine: &mut Interim, apply: &mut dyn FnMut(&mut exact_kernel::Kernel)| {
            assert_eq!(
                engine.image_turn(Cause::Event(Event::Back), |kernel| {
                    apply(kernel);
                    accepted
                }),
                accepted
            );
        };
        check(&mut engine, "initial", accepted);
        let stamp = |kernel: &exact_kernel::Kernel| (kernel.incarnation(), kernel.epoch());
        let before = engine.image_read(|kernel, _, _| stamp(kernel)).unwrap();
        engine.replace_design_plan(&compile("#445566")).unwrap();
        assert_ne!(
            engine.image_read(|kernel, _, _| stamp(kernel)).unwrap(),
            before
        );
        check(&mut engine, "design plan", accepted);

        for stage in ["host block", "host cover", "intrinsic size", "text metrics"] {
            commit(&mut engine, &mut |kernel| {
                let before = stamp(kernel);
                match stage {
                    "host block" => kernel
                        .set_host_block(
                            home,
                            Some(HostBlock {
                                width: BlockAxis::Is(200.),
                                height: BlockAxis::Is(100.),
                                tactic: Default::default(),
                            }),
                        )
                        .unwrap(),
                    "host cover" => kernel
                        .set_host_cover(home, Some(HostCover::Edges([5.; 4])))
                        .unwrap(),
                    "intrinsic size" => kernel.set_intrinsic_size(press, Some((30., 20.))).unwrap(),
                    "text metrics" => {
                        let node = kernel.node(label).unwrap();
                        let (key, metric) =
                            (node.key, node.paragraph_stamp().unwrap().metric_revision());
                        assert!(kernel.invalidate_text_metrics(key, metric));
                    }
                    _ => unreachable!(),
                }
                assert_eq!(stamp(kernel), before, "{stage} is geometry only");
            });
            check(&mut engine, stage, accepted);
        }
        let before = engine.image_read(|kernel, _, _| stamp(kernel)).unwrap();
        assert_eq!(
            engine.resize_with_insets(
                viewport(),
                SafeAreaInsets {
                    top: 20.,
                    ..Default::default()
                }
            ),
            accepted
        );
        assert_eq!(
            engine.image_read(|kernel, _, _| stamp(kernel)).unwrap(),
            before
        );
        check(&mut engine, "insets only", accepted);

        let visit = engine.scene_facts().visits[1].0.to_string();
        let [first, paragraph, run, second] = [10_000, 10_001, 10_002, 10_003];
        let make = |id, node_type| Op::CreateView { id, node_type };
        let list = |id, children: Vec<_>| Op::SetChildren { id, children };
        let key = Op::SetProp {
            id: run,
            prop: PropId::NavigationKey,
            value: visit.into(),
        };
        commit(&mut engine, &mut |kernel| {
            let before = stamp(kernel);
            kernel
                .apply(
                    0,
                    100,
                    &[
                        make(first, NodeType::View),
                        Op::AttachRoot { id: first },
                        make(paragraph, NodeType::Text),
                        make(run, NodeType::Text),
                        key.clone(),
                        list(paragraph, vec![run]),
                        list(outlet, vec![home, paragraph]),
                    ],
                )
                .unwrap();
            assert_ne!(stamp(kernel), before);
            assert!(kernel.node(run).unwrap().is_inline_run());
        });
        check(&mut engine, "inline run", accepted);
        commit(&mut engine, &mut |kernel| {
            kernel
                .apply(
                    0,
                    101,
                    &[
                        Op::DestroyView { id: first },
                        make(second, NodeType::View),
                        Op::AttachRoot { id: second },
                        list(outlet, vec![home, paragraph, run]),
                    ],
                )
                .unwrap();
            assert!(!kernel.node(run).unwrap().is_inline_run());
        });
        check(&mut engine, "replace root and promote inline run", dropped);
        commit(&mut engine, &mut |kernel| {
            kernel
                .apply(
                    0,
                    102,
                    &[
                        list(paragraph, vec![run]),
                        list(outlet, vec![home, paragraph]),
                    ],
                )
                .unwrap();
        });
        check(&mut engine, "reattach inline run", accepted);
    }
}

#[test]
fn refused_resize_restores_previous_viewport_for_subsequent_publications() {
    let plan = contract::compile(
        r#"shape Window
  width: number

component App
  state count = 0
  resource viewport = exactViewport() as shape Window
  action bump
    count = count + 1
  view
    column
      button press=bump testId="bump"
        text `${count}`
      for i in range(viewport.width == 500 ? -1 : 1) key=i
        text `${viewport.width}`
"#,
    )
    .unwrap();
    let mut engine = Interim::from_plan(
        &plan.encode(),
        7,
        Box::new(Measured(Rc::default())),
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    engine.open("/").unwrap();
    let bump = find(&mut engine, "bump");
    let rev1 = engine.take_revision().unwrap().unwrap();
    assert_eq!(engine.acknowledge(ack(&rev1)), Verdict::Accepted);

    let refused = Viewport {
        width: 500.,
        ..viewport()
    };
    assert_eq!(engine.resize(refused), Verdict::AppRefused);
    assert!(engine.take_revision().unwrap().is_none());
    #[cfg(exact_native)]
    assert_eq!(
        engine.resize_with_insets(refused, SafeAreaInsets::default()),
        Verdict::AppRefused
    );
    assert_eq!(engine.post(Event::Press { node: bump }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let rev2 = engine.take_revision().unwrap().unwrap();
    assert_eq!(engine.acknowledge(ack(&rev2)), Verdict::Accepted);
    assert_eq!(engine.state(&["count".into()]).unwrap(), ["1"]);
}

#[cfg(exact_native)]
#[test]
fn projected_scroll_drops_on_unpublishable_scene_and_refused_scroll_cover() {
    use exact_scene::{Observed, Phase};

    // (1a) Unpublishable sibling drops Observed::Scroll alongside Shown and Observed::Value.
    {
        let plan = contract::compile(
            r#"routes nav
  home "/"

component App
  state broken = false
  state draft = ""
  action toggle
    broken = not broken
  action edit(v: string)
    draft = v
  view
    column navigationBack="back"
      for visit in stack(nav) key=visit.id
        column navigationKey=`${visit.id}`
          button press=toggle testId="toggle"
            text "Toggle"
          input value=draft input=edit testId="field" aria-label="Draft"
          scroll height=40 width=100 testId="feed"
            for i in range(10) key=i
              text `${i}` height=20
          if broken
            text "bad" role="doc-abstract"
"#,
        )
        .unwrap();
        let mut engine = Interim::from_plan(
            &plan.encode(),
            7,
            Box::new(Measured(Rc::default())),
            viewport(),
            exact_engine_interim::Links::ALL,
        )
        .unwrap();
        engine.open("/").unwrap();
        let toggle = find(&mut engine, "toggle");
        let field = find(&mut engine, "field");
        let feed = find(&mut engine, "feed");
        let rev1 = engine.take_revision().unwrap().unwrap();
        assert_eq!(engine.acknowledge(ack(&rev1)), Verdict::Accepted);
        assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);

        let mut scroll_record = Observation::new(
            rev1.header.session,
            rev1.header.revision,
            rev1.header.generation,
            feed,
            scene_generation(&rev1, feed),
            1,
            Observed::Scroll as u32,
            Phase::Changed as u32,
        );
        scroll_record.value_count = 2;
        let obs_scroll = Event::Observed {
            record: scroll_record,
            value: b"10".to_vec(),
        };
        assert_eq!(engine.post(obs_scroll.clone()), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Dropped);
        assert_eq!(engine.post(held_press(&rev1, toggle)), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Dropped);
        assert_eq!(engine.post(held_edit(&rev1, field)), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Dropped);

        assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(engine.post(obs_scroll), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    }

    // (1b) CommitRefused scrollIntoView covering a scroller drops both posted and observed scroll on the first call.
    for observed_first in [false, true] {
        let plan = contract::compile(
            r#"routes nav
  home "/"

component App
  state bar = "none"
  state divisor = 1
  action seek
    bar = "auto"
    divisor = 0
    scrollIntoView("feed", 80)
  view
    column navigationBack="back"
      for visit in stack(nav) key=visit.id
        column navigationKey=`${visit.id}` navigationBar=bar
          header
            h1 "Title"
            scroll height=40 width=100 testId="covered"
              for row in range(6) key=row
                text `${row}` height=20
          button press=seek testId="seek"
            text "Seek"
          list id="feed" virtualized=true height=60 estimated-item-height=20
            for j in range(100) key=j
              column
                text `${j}`
                for probe in range(1 / (j == 80 ? divisor : 1)) key=probe
                  text "probe"
"#,
        )
        .unwrap();
        let mut engine = Interim::from_plan(
            &plan.encode(),
            7,
            Box::new(Measured(Rc::default())),
            viewport(),
            exact_engine_interim::Links::ALL,
        )
        .unwrap();
        engine.open("/").unwrap();
        let seek = find(&mut engine, "seek");
        let covered = find(&mut engine, "covered");
        let rev1 = engine.take_revision().unwrap().unwrap();
        assert_eq!(engine.acknowledge(ack(&rev1)), Verdict::Accepted);
        assert_eq!(engine.post(Event::Press { node: seek }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::CommitRefused);
        let mut walk = exact_scene::Producer::new(7, 1).unwrap();
        walk.walked(engine.walk().unwrap().unwrap()).unwrap();
        assert!(walk.snapshot().inert(covered));
        let event = if observed_first {
            let mut record = Observation::new(
                rev1.header.session,
                rev1.header.revision,
                rev1.header.generation,
                covered,
                scene_generation(&rev1, covered),
                1,
                Observed::Scroll as u32,
                Phase::Changed as u32,
            );
            record.value_count = 2;
            Event::Observed {
                record,
                value: b"10".to_vec(),
            }
        } else {
            Event::Scroll {
                node: covered,
                motion: ScrollMotion::Offset(10.),
                position: None,
            }
        };
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(
            engine.run(),
            Verdict::Dropped,
            "observed_first={observed_first}"
        );
    }

    // (2) Router supplying only mounted_scroll_bindings still admits Observed::Value in an active modal sheet.
    {
        fn scroll_only_router(
            selection: &exact_engine_interim::RouterSelection,
        ) -> exact_engine_interim::SelectedRouter {
            let mut router = exact_engine_interim::checked_router(selection);
            router.input_bindings = None;
            router
        }
        let plan = contract::compile(
            r#"routes nav
  home "/"
    modal "/modal"

component App
  state draft = ""
  action openModal
    nav = push(nav, path("modal"))
  action edit(v: string)
    draft = v
  view
    column navigationBack="back" inert=true
      for visit in stack(nav) key=visit.id
        if visit.name == "home"
          column navigationKey=`${visit.id}`
            button press=openModal testId="open"
              text "Open"
            scroll height=40 width=100
              text "Row"
        if visit.name == "modal"
          column navigationKey=`${visit.id}` navigationPresentation="modal"
            input value=draft input=edit testId="field" aria-label="Draft"
"#,
        )
        .unwrap();
        let links = exact_engine_interim::Links {
            router: Some(scroll_only_router),
            ..exact_engine_interim::Links::ALL
        };
        let mut engine = Interim::from_plan(
            &plan.encode(),
            7,
            Box::new(Measured(Rc::default())),
            viewport(),
            links,
        )
        .unwrap();
        engine.open("/modal").unwrap();
        let field = find(&mut engine, "field");
        let rev1 = engine.take_revision().unwrap().unwrap();
        assert_eq!(engine.acknowledge(ack(&rev1)), Verdict::Accepted);
        let mut walk = exact_scene::Producer::new(7, 1).unwrap();
        walk.walked(engine.walk().unwrap().unwrap()).unwrap();
        assert!(!walk.snapshot().inert(field));
        assert_eq!(engine.post(held_edit(&rev1, field)), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    }
}
