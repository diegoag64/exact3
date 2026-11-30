use super::*;

#[cfg(exact_native)]
#[path = "drawing_native_tests.rs"]
mod native_callbacks;
#[path = "drawing_resize_tests.rs"]
mod resize;

#[cfg(all(exact_native, exact_canvas_field_events))]
#[test]
fn native_field_input_checks_one_target_and_publishes_each_accepted_change_once() {
    use exact_scene::{NativeEvent, Target};

    for retained in [2, 16] {
        let plan = contract::compile(&format!(
            r#"component App
  state status = "cold"
  state focused = 0
  state blurred = 0
  state visible = true
  action advance
    status = "advanced"
  action focusField
    status = "focused"
    focused = focused + 1
  action blurField
    status = "blurred"
    blurred = blurred + 1
  action retire
    visible = false
  view
    column
      button press=advance testId="advance"
        text "Advance"
      button press=retire testId="retire"
        text "Retire"
      if visible
        input focus=focusField blur=blurField aria-label="Station" testId="field"
      text status testId="status"
      canvas surface=rectangle() width=20 height=10
      for item in range({retained}) key=item
        text `${{item}}`
"#
        ))
        .unwrap()
        .encode();
        let open = || {
            let core = Calling::<CapturedInputs<false, true>>::new(
                &plan,
                7,
                Box::new(Fixed),
                DEFAULT_VIEWPORT,
                Links::ALL,
            )
            .unwrap();
            let mut canvas =
                Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 1.).unwrap();
            canvas.open("/").unwrap();
            canvas
        };
        let mut engine = open();
        let mut find = |id: &str| match engine.sync(Question::Find { test_id: id.into() }) {
            Ok(Answered::Node(Some(node))) => node,
            other => panic!("{id}: {other:?}"),
        };
        let field = find("field");
        let status = find("status");
        let advance = find("advance");
        let retire = find("retire");
        let generation = engine
            .core
            .runner
            .as_ref()
            .unwrap()
            .kernel()
            .node(field)
            .unwrap()
            .key
            .generation;
        let mut snapshot = exact_scene::Snapshot::default();
        let publish = |engine: &mut Drawing<CapturedInputs<false, true>>,
                       snapshot: &mut exact_scene::Snapshot| {
            let frame = engine.take_canvas_revision().unwrap().unwrap();
            snapshot.apply(&frame.scene).unwrap();
            assert_eq!(
                engine.acknowledge_canvas(&frame.acknowledgement),
                Verdict::Accepted
            );
            assert!(engine.take_canvas_revision().unwrap().is_none());
            frame.scene.header.revision
        };
        let mut shown = publish(&mut engine, &mut snapshot);
        let mut previous = open();
        let mut previous_scene = exact_scene::Snapshot::default();
        assert_eq!(publish(&mut previous, &mut previous_scene), shown);
        assert_eq!(
            previous_scene.item(field).unwrap().node.generation,
            generation
        );
        let previous_authority = previous.shown_identity();
        let authority = engine.shown_identity();
        let post = |engine: &mut Drawing<CapturedInputs<false, true>>,
                    authority,
                    revision,
                    generation,
                    kind| {
            engine.post_shown(
                authority,
                revision,
                generation,
                Event::Native {
                    target: Target::new(revision, field, generation),
                    kind,
                    request: 0,
                    value: String::new(),
                },
            )
        };
        let start = std::time::Instant::now();
        let before = engine.turns(0).len() as u64;
        let mut older = authority;
        older.construction.generation -= 1;
        for invalid in [previous_authority, older] {
            assert_eq!(
                post(&mut engine, invalid, shown, generation, NativeEvent::Focus),
                Verdict::StaleGeneration
            );
        }
        assert_eq!(engine.run(), Verdict::Idle);
        for (revision, generation) in [(shown + 100, generation), (shown, generation + 1)] {
            assert_eq!(
                post(
                    &mut engine,
                    authority,
                    revision,
                    generation,
                    NativeEvent::Focus
                ),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Dropped);
        }
        assert!(engine.turns(before).is_empty());
        assert_eq!(
            engine.sync(Question::Text { node: status }),
            Ok(Answered::Texts(vec!["cold".into()]))
        );
        assert!(engine.take_canvas_revision().unwrap().is_none());
        for (kind, text) in [
            (NativeEvent::Focus, "focused"),
            (NativeEvent::Blur, "blurred"),
        ] {
            assert_eq!(
                post(&mut engine, authority, shown, generation, kind),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            assert_eq!(
                engine.sync(Question::Text { node: status }),
                Ok(Answered::Texts(vec![text.into()]))
            );
            shown = publish(&mut engine, &mut snapshot);
        }
        assert_eq!(engine.turns(before).len(), 2);
        let slots = ["focused".into(), "blurred".into()];
        assert_eq!(engine.core.state(&slots).unwrap(), ["1", "1"]);

        assert_eq!(engine.post(Event::Press { node: advance }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(
            post(
                &mut engine,
                authority,
                shown,
                generation,
                NativeEvent::Focus
            ),
            Verdict::Queued
        );
        let next = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(next.scene.header.revision, shown + 1);
        snapshot.apply(&next.scene).unwrap();
        assert_eq!(snapshot.item(field).unwrap().node.generation, generation);
        assert_eq!(engine.run(), Verdict::Dropped);
        assert_eq!(
            engine.acknowledge_canvas(&next.acknowledgement),
            Verdict::Accepted
        );
        assert_eq!(
            engine.sync(Question::Text { node: status }),
            Ok(Answered::Texts(vec!["advanced".into()]))
        );
        assert!(engine.take_canvas_revision().unwrap().is_none());
        assert_eq!(engine.post(Event::Press { node: retire }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let shown = publish(&mut engine, &mut snapshot);
        assert!(snapshot.item(field).is_none());
        let before = engine.turns(0).len() as u64;
        assert_eq!(
            post(
                &mut engine,
                authority,
                shown,
                generation,
                NativeEvent::Focus
            ),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Dropped);
        assert!(engine.turns(before).is_empty());
        assert_eq!(engine.core.state(&slots).unwrap(), ["1", "1"]);
        assert!(engine.take_canvas_revision().unwrap().is_none());
        eprintln!(
            "native field, {retained} retained nodes: 2 input turns and 2 revisions in {:?}",
            start.elapsed()
        );
    }
}

struct Source<const ADVERTISE: bool>;
impl<const ADVERTISE: bool> DataSource for Source<ADVERTISE> {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }

    fn canvas_surfaces(&self) -> Vec<(String, usize)> {
        if ADVERTISE {
            vec![("rectangle".into(), 1)]
        } else {
            vec![]
        }
    }
}
impl<const ADVERTISE: bool> TicketHistory for Source<ADVERTISE> {
    fn finished_ticket(&mut self, _: Ticket, _: Verdict) {}
    fn ticket_verdict(&self, _: Ticket) -> Option<Verdict> {
        None
    }
    #[cfg(exact_app_calls)]
    fn keep_finished_tickets(&self) -> bool {
        false
    }
    #[cfg(exact_app_calls)]
    fn visit_ticket(&self) {}
}
impl<const ADVERTISE: bool> Answering for Source<ADVERTISE> {
    type Clock = ();
    const CALLS: bool = false;

    fn fresh() -> Self {
        Self
    }
    fn issued(&mut self, _: &RequestOut, _: &Capability) -> bool {
        false
    }
    fn released(&mut self) -> Vec<Call<Capability>> {
        vec![]
    }
    fn land(&mut self, _: &Plan, _: Ticket, reply: Reply) -> Result<Outcome, String> {
        http(reply)
    }
    fn wrote(_: &mut Runner<Self>, _: Verdict, _: &mut Vec<Write>) {}
}

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

fn mixed_surfaces<const ADVERTISE: bool>() {
    let source = r#"component App
  state n = 2
  action bump
    n = n + 1
  view
    column
      button press=bump testId="bump"
        text "Bump"
      canvas surface=rectangle(n) width=20 height=10
      canvas surface=gpu(n) width=20 height=10
"#;
    let plan = contract::compile(source).unwrap().encode();
    let links = Interim::required_links(&plan).unwrap();
    assert!(links.canvas.is_some());
    let calling =
        Calling::<Source<ADVERTISE>>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links)
            .unwrap();
    let mut engine =
        Drawing::new(calling, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    engine.open("/").unwrap();
    for n in [2., 3.] {
        let draws = engine.take_draws().unwrap();
        assert_eq!(
            draws.len(),
            1,
            "the adapter owns the selected drawer's only update"
        );
        assert_eq!(draws[0].surface, "rectangle");
        assert_eq!(
            Value::from_bytes(&draws[0].args).unwrap(),
            Value::list(vec![Value::Number(n)])
        );
        let runner = engine.core.runner.as_mut().unwrap();
        assert!(
            runner.canvas_views().is_empty(),
            "the linked runner has no duplicate record"
        );
        let gpu = engine.take_surface_updates();
        assert_eq!(gpu.len(), 1, "the GPU consumer retains its update");
        assert_eq!(gpu[0].name, "gpu");
        assert_eq!(gpu[0].values, [Value::Number(n)]);
        if n == 2. {
            let Answered::Node(Some(node)) = engine
                .sync(Question::Find {
                    test_id: "bump".into(),
                })
                .unwrap()
            else {
                panic!("missing bump");
            };
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
    }
}

#[test]
fn mixed_surface_mount_and_updates_with_a_core_drawer_roster() {
    mixed_surfaces::<true>();
}

#[test]
fn mixed_surface_mount_and_updates_with_an_empty_core_roster() {
    mixed_surfaces::<false>();
}

#[cfg(exact_native)]
#[test]
fn a_drawer_with_its_own_source_accepts_insets_before_the_first_frame() {
    let plan = contract::compile(concat!(
        "component App\n  view\n",
        "    column padding-top=\"env(safe-area-inset-top)\"\n",
        "      canvas surface=rectangle(2) width=20 height=10\n",
    ))
    .unwrap()
    .encode();
    let core =
        Calling::<Source<true>>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
            .unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    let insets = SafeAreaInsets {
        top: 62.,
        ..SafeAreaInsets::default()
    };
    assert_eq!(
        engine.resize_with_insets(DEFAULT_VIEWPORT, insets),
        Verdict::Accepted
    );
    engine.open("/").unwrap();
    let frame = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(frame.scene.header.whole, 1);
    let canvas = frame
        .scene
        .nodes
        .iter()
        .find(|node| node.kind == exact_scene::Kind::Canvas as u32)
        .unwrap();
    assert_eq!(canvas.y, 62.);
    assert_eq!(
        engine.acknowledge_canvas(&frame.acknowledgement),
        Verdict::Accepted
    );
    assert_eq!(
        engine.resize_with_insets(DEFAULT_VIEWPORT, insets),
        Verdict::Idle
    );
    assert!(engine.take_canvas_revision().unwrap().is_none());
}

#[cfg(exact_canvas_images)]
#[test]
fn image_size_batches_commit_once_and_only_visit_their_reports() {
    fn measure(images: usize, seed: bool) -> ([usize; 2], std::time::Duration) {
        let source = format!(
            "component App\n  view\n    column\n      canvas surface=rectangle(2) width=20 height=10\n      for item in range({images}) key=item\n        image \"picture.png\" width=96 position=\"absolute\"\n"
        );
        let plan = contract::compile(&source).unwrap().encode();
        let core =
            Calling::<Source<true>>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
                .unwrap();
        let mut engine =
            Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
        engine.open("/").unwrap();
        let frame = engine.take_canvas_revision().unwrap().unwrap();
        let mut snapshot = exact_scene::Snapshot::default();
        snapshot.apply(&frame.scene).unwrap();
        let header = frame.scene.header;
        let mut sizes: Vec<_> = frame
            .scene
            .nodes
            .iter()
            .filter(|node| node.kind == exact_scene::Kind::Image as u32)
            .map(|node| exact_scene::NaturalImageSize {
                source_count: 11,
                ..exact_scene::NaturalImageSize::new(
                    header.session,
                    header.revision,
                    node.node,
                    node.generation,
                    320.,
                    120.,
                )
            })
            .collect();
        assert_eq!(sizes.len(), images);
        let arena = b"picture.png";
        assert_eq!(
            engine.image_sizes(&snapshot, &sizes, arena),
            Verdict::Dropped
        );
        assert_eq!(
            engine.acknowledge_canvas(&frame.acknowledgement),
            Verdict::Accepted
        );

        let turns = engine.turns(0).len();
        let original = sizes[0];
        // A valid measurement followed by an invalid one must produce no writes.
        sizes.push(exact_scene::NaturalImageSize {
            node: u32::MAX,
            width: f32::NAN,
            ..original
        });
        assert_eq!(
            engine.image_sizes(&snapshot, &sizes, arena),
            Verdict::AppRefused
        );
        sizes.pop();
        assert_eq!(engine.turns(0).len(), turns);
        assert!(engine.take_canvas_revision().unwrap().is_none());

        engine.image_size_work = [0; 2];
        engine.seed_image_size_scan = seed;
        let start = std::time::Instant::now();
        assert_eq!(
            engine.image_sizes(&snapshot, &sizes, arena),
            Verdict::Accepted
        );
        let changed = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(engine.turns(0).len(), turns + 1);
        assert_eq!(
            changed.scene.header.revision,
            frame.scene.header.revision + 1
        );
        snapshot.apply(&changed.scene).unwrap();
        for size in &sizes {
            assert_eq!(snapshot.item(size.node).unwrap().node.height, 36.);
        }
        assert_eq!(
            engine.acknowledge_canvas(&changed.acknowledgement),
            Verdict::Accepted
        );
        let work = engine.image_size_work;
        let time = start.elapsed();
        for size in &mut sizes {
            size.revision = changed.scene.header.revision;
        }
        assert_eq!(engine.image_sizes(&snapshot, &sizes, arena), Verdict::Idle);
        assert!(engine.take_canvas_revision().unwrap().is_none());
        (work, time)
    }

    let validate = |work: [usize; 2], size: usize| {
        if work == [size; 2] {
            Ok(())
        } else {
            Err(format!(
                "image reports at {size}: expected {size} visits and writes, found {work:?}"
            ))
        }
    };
    for size in [1, 8] {
        let (work, time) = measure(size, false);
        validate(work, size).unwrap();
        eprintln!("{size} image reports: {work:?} in {time:?}");
    }
    let (work, _) = measure(8, true);
    eprintln!("seed refused: {}", validate(work, 8).unwrap_err());
}

#[cfg(all(exact_app_calls, debug_assertions))]
#[test]
fn a_canvas_waits_for_its_changed_app_input_without_visiting_retained_drawers() {
    fn run(retained: usize, seed: bool) -> (usize, usize, std::time::Duration) {
        let source = format!(
            r#"
shape Answer
  value: number

component App
  state station = 1
  resource board = query(station) as shape Answer
  resource unrelated = other() as shape Answer
  action choose
    station = 2
  view
    column
      button press=choose testId="choose"
        text "Choose"
      canvas surface=boardMap(station, board.value) width=20 height=10
      canvas surface=indicator(station) width=20 height=10
      for item in range({retained}) key=item
        canvas surface=otherMap(item) width=20 height=10
"#
        );
        let plan = contract::compile(source.trim_start()).unwrap().encode();
        let core =
            Calling::<AppSources>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
                .unwrap();
        let mut engine = Drawing::new(
            core,
            DrawSession::new(7).advance(),
            &["boardMap", "indicator", "otherMap"],
            2.,
        )
        .unwrap();
        engine.open("/").unwrap();
        let board_call = |engine: &mut Drawing<AppSources>| {
            engine
                .take_calls()
                .into_iter()
                .find(|call| call.target == "board")
                .unwrap()
                .capability
        };
        let first = board_call(&mut engine);
        let answer =
            |value| Reply::Called(Ok(Value::record(vec![Value::Number(value)]).to_bytes()));
        assert_eq!(engine.deliver(&first, answer(10.)), Verdict::Accepted);
        for request in engine.take_draws().unwrap() {
            assert_eq!(
                engine.deliver(
                    &request.capability,
                    Reply::Drawn(Ok(DrawList {
                        lists: vec![],
                        wants_frame: false,
                    }))
                ),
                Verdict::Accepted
            );
        }
        let frame = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(
            engine.acknowledge_canvas(&frame.acknowledgement),
            Verdict::Accepted
        );

        let visits = engine.draw_counts()[3];
        let Answered::Node(Some(node)) = engine
            .sync(Question::Find {
                test_id: "choose".into(),
            })
            .unwrap()
        else {
            panic!("choose is absent")
        };
        let start = std::time::Instant::now();
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        if seed {
            engine.seed_resource_draw_bypass();
        }
        let early = engine.take_draws().unwrap();
        let premature = early
            .iter()
            .filter(|request| request.surface == "boardMap")
            .count();
        assert!(
            early.iter().any(|request| request.surface == "indicator"),
            "{early:?}"
        );
        assert_eq!(engine.deliver(&first, answer(99.)), Verdict::Consumed);
        assert!(engine.take_draws().unwrap().is_empty());
        let next = board_call(&mut engine);
        assert_eq!(engine.deliver(&next, answer(20.)), Verdict::Accepted);
        let ready = engine.take_draws().unwrap();
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].surface, "boardMap");
        assert_eq!(
            Value::from_bytes(&ready[0].args).unwrap(),
            Value::list(vec![Value::Number(2.), Value::Number(20.)]),
        );
        (premature, engine.draw_counts()[3] - visits, start.elapsed())
    }
    let law = |premature, visits| {
        if premature == 0 && visits == 3 {
            Ok(())
        } else {
            Err(format!(
                "expected one final draw after 3 due-record visits, found {premature} premature draws and {visits} visits"
            ))
        }
    };
    for retained in [2, 16] {
        let (premature, visits, elapsed) = run(retained, false);
        law(premature, visits).unwrap();
        eprintln!("{retained} retained canvases: {visits} due-record visits in {elapsed:?}");
    }
    let (premature, visits, _) = run(16, true);
    eprintln!("seed refused: {}", law(premature, visits).unwrap_err());
}

#[cfg(exact_canvas_images)]
#[test]
fn image_reports_require_the_current_acknowledged_frame() {
    let source = r#"component App
  state label = "before"
  action change
    label = "after"
  view
    column
      button press=change testId="change"
        text label
      canvas surface=rectangle() width=20 height=10
      image "picture.png" width=96 testId="picture"
"#;
    let plan = contract::compile(source).unwrap().encode();
    let core =
        Calling::<Source<true>>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
            .unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    engine.open("/").unwrap();
    let first = engine.take_canvas_revision().unwrap().unwrap();
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&first.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&first.acknowledgement),
        Verdict::Accepted
    );
    let Answered::Node(Some(button)) = engine
        .sync(Question::Find {
            test_id: "change".into(),
        })
        .unwrap()
    else {
        panic!("missing button");
    };
    assert_eq!(engine.post(Event::Press { node: button }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let refused = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(refused.scene.header.revision, 2);
    assert_eq!(
        engine.refuse_canvas(&refused.acknowledgement),
        Verdict::Accepted
    );
    let shown = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(shown.scene.header.revision, 3);
    snapshot.apply(&shown.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&shown.acknowledgement),
        Verdict::Accepted
    );
    let image = first
        .scene
        .nodes
        .iter()
        .find(|row| row.kind == exact_scene::Kind::Image as u32)
        .unwrap();
    let height = snapshot.item(image.node).unwrap().node.height;
    assert_eq!(
        snapshot.item(image.node).unwrap().node.generation,
        image.generation
    );
    let arena = b"picture.png";
    let report = |revision| exact_scene::NaturalImageSize {
        source_count: arena.len() as u32,
        ..exact_scene::NaturalImageSize::new(7, revision, image.node, image.generation, 320., 120.)
    };
    let turns = engine.turns(0).len();
    let stale = [
        report(2),
        exact_scene::NaturalImageSize {
            height: 100.,
            ..report(1)
        },
    ];
    assert_eq!(
        stale.map(|r| engine.image_sizes(&snapshot, &[r], arena)),
        [Verdict::Dropped; 2],
        "reports from the refused revision and from the earlier acknowledged revision"
    );
    assert_eq!(engine.turns(0).len(), turns);
    assert!(engine.take_canvas_revision().unwrap().is_none());
    assert_eq!(
        engine.image_sizes(&snapshot, &[report(3)], arena),
        Verdict::Accepted
    );
    let updated = engine.take_canvas_revision().unwrap().unwrap();
    snapshot.apply(&updated.scene).unwrap();
    assert_ne!(height, snapshot.item(image.node).unwrap().node.height);
    assert_eq!(snapshot.item(image.node).unwrap().node.height, 36.);
}

#[cfg(exact_canvas_images)]
#[test]
fn image_reports_cannot_cross_source_kinds_with_the_same_display_name() {
    let source = r#"component App
  state changed = false
  action change
    changed = true
  view
    column
      button press=change testId="change"
        text "Change"
      canvas surface=rectangle() width=20 height=10
      image (changed ? "plus" : "symbol:add") width=96
"#;
    let plan = contract::compile(source).unwrap().encode();
    let core =
        Calling::<Source<true>>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
            .unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    engine.open("/").unwrap();
    let frame = engine.take_canvas_revision().unwrap().unwrap();
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&frame.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&frame.acknowledgement),
        Verdict::Accepted
    );
    let image = frame
        .scene
        .nodes
        .iter()
        .find(|row| row.kind == exact_scene::Kind::Image as u32)
        .unwrap();
    let (original, source) = snapshot
        .row::<exact_scene::ImageSource>(image.node)
        .unwrap();
    assert_eq!((original.kind, source.as_str()), (2, "plus"));
    let Answered::Node(Some(button)) = engine
        .sync(Question::Find {
            test_id: "change".into(),
        })
        .unwrap()
    else {
        panic!("missing button");
    };
    assert_eq!(engine.post(Event::Press { node: button }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let report = exact_scene::NaturalImageSize {
        source_count: 4,
        ..exact_scene::NaturalImageSize::new(7, 1, image.node, image.generation, 320., 120.)
    };
    let turns = engine.turns(0).len();
    assert_eq!(
        engine.image_sizes(&snapshot, &[report], b"plus"),
        Verdict::Dropped
    );
    assert_eq!(engine.turns(0).len(), turns);
}

#[cfg(exact_app_calls)]
fn resource_canvas(
    source: &str,
    incarnation: DrawIncarnation,
    drawers: &[&str],
) -> Drawing<AppSources> {
    let plan = contract::compile(source).unwrap().encode();
    let core = Calling::<AppSources>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
        .unwrap();
    let mut engine = Drawing::new(core, incarnation, drawers, 2.).unwrap();
    engine.open("/").unwrap();
    engine
}

#[cfg(exact_app_calls)]
fn number_answer(value: f64) -> Reply {
    Reply::Called(Ok(Value::Number(value).to_bytes()))
}

#[cfg(all(exact_app_calls, exact_native))]
#[test]
fn viewport_cancellation_releases_parked_canvas_before_the_next_draw_pump() {
    let source = r#"shape Window
  width: number
component App
  resource viewport = exactViewport() as shape Window
  resource board = query() when viewport.width > 100 as shape number
  view
    canvas surface=tile(board) width=20 height=10
"#;
    let mut engine = resource_canvas(source, DrawSession::new(7).advance(), &["tile"]);
    let calls = engine.take_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let call = &calls[0];
    assert_eq!(call.target, "board");
    let ticket = Drawing::<AppSources>::info(&call.capability).ticket;
    assert!(engine.take_draws().unwrap().is_empty());

    let viewport = Viewport {
        width: 80.,
        ..DEFAULT_VIEWPORT
    };
    assert_eq!(
        engine.resize_with_insets(viewport, SafeAreaInsets::default()),
        Verdict::Accepted
    );
    let draws = engine.take_draws().unwrap();
    assert_eq!(draws.len(), 1, "one Canvas becomes due after the cancel");
    assert_eq!(draws[0].surface, "tile");
    assert_eq!(engine.take_cancelled(), [ticket]);
    assert!(!engine
        .core
        .draw_surfaces
        .as_ref()
        .unwrap()
        .resources
        .tracks(ticket));
    assert_eq!(
        engine.deliver(&call.capability, number_answer(11.)),
        Verdict::Cancelled
    );
    assert!(engine.take_draws().unwrap().is_empty());
}

#[cfg(exact_app_calls)]
#[test]
fn stale_generation_does_not_keep_or_spend_a_ticket_in_the_new_canvas_engine() {
    let source = r#"component App
  resource board = query() as shape number
  view
    canvas surface=tile(board) width=20 height=10
"#;
    let mut session = DrawSession::new(7);
    let mut old = resource_canvas(source, session.advance(), &["tile"]);
    let before = old.take_calls().pop().unwrap();
    assert!(old.take_draws().unwrap().is_empty());
    drop(old);
    let mut current = resource_canvas(source, session.advance(), &["tile"]);
    let after = current.take_calls().pop().unwrap();
    let ticket = Drawing::<AppSources>::info(&after.capability).ticket;
    assert_eq!(
        Drawing::<AppSources>::info(&before.capability).ticket,
        ticket
    );
    assert!(current.take_draws().unwrap().is_empty());
    assert_eq!(
        current.deliver(&before.capability, number_answer(11.)),
        Verdict::StaleGeneration
    );
    assert!(current.take_draws().unwrap().is_empty());
    assert_eq!(
        current.deliver(&after.capability, number_answer(20.)),
        Verdict::Accepted
    );
    let draws = current.take_draws().unwrap();
    assert_eq!(draws.len(), 1);
    assert_eq!(
        Value::from_bytes(&draws[0].args).unwrap(),
        Value::list(vec![Value::Number(20.)])
    );
    assert!(!current
        .core
        .draw_surfaces
        .as_ref()
        .unwrap()
        .resources
        .tracks(ticket));
}

#[cfg(exact_canvas_images)]
#[test]
fn a_delayed_mount_draw_shares_the_first_acknowledged_image_frame() {
    fn run(retained: usize, seed: bool) -> Result<std::time::Duration, &'static str> {
        let source = format!(
            "component App\n  view\n    column\n      image \"picture.png\" width=96\n      canvas surface=rectangle() width=20 height=10\n      for item in range({retained}) key=item\n        text \"Row\"\n"
        );
        let plan = contract::compile(&source).unwrap().encode();
        let core =
            Calling::<Source<true>>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
                .unwrap();
        let mut engine =
            Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
        engine.seed_split_canvas_mount = seed;
        engine.open("/").unwrap();
        let start = std::time::Instant::now();
        let draws = engine.take_draws().unwrap();
        assert_eq!(draws.len(), 1);
        let request = &draws[0];
        if engine.take_canvas_revision().unwrap().is_some() {
            return Err("an Image frame was taken before the posted draw replied");
        }
        assert_eq!(
            engine.deliver(
                &request.capability,
                Reply::Drawn(Ok(DrawList {
                    lists: vec![],
                    wants_frame: false,
                })),
            ),
            Verdict::Accepted
        );
        let frame = engine.take_canvas_revision().unwrap().unwrap();
        assert!(frame
            .scene
            .nodes
            .iter()
            .any(|row| row.kind == exact_scene::Kind::Image as u32));
        assert_eq!(frame.drawings.len(), 1);
        assert_eq!(frame.drawings[0].identity, request.identity);
        assert_eq!(frame.drawings[0].revision, frame.scene.header.revision);
        assert_eq!(
            engine.acknowledge_canvas(&frame.acknowledgement),
            Verdict::Accepted
        );
        assert_eq!(engine.mount_checks.get(), 2);
        Ok(start.elapsed())
    }
    for retained in [2, 16] {
        eprintln!(
            "{retained} retained text rows: 2 mount checks, 1 draw and 1 acknowledged revision in {:?}",
            run(retained, false).unwrap()
        );
    }
    eprintln!("seed refused: {}", run(16, true).unwrap_err());
}

