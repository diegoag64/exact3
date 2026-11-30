use super::*;

#[test]
fn captured_native_targets_use_the_drawing_publication_revision() {
    let plan = contract::compile(
        "component App\n  state count = 0\n  action add\n    count = count + 1\n  view\n    column\n      button press=add testId=\"add\"\n        text `${count}`\n      canvas surface=rectangle() width=20 height=10\n",
    )
    .unwrap()
    .encode();
    let core = Calling::<CapturedInputs<false, true>>::new(
        &plan,
        7,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 1.).unwrap();
    engine.open("/").unwrap();
    let first = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&first.acknowledgement),
        Verdict::Accepted
    );
    let draw = engine.take_draws().unwrap().pop().unwrap();
    assert_eq!(
        engine.deliver(
            &draw.capability,
            Reply::Drawn(Ok(DrawList {
                lists: vec![],
                wants_frame: false
            }))
        ),
        Verdict::Accepted
    );
    let painted = engine.take_canvas_revision().unwrap().unwrap();
    assert!(
        painted.scene.nodes.is_empty(),
        "the drawing-only delta leaves the core revision alone"
    );
    assert_eq!(
        engine.acknowledge_canvas(&painted.acknowledgement),
        Verdict::Accepted
    );
    let stamp = engine.shown.unwrap();
    assert_ne!(stamp.outer, stamp.inner);
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "add".into(),
        })
        .unwrap()
    else {
        panic!("missing button");
    };
    let generation = first
        .scene
        .nodes
        .iter()
        .find(|n| n.node == node)
        .unwrap()
        .generation;
    let identity = engine.shown_identity();
    let before = engine.turns(0).len();
    for (revision, inner_event_revision, expected) in [
        (stamp.inner, stamp.inner, Verdict::Dropped),
        (stamp.outer, stamp.inner, Verdict::Dropped),
        (stamp.outer, stamp.outer, Verdict::Accepted),
    ] {
        assert_eq!(
            engine.post_shown(
                identity,
                revision,
                generation,
                Event::Native {
                    target: exact_scene::Target::new(inner_event_revision, node, generation),
                    kind: exact_scene::NativeEvent::Activate,
                    request: 37,
                    value: String::new(),
                }
            ),
            Verdict::Queued
        );
        assert_eq!(engine.run(), expected);
        let accepted = expected == Verdict::Accepted;
        assert_eq!(engine.turns(0).len(), before + usize::from(accepted));
        assert_eq!(
            engine.native_decision().request,
            if accepted { 37 } else { 0 }
        );
    }
    let next = engine.take_canvas_revision().unwrap().unwrap();
    assert!(engine.flight.unwrap().stamp.inner > stamp.inner);
    for input in [
        Event::Press { node },
        Event::Native {
            target: exact_scene::Target::new(stamp.outer, node, generation),
            kind: exact_scene::NativeEvent::Activate,
            request: 38,
            value: String::new(),
        },
    ] {
        assert_eq!(
            engine.post_shown(identity, stamp.outer, generation, input),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    assert_eq!(engine.native_decision().request, 38);
    assert_eq!(engine.core.state(&["count".into()]).unwrap(), ["3"]);
    assert_eq!(
        engine.acknowledge_canvas(&next.acknowledgement),
        Verdict::Accepted
    );
}

fn native_callbacks_at_the_mounted_flight(
    seed: crate::native_tests::Seed,
) -> Vec<(exact_scene::NativeEvent, bool, Verdict)> {
    use exact_scene::{NativeEvent, Target};
    let plan = contract::compile(
        r#"component App
  state count = 0
  action add
    count = count + 1
  view
    column
      button press=add testId="add"
        text `${count}`
      input focus=add blur=add aria-label="Field" testId="field"
      canvas surface=rectangle() width=20 height=10
"#,
    )
    .unwrap()
    .encode();
    let kinds = [
        (NativeEvent::Activate, "add"),
        #[cfg(exact_canvas_field_events)]
        (NativeEvent::Focus, "field"),
        #[cfg(exact_canvas_field_events)]
        (NativeEvent::Blur, "field"),
    ];
    let mut failures = Vec::new();
    for (kind, id) in kinds {
        for captured in [false, true] {
            let core = Calling::<CapturedInputs<false, true>>::new(
                &plan,
                7,
                Box::new(Fixed),
                DEFAULT_VIEWPORT,
                Links::ALL,
            )
            .unwrap();
            let mut engine =
                Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 1.).unwrap();
            engine.open("/").unwrap();
            let first = engine.take_canvas_revision().unwrap().unwrap();
            assert_eq!(
                engine.acknowledge_canvas(&first.acknowledgement),
                Verdict::Accepted
            );
            let Answered::Node(Some(node)) =
                engine.sync(Question::Find { test_id: id.into() }).unwrap()
            else {
                panic!("missing {id}");
            };
            let generation = first
                .scene
                .nodes
                .iter()
                .find(|n| n.node == node)
                .unwrap()
                .generation;
            let identity = captured.then(|| engine.shown_identity());
            if captured {
                engine.core.seed_native(seed);
            }
            let draw = engine.take_draws().unwrap().pop().unwrap();
            assert_eq!(
                engine.deliver(
                    &draw.capability,
                    Reply::Drawn(Ok(DrawList {
                        lists: vec![],
                        wants_frame: false,
                    }))
                ),
                Verdict::Accepted
            );
            let next = engine.take_canvas_revision().unwrap().unwrap();
            let flight = engine.flight.unwrap().stamp;
            let shown = engine.shown.unwrap();
            assert!(next.scene.nodes.is_empty());
            assert!(flight.outer > shown.outer);
            assert_eq!(flight.inner, shown.inner);
            let post = |engine: &mut Drawing<CapturedInputs<false, true>>, revision, request| {
                let event = Event::Native {
                    target: Target::new(revision, node, generation),
                    kind,
                    request,
                    value: String::new(),
                };
                if let Some(identity) = identity {
                    engine.post_shown(identity, revision, generation, event)
                } else {
                    engine.post(event)
                }
            };
            let before = engine.turns(0);
            assert_eq!(post(&mut engine, shown.outer, 1), Verdict::Queued);
            let verdict = engine.run();
            let count = engine.core.state(&["count".into()]).unwrap();
            println!("{kind:?} captured={captured}: {verdict:?}, {count:?}");
            let expected = if !captured && kind == NativeEvent::Activate {
                Verdict::Accepted
            } else {
                Verdict::Dropped
            };
            if verdict != expected {
                failures.push((kind, captured, verdict));
                continue;
            }
            if captured {
                assert_eq!(engine.turns(0), before);
                assert_eq!(engine.native_decision().request, 0);
                assert_eq!(count, ["0"]);
                assert_eq!(post(&mut engine, flight.outer, 2), Verdict::Queued);
                let current = engine.run();
                if current != Verdict::Accepted {
                    failures.push((kind, captured, current));
                    continue;
                }
                assert_eq!(engine.core.state(&["count".into()]).unwrap(), ["1"]);
            }
            assert_eq!(
                engine.acknowledge_canvas(&next.acknowledgement),
                Verdict::Accepted
            );
        }
    }
    failures
}

