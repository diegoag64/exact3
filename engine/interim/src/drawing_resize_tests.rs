use super::*;

#[test]
fn refused_drawing_resize_restores_previous_viewport() {
    let source = r#"shape Window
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
      canvas surface=rectangle() width=20 height=10
      for i in range(viewport.width == 500 ? -1 : 1) key=i
        text `${viewport.width}`
"#;
    let plan = contract::compile(source).unwrap().encode();
    let core =
        Calling::<Declared>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 1.).unwrap();
    engine.open("/").unwrap();
    let frame1 = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&frame1.acknowledgement),
        Verdict::Accepted
    );
    assert_eq!(
        engine.resize(Viewport {
            width: 500.,
            ..DEFAULT_VIEWPORT
        }),
        Verdict::AppRefused
    );
    assert!(engine.take_canvas_revision().unwrap().is_none());
    let Answered::Node(Some(bump)) = engine
        .sync(Question::Find {
            test_id: "bump".into(),
        })
        .unwrap()
    else {
        panic!("bump button");
    };
    assert_eq!(engine.post(Event::Press { node: bump }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(engine.take_canvas_revision().unwrap().is_some());
}
