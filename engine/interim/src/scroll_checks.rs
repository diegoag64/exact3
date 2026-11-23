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
#[ignore = "awaits offset removal when a committed turn unmounts a scroller"]
fn removed_scrollers_leave_no_retained_offset() {
    let plan = contract::compile(
        "component App
  state shown = true
  action toggle
    shown = not shown
  view
    column
      button press=toggle testId=\"toggle\"
        text \"Toggle\"
      if shown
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
    let mut scrollers = Vec::new();
    let mut offsets = Vec::new();
    for _ in 0..3 {
        let [scroller] = engine.scrollable().try_into().expect("one scroller");
        assert!(!scrollers.contains(&scroller));
        scrollers.push(scroller);
        assert_eq!(
            engine.scroll_turn(scroller, ScrollMotion::Offset(20.)),
            Verdict::Accepted
        );
        assert_eq!(engine.scroll_offset(scroller), 20.);
        assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert!(engine.scrollable().is_empty());
        #[cfg(exact_native)]
        offsets.push(
            engine
                .at
                .scrolls
                .as_ref()
                .map_or(0, |state| state.offsets.len()),
        );
        #[cfg(not(exact_native))]
        offsets.push(engine.at.scrolls.len());
        assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    assert_eq!(offsets, [0; 3], "only mounted scrollers retain an offset");
}