#[test]
fn native_callbacks_respect_the_mounted_drawing_only_flight() {
    assert_eq!(
        native_callbacks_at_the_mounted_flight(crate::native_tests::Seed::None),
        []
    );
}

#[test]
fn seeded_native_callbacks_cannot_alias_the_mounted_flight() {
    use exact_scene::NativeEvent;
    assert_eq!(
        native_callbacks_at_the_mounted_flight(crate::native_tests::Seed::Mount),
        [
            (NativeEvent::Activate, true, Verdict::Accepted),
            #[cfg(exact_canvas_field_events)]
            (NativeEvent::Focus, true, Verdict::Accepted),
            #[cfg(exact_canvas_field_events)]
            (NativeEvent::Blur, true, Verdict::Accepted),
        ],
    );
}

#[test]
fn suspension_allows_native_canvas_dialog_acknowledgements() {
    check_suspended_canvas_receipts(|engine, receipt| {
        engine
            .acknowledge_canvas_dialogs(receipt)
            .map_or_else(|verdict| verdict, |_| Verdict::Accepted)
    });
}

#[test]
fn inset_resize_invalidates_layout_and_schedules_canvas_redraw() {
    let source = r#"component App
  view
    column padding-top="env(safe-area-inset-top)" width="100%" height="100%"
      canvas surface=rectangle() width="100%" height="100%"
"#;
    let plan = contract::compile(source).unwrap().encode();
    let core =
        Calling::<Declared>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 1.).unwrap();
    engine.open("/").unwrap();

    let [initial] = engine
        .take_draws()
        .unwrap()
        .try_into()
        .expect("initial mount draw");
    let frame1 = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&frame1.acknowledgement),
        Verdict::Accepted
    );

    let next_viewport = Viewport {
        width: 500.,
        height: 600.,
        font: 17.,
    };
    let next_insets = SafeAreaInsets {
        top: 44.,
        ..SafeAreaInsets::default()
    };
    assert_eq!(
        engine.resize_with_insets(next_viewport, next_insets),
        Verdict::Accepted
    );

    // (a) Parked pre-resize draw reply is stale against the resized/re-inset layout.
    assert_eq!(
        engine.deliver(
            &initial.capability,
            Reply::Drawn(Ok(DrawList {
                lists: vec![vec![]],
                wants_frame: false,
            }))
        ),
        Verdict::StaleGeneration
    );

    // (b) take_draws schedules a Geometry redraw with the updated box.
    let [resized_draw] = engine
        .take_draws()
        .unwrap()
        .try_into()
        .expect("geometry redraw after resize_with_insets");
    assert_eq!(resized_draw.cause, DrawCause::Geometry);
    assert_eq!(resized_draw.content.width, 500.);
    assert_eq!(resized_draw.content.height, 600.);

    // (c) Retirement and cleared reset drawing accompany the resized publication.
    let retirements = engine.take_draw_retirements();
    assert_eq!(retirements, [initial.recorder]);
    let frame2 = engine.take_canvas_revision().unwrap().unwrap();
    let canvas_node = frame2
        .scene
        .nodes
        .iter()
        .find(|n| n.node == resized_draw.identity.node)
        .unwrap();
    assert_eq!(
        (canvas_node.y, canvas_node.width, canvas_node.height),
        (44., 500., 600.)
    );
    assert_eq!(frame2.drawings.len(), 1);
    assert!(frame2.drawings[0].reset);
    assert_eq!(
        engine.acknowledge_canvas(&frame2.acknowledgement),
        Verdict::Accepted
    );

    // (d) resize_with_insets wakes take_canvas_revision after a refused whole revision.
    let core =
        Calling::<Declared>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    let mut refused_engine =
        Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 1.).unwrap();
    refused_engine.open("/").unwrap();
    let whole = refused_engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(whole.scene.header.whole, 1);
    assert_eq!(
        refused_engine.refuse_canvas(&whole.acknowledgement),
        Verdict::Accepted
    );
    assert!(refused_engine.take_canvas_revision().unwrap().is_none());
    assert_eq!(
        refused_engine.resize_with_insets(next_viewport, next_insets),
        Verdict::Accepted
    );
    assert!(
        refused_engine.take_canvas_revision().unwrap().is_some(),
        "resize_with_insets must wake publication after whole-revision refusal"
    );
}

