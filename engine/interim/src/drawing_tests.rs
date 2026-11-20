use super::*;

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
    const CALLS: bool = false;

    fn fresh() -> Self {
        Self
    }
    fn issued(&mut self, _: &RequestOut) -> bool {
        false
    }
    fn released(&mut self) -> Vec<(Ticket, String, String, Vec<u8>)> {
        vec![]
    }
    fn land(&mut self, _: &Plan, _: Ticket, reply: Reply) -> Result<Outcome, String> {
        http(reply)
    }
    fn wrote(_: &mut Runner<Self>, _: &mut Vec<Write>) {}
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