#[cfg(exact_canvas_images)]
#[test]
fn a_retired_image_refuses_the_whole_natural_size_batch() {
    let source = r#"component App
  state visible = true
  action hide
    visible = false
  view
    column
      button press=hide testId="hide"
        text "Hide"
      canvas surface=rectangle() width=20 height=10
      image "picture.png" width=96 testId="kept"
      if visible
        image "picture.png" width=96 testId="retired"
"#;
    let plan = contract::compile(source).unwrap().encode();
    let core =
        Calling::<Source<true>>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
            .unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    engine.open("/").unwrap();
    let mut find = |id: &str| match engine.sync(Question::Find { test_id: id.into() }) {
        Ok(Answered::Node(Some(id))) => id,
        other => panic!("{id}: {other:?}"),
    };
    let (hide, kept, retired) = (find("hide"), find("kept"), find("retired"));
    let mut snapshot = exact_scene::Snapshot::default();
    let first = engine.take_canvas_revision().unwrap().unwrap();
    snapshot.apply(&first.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&first.acknowledgement),
        Verdict::Accepted
    );
    let generations = [kept, retired].map(|node| snapshot.item(node).unwrap().node.generation);
    engine.post(Event::Press { node: hide });
    assert_eq!(engine.run(), Verdict::Accepted);
    let next = engine.take_canvas_revision().unwrap().unwrap();
    snapshot.apply(&next.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&next.acknowledgement),
        Verdict::Accepted
    );
    assert!(snapshot.item(retired).is_none());

    let arena = b"picture.png";
    let reports = [(kept, generations[0]), (retired, generations[1])].map(|(id, generation)| {
        exact_scene::NaturalImageSize {
            source_count: arena.len() as u32,
            ..exact_scene::NaturalImageSize::new(
                7,
                snapshot.header.revision,
                id,
                generation,
                320.,
                120.,
            )
        }
    });
    let turns = engine.turns(0).len();
    assert_eq!(
        engine.image_sizes(&snapshot, &reports, arena),
        Verdict::Dropped
    );
    assert_eq!(engine.turns(0).len(), turns);
    assert!(engine.take_canvas_revision().unwrap().is_none());
    assert_eq!(
        engine.image_sizes(&snapshot, &reports[..1], arena),
        Verdict::Accepted
    );
    let accepted = engine.take_canvas_revision().unwrap().unwrap();
    snapshot.apply(&accepted.scene).unwrap();
    assert_eq!(snapshot.item(kept).unwrap().node.height, 36.);
}