#[test]
fn alertdialog_popover_in_drawing_matches_interim_host_block_and_skips_plain_buttons() {
    let alert_source = r#"component App
  action show
    showModal("alert")
  view
    column
      button press=show testId="open"
        text "Open"
      canvas surface=rectangle() width=20 height=10
      column id="alert" role="alertdialog" popover="manual" left=16 right=16 testId="alert"
        h2 "Confirm"
        text "Continue?"
        button popovertarget="alert" popovertargetaction="hide"
          text "OK"
"#;
    let plan = contract::compile(alert_source).unwrap().encode();
    let mut interim =
        Interim::from_plan(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    interim.select_dialog_commands().unwrap();
    interim.open("/").unwrap();
    let Answered::Node(Some(interim_alert)) = interim
        .sync(Question::Find {
            test_id: "alert".into(),
        })
        .unwrap()
    else {
        panic!("interim alert");
    };
    let interim_rev = interim.take_revision().unwrap().unwrap();
    let interim_box = interim_rev
        .nodes
        .iter()
        .find(|n| n.node == interim_alert)
        .unwrap();

    let mut core =
        Calling::<Declared>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    core.select_dialog_commands().unwrap();
    let mut drawing =
        Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 1.).unwrap();
    drawing.open("/").unwrap();
    let Answered::Node(Some(drawing_alert)) = drawing
        .sync(Question::Find {
            test_id: "alert".into(),
        })
        .unwrap()
    else {
        panic!("drawing alert");
    };
    let drawing_rev = drawing.take_canvas_revision().unwrap().unwrap();
    let drawing_box = drawing_rev
        .scene
        .nodes
        .iter()
        .find(|n| n.node == drawing_alert)
        .unwrap();
    assert_eq!(
        (
            drawing_box.x,
            drawing_box.y,
            drawing_box.width,
            drawing_box.height
        ),
        (
            interim_box.x,
            interim_box.y,
            interim_box.width,
            interim_box.height
        ),
        "alertdialog popover frame must match Interim"
    );
    assert_eq!(drawing_box.x, 16.);
    assert_eq!(drawing_box.width, 358.);

    // A button-only canvas plan without popovers keeps native_blocks disabled (zero native layout visits).
    let plain_source = r#"component App
  state count = 0
  action bump
    count = count + 1
  view
    column
      button press=bump
        text `${count}`
      canvas surface=rectangle() width=20 height=10
"#;
    let plain_plan = contract::compile(plain_source).unwrap().encode();
    let plain_core = Calling::<Declared>::new(
        &plain_plan,
        7,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    let mut plain = Drawing::new(
        plain_core,
        DrawSession::new(7).advance(),
        &["rectangle"],
        1.,
    )
    .unwrap();
    plain.open("/").unwrap();
    let _ = plain.take_canvas_revision().unwrap().unwrap();
    #[cfg(debug_assertions)]
    assert_eq!(plain.draw_visits()[3], 0);
}
