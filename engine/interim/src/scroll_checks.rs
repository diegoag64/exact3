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

#[test]
fn inert_scroll_input_leaves_the_offset_and_the_apps_scroll_command_intact() {
    let plan = contract::compile(
        r#"component App
  state blocked = false
  action block
    blocked = true
  action seek
    scrollIntoView("feed", 80)
  view
    column
      button "Block" press=block testId="block"
      button "Seek" press=seek testId="seek"
      column inert=blocked
        list id="feed" testId="feed" virtualized=true height=60 estimated-item-height=20
          for row in range(100) key=row
            text `${row}` testId=`row-${row}`
"#,
    )
    .unwrap()
    .encode();
    let mut engine =
        Interim::from_plan(&plan, 7, Box::new(Measure), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    engine.open("/").unwrap();
    let find = |engine: &mut Interim, test_id: &str| {
        let Ok(Answered::Node(node)) = engine.sync(Question::Find {
            test_id: test_id.into(),
        }) else {
            panic!("find must answer with a node");
        };
        node
    };
    let feed = find(&mut engine, "feed").unwrap();
    let block = find(&mut engine, "block").unwrap();
    let seek = find(&mut engine, "seek").unwrap();
    let held = engine.take_revision().unwrap().unwrap();
    let generation = held
        .nodes
        .iter()
        .find(|n| n.node == feed)
        .unwrap()
        .generation;
    let send = |engine: &mut Interim, event| {
        assert_eq!(engine.post(event), Verdict::Queued);
        engine.run()
    };
    assert_eq!(
        engine.scroll_turn(feed, ScrollMotion::Offset(10.)),
        Verdict::Accepted
    );
    assert_eq!(engine.scroll_offset(feed), 10.);
    assert_eq!(
        send(&mut engine, Event::Press { node: block }),
        Verdict::Accepted
    );
    let value = b"50".to_vec();
    let observation = Observation {
        value_count: value.len() as u32,
        ..Observation::new(
            7,
            held.header.revision,
            held.header.generation,
            feed,
            generation,
            1,
            exact_scene::Observed::Scroll as u32,
            exact_scene::Phase::Changed as u32,
        )
    };
    assert_eq!(
        send(
            &mut engine,
            Event::Observed {
                record: observation,
                value
            }
        ),
        Verdict::Dropped
    );
    assert_eq!(engine.scroll_offset(feed), 10.);
    assert_eq!(
        engine.scroll_turn(feed, ScrollMotion::Offset(50.)),
        Verdict::Dropped
    );
    assert_eq!(engine.scroll_offset(feed), 10.);
    assert!(find(&mut engine, "row-80").is_none());
    assert_eq!(
        send(&mut engine, Event::Press { node: seek }),
        Verdict::Accepted
    );
    assert!(
        find(&mut engine, "row-80").is_some(),
        "app command reveals the requested row"
    );
}

#[test]
fn first_posted_scroll_survives_a_scene_refusal() {
    first_posted_scroll(true, false);
}

#[test]
fn first_posted_scroll_does_not_publish_the_scene() {
    first_posted_scroll(false, false);
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
#[should_panic(expected = "posting tries no scene publication")]
fn a_first_scroll_publisher_fails_the_work_bound() {
    first_posted_scroll(false, true);
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
#[should_panic(expected = "the mounted scroller moves before first publication")]
fn a_first_scroll_publisher_drops_the_offset_on_an_unrelated_refusal() {
    first_posted_scroll(true, true);
}

fn first_posted_scroll(refused_sibling: bool, _seed: bool) {
    for rows in [8, 512] {
        let sibling = if refused_sibling {
            "      column popover=\"auto\"\n"
        } else {
            ""
        };
        let source = format!(
            r#"routes nav
  home "/"
component App
  view
    column
      scroll height=30 width=100 testId="feed"
        for row in range({rows}) key=row
          view height=20
{sibling}"#
        );
        let plan = contract::compile(&source).unwrap().encode();
        let mut engine =
            Interim::from_plan(&plan, 7, Box::new(Measure), DEFAULT_VIEWPORT, Links::ALL).unwrap();
        engine.open("/").unwrap();
        let [feed] = engine.scrollable().try_into().expect("one scroller");
        #[cfg(all(exact_native, debug_assertions))]
        if _seed {
            engine.seed_input_admission(Facts::PUBLISH_BEFORE_SCROLL);
        }
        #[cfg(debug_assertions)]
        let _ = engine.take_scroll_work();
        #[cfg(all(exact_native, debug_assertions))]
        let before = engine.scene.input_work();
        #[cfg(debug_assertions)]
        let start = std::time::Instant::now();
        assert_eq!(
            engine.scroll_turn(feed, ScrollMotion::Offset(10.)),
            Verdict::Accepted,
            "the mounted scroller moves before first publication, sibling={refused_sibling}"
        );
        assert_eq!(engine.scroll_offset(feed), 10.);
        #[cfg(all(exact_native, debug_assertions))]
        assert_eq!(
            engine.scene.input_work(),
            before,
            "posting tries no scene publication"
        );
        #[cfg(debug_assertions)]
        {
            let work = engine.take_scroll_work();
            eprintln!(
                "{rows} rows, refused sibling {refused_sibling}: {work:?} scroll work in {:?}",
                start.elapsed()
            );
            #[cfg(exact_native)]
            assert_eq!(work, [2, 2, 1, 0, 1]);
        }
        #[cfg(exact_native)]
        assert_eq!(engine.take_revision().is_err(), refused_sibling);
    }
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn input_property_reads_follow_committed_changes() {
    property_reads_follow_commits(false);
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
#[should_panic(expected = "one read per changed kernel epoch")]
fn rereading_the_property_count_at_publication_fails_the_work_bound() {
    property_reads_follow_commits(true);
}

#[cfg(all(exact_native, debug_assertions))]
fn property_reads_follow_commits(seed: bool) {
    use exact_scene::{NativeEvent, Observed, Phase, Target};

    for rows in [8, 512] {
        let plan = contract::compile(&format!(
            r#"component App
  state mark = false
  action toggle
    mark = not mark
  action quiet
    mark = mark
  view
    column
      button "Toggle" press=toggle testId="toggle" aria-pressed=mark
      button "Quiet" press=quiet testId="quiet"
      input aria-label="Draft"
      scroll height=30 width=100
        for row in range({rows}) key=row
          view height=20
"#
        ))
        .unwrap()
        .encode();
        let start = std::time::Instant::now();
        let mut engine =
            Interim::from_plan(&plan, 7, Box::new(Measure), DEFAULT_VIEWPORT, Links::CORE).unwrap();
        engine.open("/").unwrap();
        engine.layout().unwrap();
        if seed {
            engine.seed_input_admission(Facts::REREAD_AUTHORED_INERT);
        }
        let [scroll] = engine.scrollable().try_into().unwrap();
        let find = |engine: &mut Interim, test_id: &str| {
            let Answered::Node(Some(node)) = engine
                .sync(Question::Find {
                    test_id: test_id.into(),
                })
                .unwrap()
            else {
                panic!("{test_id} must be mounted");
            };
            node
        };
        let toggle = find(&mut engine, "toggle");
        let quiet = find(&mut engine, "quiet");
        let mut reads = vec![engine.scene.input_authored_reads()];
        let held = engine.take_revision().unwrap().unwrap();
        let target = |revision: &exact_scene::Revision, node| {
            let generation = revision
                .nodes
                .iter()
                .find(|item| item.node == node)
                .unwrap()
                .generation;
            Target::new(revision.header.revision, node, generation)
        };
        let scroll = target(&held, scroll);
        reads.push(engine.scene.input_authored_reads());
        let mut record = Observation::new(
            7,
            scroll.revision,
            1,
            scroll.node,
            scroll.generation,
            1,
            Observed::Scroll as u32,
            Phase::Changed as u32,
        );
        record.value_count = 2;
        let mut run = |engine: &mut Interim, event| {
            assert_eq!(engine.post(event), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            reads.push(engine.scene.input_authored_reads());
        };
        run(
            &mut engine,
            Event::Observed {
                record,
                value: b"10".to_vec(),
            },
        );
        for node in [quiet, toggle] {
            run(
                &mut engine,
                Event::Native {
                    target: target(&held, node),
                    kind: NativeEvent::Activate,
                    request: 1,
                    value: String::new(),
                },
            );
        }
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(7, held.header.revision, 1)),
            Verdict::Accepted
        );
        let cause = Cause::Event(Event::Press { node: toggle });
        assert_eq!(
            engine.image_turn(cause, |kernel| {
                kernel
                    .apply(
                        0,
                        kernel.epoch() + 1,
                        &[exact_kernel::Op::SetProp {
                            id: quiet,
                            prop: exact_kernel::PropId::AccessibilityLabel,
                            value: "Changed".into(),
                        }],
                    )
                    .unwrap();
                Verdict::Accepted
            }),
            Verdict::Accepted
        );
        reads.push(engine.scene.input_authored_reads());
        engine.take_revision().unwrap().unwrap();
        reads.push(engine.scene.input_authored_reads());
        eprintln!(
            "{rows} rows: property reads {reads:?} in {:?}",
            start.elapsed()
        );
        assert_eq!(
            reads,
            [2, 2, 2, 2, 3, 4, 4],
            "one read per changed kernel epoch"
        );
    }
}
