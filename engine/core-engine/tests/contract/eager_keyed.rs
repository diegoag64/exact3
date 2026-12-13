use super::{host, received, sample, Engine, Event, Snapshot, Verdict, VIEWPORT};

#[test]
fn zero_list_radius_tracks_paint_without_changing_scroll_extent() {
    use exact_engine_api::{Cause, ScrollMotion};
    for background in ["", r#"background-color="light-dark(#eef2f6, #224466)""#] {
        let source = format!(
            r#"component App:
  state rounded = false
  action toggle:
    rounded = !rounded
  view:
    column:
      list listStyle="none" height=48 overflow-y="auto" {background} border-radius=(rounded ? "8px" : "0%"):
        for i in range(4) key=i:
          view height=24
      button "Toggle" press=toggle
"#
        );
        let plan = contract::compile(&source).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let mut check = |engine: &mut exact_core_engine::CoreEngine, width, radius| {
            let ack = received(engine, &mut scene);
            assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
            let root = scene.item(scene.tables().roots[0]).unwrap();
            let list = root.children[0];
            let frame = &scene.item(list).unwrap().node;
            assert_eq!((frame.width, frame.height), (width, 48.));
            let corners = scene.row::<exact_scene::Paint>(list).map(|(paint, _)| {
                [
                    (paint.top_left_x, paint.top_left_y),
                    (paint.top_right_x, paint.top_right_y),
                    (paint.bottom_right_x, paint.bottom_right_y),
                    (paint.bottom_left_x, paint.bottom_left_y),
                ]
            });
            let drawn = !background.is_empty() || radius != 0.;
            assert_eq!(corners, drawn.then_some([(radius, radius); 4]));
            let end = Event::Scroll {
                node: list,
                motion: ScrollMotion::End,
                position: None,
            };
            assert_eq!(engine.post(end), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            let Cause::Event(Event::Scroll {
                position: Some(pos),
                ..
            }) = engine.turns(0).last().unwrap().cause
            else {
                panic!("missing scroll position");
            };
            assert_eq!((pos.offset, pos.maximum), (48., 48.));
            root.children[1]
        };
        check(&mut engine, VIEWPORT.width, 0.);
        assert_eq!(engine.resize(sample(237.)), Verdict::Accepted);
        let node = check(&mut engine, 237., 0.);
        for radius in [8., 0.] {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            check(&mut engine, 237., radius);
        }
    }
}

#[test]
fn eager_keyed_width_preserves_the_scroll_range_after_row_changes() {
    let source = r#"component App:
  state count = 3
  action toggle:
    count = (count == 3 ? 2 : 3)
  view:
    row:
      list listStyle="none" height=40 overflow-y="auto":
        for i in range(count) key=i:
          view min-width=120 height=24
      button "Toggle" press=toggle
"#;
    check_eager_rows(source, false);
    check_eager_rows(&source.replace("height=40", "height=40 width=0"), true);
    check_eager_rows(
        &source.replace("height=24", "height=24 width=0 max-width=0"),
        false,
    );
}

fn check_eager_rows(source: &str, zero_width: bool) {
    use exact_engine_api::{Cause, ScrollMotion};
    let plan = contract::compile(source).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(sample(64.))).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut button = None;
    for (count, maximum) in [(3, 32.), (2, 8.), (3, 32.)] {
        if let Some(node) = button {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        button = Some(root.children[1]);
        let list = scene.item(root.children[0]).unwrap();
        if zero_width {
            assert_eq!(list.node.width, 0.);
        }
        assert_eq!(list.children.len(), count);
        let mut height = 0.;
        for &id in &list.children {
            let row = &scene.item(id).unwrap().node;
            assert!(row.width >= 120.);
            assert_eq!(row.height, 24.);
            assert_eq!(row.y, height);
            height += row.height;
        }
        assert_eq!(f64::from(height - list.node.height), maximum);
        let end = Event::Scroll {
            node: list.node.node,
            motion: ScrollMotion::End,
            position: None,
        };
        assert_eq!(engine.post(end), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let Cause::Event(Event::Scroll {
            position: Some(pos),
            ..
        }) = engine.turns(0).last().unwrap().cause
        else {
            panic!("missing scroll position");
        };
        assert_eq!((pos.offset, pos.maximum), (maximum, maximum));
    }
}
