use super::*;

struct Measure;
impl Platform for Measure {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: size,
            height: size,
            baseline: size,
        }
    }
}

#[test]
fn removed_scrollers_leave_no_retained_offset() {
    let plan = contract::compile(
        "component App
  state shown = true
  state count = 1
  action toggle
    shown = not shown
  action abort
    shown = not shown
    count = count / (count - count)
  view
    column
      button press=toggle testId=\"toggle\"
        text \"Toggle\"
      button press=abort testId=\"abort\"
        text \"Abort\"
      if shown
        scroll height=100 width=100
          view height=400
      scroll height=100 width=100
        view height=400
",
    )
    .unwrap()
    .encode();
    let mut engine =
        Interim::from_plan(&plan, 1, Box::new(Measure), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    engine.open("/").unwrap();
    let Ok(Answered::Node(Some(toggle))) = engine.sync(Question::Find {
        test_id: "toggle".into(),
    }) else {
        panic!("the fixture has a toggle button");
    };
    let Ok(Answered::Node(Some(abort))) = engine.sync(Question::Find {
        test_id: "abort".into(),
    }) else {
        panic!("the fixture has an abort button");
    };
    let mut scrollers = Vec::new();
    let mut offsets = Vec::new();
    for _ in 0..24 {
        let [scroller, keeper] = engine.scrollable().try_into().expect("two scrollers");
        assert!(!scrollers.contains(&scroller));
        scrollers.push(scroller);
        assert_eq!(
            engine.scroll_turn(scroller, ScrollMotion::Offset(20.)),
            Verdict::Accepted
        );
        assert_eq!(engine.scroll_offset(scroller), 20.);
        let before = offset_count(&engine);
        assert_eq!(
            engine.scroll_turn(scroller, ScrollMotion::Offset(f64::NAN)),
            Verdict::AppRefused
        );
        assert_eq!(offset_count(&engine), before);
        assert_eq!(engine.scroll_offset(scroller), 20.);
        assert_eq!(engine.post(Event::Press { node: abort }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::CommitRefused);
        assert_eq!(engine.scrollable(), [scroller, keeper]);
        assert_eq!(offset_count(&engine), before);
        assert_eq!(engine.scroll_offset(scroller), 20.);
        assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(engine.scrollable(), [keeper]);
        assert_eq!(
            engine.scroll_turn(keeper, ScrollMotion::Offset(30.)),
            Verdict::Accepted
        );
        assert_eq!(engine.scroll_offset(keeper), 30.);
        offsets.push(offset_count(&engine));
        assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    println!(
        "retained offsets after 3 and 24 cycles: {}, {}",
        offsets[2], offsets[23]
    );
    assert_eq!(offsets, [1; 24], "only mounted scrollers retain an offset");
}

fn offset_count(engine: &Interim) -> usize {
    offsets(engine).offsets.len()
}

fn offsets(engine: &Interim) -> &ScrollReports {
    #[cfg(exact_native)]
    return engine.at.scrolls.as_deref().unwrap();
    #[cfg(not(exact_native))]
    &engine.at.scrolls
}

#[test]
fn live_scrollers_cost_no_retirement_visits_without_destruction() {
    for scrollers in [1, 8] {
        retirement_work(scrollers, false);
    }
}

#[test]
#[should_panic(expected = "a report without destruction visits no retained offsets")]
fn scanning_live_offsets_fails_the_retirement_budget() {
    retirement_work(8, true);
}

fn retirement_work(scrollers: usize, seed: bool) {
    use std::time::Instant;

    let mut source = String::from(
        "component App
  view
    column
      list virtualized=true height=160 width=320 estimated-item-height=40 testId=\"list\"
        for i in range(2000) key=i
          view height=40
",
    );
    for _ in 1..scrollers {
        source.push_str("      scroll height=100 width=100\n        view height=400\n");
    }
    let plan = contract::compile(&source).unwrap().encode();
    let mut engine =
        Interim::from_plan(&plan, 1, Box::new(Measure), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    engine.open("/").unwrap();
    let Ok(Answered::Node(Some(list))) = engine.sync(Question::Find {
        test_id: "list".into(),
    }) else {
        panic!("the fixture has a list");
    };
    engine.runner.as_mut().unwrap().set_row_reuse(true);
    let window = |e: &Interim| {
        e.runner
            .as_ref()
            .unwrap()
            .collection(list)
            .unwrap()
            .rows
            .into_iter()
            .map(|row| row.index)
            .collect::<Vec<_>>()
    };
    let epoch = |e: &Interim| e.image_read(|kernel, _, _| kernel.epoch()).unwrap();
    for node in engine.scrollable() {
        assert_eq!(
            engine.scroll_turn(node, ScrollMotion::Offset(0.)),
            Verdict::Accepted
        );
    }
    assert_eq!(offset_count(&engine), scrollers);
    #[cfg(exact_native)]
    let state = engine.at.scrolls.as_deref_mut().unwrap();
    #[cfg(not(exact_native))]
    let state = &mut engine.at.scrolls;
    state.force_retirement = seed;

    for moving in [false, true] {
        let start = Instant::now();
        let mut without_destruction = 0;
        let mut with_destruction = 0;
        let mut visits_total = 0;
        for step in 0..100 {
            let before = window(&engine);
            let cursor = epoch(&engine);
            let visits = offsets(&engine).retirement_visits;
            let offset = if moving {
                f64::from(step + 1) * 800.
            } else {
                0.
            };
            assert_eq!(
                engine.scroll_turn(list, ScrollMotion::Offset(offset)),
                Verdict::Accepted
            );
            if moving {
                assert_ne!(window(&engine), before, "the window moves on every report");
            } else {
                assert_eq!(window(&engine), before);
            }
            let destroyed = engine
                .image_read(|kernel, _, _| {
                    kernel
                        .receipts_since(cursor)
                        .unwrap()
                        .any(|receipt| !receipt.destroyed.is_empty())
                })
                .unwrap();
            let visited = offsets(&engine).retirement_visits - visits;
            visits_total += visited;
            if destroyed {
                with_destruction += 1;
                assert_eq!(visited, scrollers, "one retirement scan per report");
            } else {
                without_destruction += 1;
                assert_eq!(
                    visited, 0,
                    "a report without destruction visits no retained offsets"
                );
            }
        }
        assert!(
            without_destruction > 0,
            "the fixture must exercise commits without destruction"
        );
        println!(
            "{scrollers} scrollers, moving={moving}: {without_destruction} without destruction, {with_destruction} with destruction, {visits_total} visits in {} µs",
            start.elapsed().as_micros()
        );
    }
}