#[cfg(exact_app_calls)]
#[test]
#[ignore = "awaits mounted surface-site and keyed resource identity from the runner"]
fn canvases_sharing_a_drawer_wait_only_for_resources_read_at_their_sites() {
    let mut wrong = Vec::new();
    for (resource, argument, answers, expected) in [
        ("query() as shape number", "board", vec![10.], 10.),
        (
            "query(id) for id in [1, 2] key=id as shape number",
            "board.length",
            vec![10., 20.],
            2.,
        ),
    ] {
        let source = format!(
            "component App\n  resource board = {resource}\n  view\n    column\n      canvas surface=tile({argument}) width=20 height=10 testId=\"dependent\"\n      canvas surface=tile(0) width=20 height=10 testId=\"constant\"\n"
        );
        let mut engine = resource_canvas(&source, DrawSession::new(7).advance(), &["tile"]);
        let Answered::Node(Some(constant)) = engine
            .sync(Question::Find {
                test_id: "constant".into(),
            })
            .unwrap()
        else {
            panic!("missing constant Canvas");
        };
        let calls = engine.take_calls();
        assert_eq!(calls.len(), answers.len(), "{resource}: {calls:?}");
        let early = engine.take_draws().unwrap();
        if early
            .iter()
            .map(|draw| draw.identity.node)
            .collect::<Vec<_>>()
            != [constant]
        {
            wrong.push(format!(
                "{resource}: expected only the constant Canvas, got {early:?}"
            ));
        }
        let count = calls.len();
        for (index, (call, value)) in calls.into_iter().zip(answers).enumerate() {
            assert_eq!(
                engine.deliver(&call.capability, number_answer(value)),
                Verdict::Accepted
            );
            let draws = engine.take_draws().unwrap();
            if index + 1 != count {
                if !draws.is_empty() {
                    wrong.push(format!(
                        "{resource}: drew while a family member was pending"
                    ));
                }
            } else if draws.len() != 1
                || draws[0].identity.node == constant
                || Value::from_bytes(&draws[0].args).unwrap()
                    != Value::list(vec![Value::Number(expected)])
            {
                wrong.push(format!("{resource}: wrong settled drawing: {draws:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[cfg(exact_app_calls)]
#[test]
fn a_canvas_reply_is_stale_when_its_resource_refreshes_with_unchanged_arguments() {
    fn run(retained: usize, seed: bool) -> (usize, std::time::Duration) {
        let source = format!(
            r#"component App
      state station = 1
      resource board = query(station) as shape number
      action choose
        station = 2
      view
        column
          button press=choose testId="choose"
            text "Choose"
          canvas surface=tile(board) width=20 height=10
          for item in range({retained}) key=item
            text "Row"
    "#
        );
        let mut engine = resource_canvas(&source, DrawSession::new(7).advance(), &["tile"]);
        let first = engine.take_calls().pop().unwrap();
        assert_eq!(
            engine.deliver(&first.capability, number_answer(10.)),
            Verdict::Accepted
        );
        let draw = engine.take_draws().unwrap().pop().unwrap();
        let resources = &mut engine.core.draw_surfaces.as_mut().unwrap().resources;
        resources.reads.set(0);
        resources.seed_resource_reads = seed;
        let start = std::time::Instant::now();
        let Answered::Node(Some(button)) = engine
            .sync(Question::Find {
                test_id: "choose".into(),
            })
            .unwrap()
        else {
            panic!("missing button");
        };

        assert_eq!(engine.post(Event::Press { node: button }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let refresh = engine.take_calls().pop().unwrap();
        let reply = || {
            Reply::Drawn(Ok(DrawList {
                lists: vec![],
                wants_frame: false,
            }))
        };
        assert_eq!(
            engine.deliver(&draw.capability, reply()),
            Verdict::StaleGeneration
        );
        let previous = engine.take_canvas_revision().unwrap().unwrap();
        assert!(previous.drawings.is_empty());
        assert_eq!(
            engine.acknowledge_canvas(&previous.acknowledgement),
            Verdict::Accepted
        );
        assert!(engine.take_draws().unwrap().is_empty());

        assert_eq!(
            engine.deliver(&refresh.capability, number_answer(10.)),
            Verdict::Accepted
        );
        let next = engine.take_draws().unwrap();
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].args, draw.args);
        assert_eq!(next[0].content, draw.content);
        assert_eq!(
            engine.deliver(&next[0].capability, reply()),
            Verdict::Accepted
        );
        let frame = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(frame.drawings.len(), 1);
        assert_eq!(frame.drawings[0].identity, next[0].identity);

        let reads = engine
            .core
            .draw_surfaces
            .as_ref()
            .unwrap()
            .resources
            .reads
            .get();
        (reads, start.elapsed())
    }
    let law = |reads| {
        if reads <= 4 {
            Ok(())
        } else {
            Err(format!(
                "one dependency, four checks: expected at most 4 reads, got {reads}"
            ))
        }
    };
    for retained in [2, 16] {
        let (reads, elapsed) = run(retained, false);
        law(reads).unwrap();
        assert_eq!(reads, 4);
        eprintln!("resource refresh with {retained} retained rows: {reads} reads in {elapsed:?}");
    }
    eprintln!("seed refused: {}", law(run(16, true).0).unwrap_err());
}

#[cfg(exact_canvas_images)]
#[test]
fn a_layout_retirement_releases_an_image_waiting_for_a_canvas_mount() {
    let source = r#"shape Window
  width: number
component App
  resource viewport = exactViewport() as shape Window
  view
    column
      image "picture.png" width=96
      if viewport.width > 100
        canvas surface=rectangle() width=20 height=10
"#;
    let plan = contract::compile(source).unwrap().encode();
    let core =
        Calling::<Source<true>>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
            .unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    engine.open("/").unwrap();
    let draw = engine.take_draws().unwrap().pop().unwrap();
    assert!(engine.take_canvas_revision().unwrap().is_none());

    let viewport = Viewport {
        width: 80.,
        ..DEFAULT_VIEWPORT
    };
    assert_eq!(engine.resize(viewport), Verdict::Accepted);
    assert!(engine.take_draws().unwrap().is_empty());
    let frame = engine.take_canvas_revision().unwrap().unwrap();
    assert!(frame
        .scene
        .nodes
        .iter()
        .any(|node| node.kind == exact_scene::Kind::Image as u32));
    assert!(frame.drawings.is_empty());
    assert_eq!(engine.take_draw_retirements(), [draw.recorder]);
    assert_eq!(
        engine.acknowledge_canvas(&frame.acknowledgement),
        Verdict::Accepted
    );
    assert_eq!(
        engine.deliver(
            &draw.capability,
            Reply::Drawn(Ok(DrawList {
                lists: vec![],
                wants_frame: false,
            })),
        ),
        Verdict::OwnerGone
    );
    assert!(engine.take_canvas_revision().unwrap().is_none());
}

#[test]
fn an_admitted_cancelled_landing_observes_the_runner() {
    let source = r#"
source read() as shape number
  url "https://fixture.example/read"
component App
  state n = 2
  resource answer = read() when n == 2 as shape number
  action bump
    n = 3
  view
    column
      canvas surface=rectangle(n) width=20 height=10
      text `${answer}`
"#;
    let plan = contract::compile(source).unwrap().encode();
    let links = Interim::required_links(&plan).unwrap();
    let core =
        Calling::<Declared>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links).unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    engine.open("/").unwrap();
    let old_draw = engine.take_draws().unwrap().remove(0);
    let work = engine.take_work().remove(0);
    let runner = engine.core.runner.as_mut().unwrap();
    // The runner retires the request before the facade collects the committed effects.
    let ticket = Drawing::<Declared>::info(&work.capability).ticket;
    runner.act("bump", vec![]).unwrap();
    assert!(!runner.holds(ticket));
    let reply = || Reply::Response {
        status: 200,
        headers: vec![],
        body: b"1".to_vec(),
    };
    let Door::Ordinary(mut foreign, incarnation) = work.capability.0.clone() else {
        unreachable!()
    };
    foreign.session += 1;
    let foreign = DrawingCapability(Door::Ordinary(foreign, incarnation));
    assert_eq!(engine.deliver(&foreign, reply()), Verdict::WrongSession);
    let due = |engine: &mut Drawing| {
        engine
            .draws
            .take(
                7,
                engine.incarnation.stamp(),
                2.,
                0.,
                #[cfg(exact_app_calls)]
                &engine.core.draw_surfaces.as_ref().unwrap().resources,
            )
            .unwrap()
    };
    assert!(due(&mut engine).is_empty(), "a refusal observed the runner");
    assert_eq!(
        engine.deliver(&work.capability, reply()),
        Verdict::Cancelled
    );
    let [updated] = due(&mut engine)
        .try_into()
        .expect("the landing woke one drawing");
    let updated: DrawRequest<DrawingCapability> = updated;
    assert_eq!(updated.identity.node, old_draw.identity.node);
    assert_eq!(
        Value::from_bytes(&updated.args).unwrap(),
        Value::list(vec![Value::Number(3.)])
    );
    assert_eq!(engine.deliver(&work.capability, reply()), Verdict::Consumed);
    assert!(due(&mut engine).is_empty());
}

#[cfg(exact_app_calls)]
#[test]
fn an_admitted_cancelled_call_wakes_its_waiting_drawing() {
    let source = r#"component App
  state waiting = true
  resource board = query() when waiting as shape number
  action cancel
    waiting = false
  view
    canvas surface=tile(board) width=20 height=10
"#;
    let mut engine = resource_canvas(source, DrawSession::new(7).advance(), &["tile"]);
    let call = engine.take_calls().pop().unwrap();
    assert!(engine.take_draws().unwrap().is_empty());
    let ticket = Drawing::<AppSources>::info(&call.capability).ticket;
    let runner = engine.core.runner.as_mut().unwrap();
    runner.act("cancel", vec![]).unwrap();
    assert!(!runner.holds(ticket));
    assert_eq!(
        engine.deliver(&call.capability, number_answer(11.)),
        Verdict::Cancelled
    );
    let resources = &engine.core.draw_surfaces.as_ref().unwrap().resources;
    assert!(!resources.tracks(ticket));
    let draws = engine
        .draws
        .take(7, engine.incarnation.stamp(), 2., 0., resources)
        .unwrap();
    assert_eq!(draws.len(), 1, "the draw woke before the next layout");
    assert_eq!(draws[0].surface, "tile");
}

#[test]
fn seeded_live_arm_accepts_an_obsolete_scheme_and_draw_completion() {
    let source = r#"shape Preferences
  prefersColorScheme: string
component App
  resource appearance = exactViewport() as shape Preferences
  state count = 0
  action tick
    count = count + 1
  task timer when true key=appearance.prefersColorScheme
    after(10, tick)
  view
    column
      canvas surface=rectangle(2) width=20 height=10
      text `${count}`
"#;
    let plan = contract::compile(source).unwrap().encode();
    for draw in [false, true] {
        for seed in [false, true] {
            let core = Calling::<CapturedInputs<true, false>>::new(
                &plan,
                7,
                Box::new(Fixed),
                DEFAULT_VIEWPORT,
                Interim::required_links(&plan).unwrap(),
            )
            .unwrap();
            let mut engine =
                Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 1.).unwrap();
            engine.open("/").unwrap();
            let [request] = engine
                .take_draws()
                .unwrap()
                .try_into()
                .expect("one draw request");
            let arm = engine.armed_deadline().unwrap();
            if draw {
                assert_eq!(
                    engine.deliver(
                        &request.capability,
                        Reply::Drawn(Err(DrawFailure::Unavailable("fixture".into())))
                    ),
                    Verdict::Accepted
                );
            } else {
                assert!(engine.set_platform_dark(true).unwrap());
            }
            if seed {
                engine
                    .core
                    .replies
                    .as_mut()
                    .unwrap()
                    .clock
                    .arm_mut()
                    .unwrap()
                    .keep_retired_lease(arm);
            }
            let before = engine.turns(0);
            let post = engine.post_deadline(arm, 10.);
            let result = if post == Verdict::Queued {
                engine.run()
            } else {
                post
            };
            assert_eq!(
                result,
                if seed {
                    Verdict::Accepted
                } else {
                    Verdict::OwnerGone
                }
            );
            assert_eq!(engine.turns(0).len(), before.len() + usize::from(seed));
            println!("draw reply={draw}, retain obsolete arm={seed}: {result:?}");
        }
    }
}

#[test]
fn suspension_allows_the_canvas_composite_to_settle_its_flight() {
    check_suspended_canvas_receipts(Draws::acknowledge_canvas);
}

fn check_suspended_canvas_receipts(
    acknowledge: impl Fn(&mut Lifecycle<Drawing>, &CanvasAcknowledgement) -> Verdict,
) {
    let bytes = contract::compile(include_str!("../../api/tests/completions/drawing.contract"))
        .unwrap()
        .encode();
    for refused in [false, true] {
        let core = Calling::<Declared>::new(
            &bytes,
            7,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Interim::required_links(&bytes).unwrap(),
        )
        .unwrap();
        let canvas = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
        let mut engine = Lifecycle::select(canvas);
        engine.open("/").unwrap();
        assert_eq!(
            engine.post_session_activity(SessionActivity::Suspended),
            Verdict::OutOfOrder
        );
        let draw = engine.take_draws().unwrap().remove(0);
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
        let first = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(
            acknowledge(&mut engine, &first.acknowledgement),
            Verdict::Accepted
        );
        let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
            test_id: "unrelated".into(),
        }) else {
            panic!("missing the publication control");
        };
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let pending = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(
            engine.post_session_activity(SessionActivity::Suspended),
            Verdict::Accepted
        );
        let before = engine.turns(0);
        assert!(engine.take_canvas_revision().unwrap().is_none());
        let receipt = &pending.acknowledgement;
        let verdict = if refused {
            engine.refuse_canvas(receipt)
        } else {
            acknowledge(&mut engine, receipt)
        };
        assert_eq!(verdict, Verdict::Accepted);
        assert_eq!(engine.refuse_canvas(receipt), Verdict::OutOfOrder);
        assert_eq!(engine.turns(0), before);
        if refused {
            let next = engine.take_canvas_revision().unwrap().unwrap();
            assert_eq!(next.scene.header.base, 0);
            assert_eq!(
                acknowledge(&mut engine, &next.acknowledgement),
                Verdict::Accepted
            );
        }
        assert_eq!(
            engine.post_session_activity(SessionActivity::Running),
            Verdict::Accepted
        );
        assert_eq!(engine.run(), Verdict::Idle);
    }
}
