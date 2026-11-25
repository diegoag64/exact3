use exact_engine_api::{Acknowledgement, Engine, Event, Metrics, Platform, Verdict};
use exact_engine_images::ImageScene;
use exact_engine_interim::{
    checked_router, CapturedInputs, Interim, Linked, Links, DEFAULT_VIEWPORT, RECEIPTS,
};

struct Measure;

impl Platform for Measure {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

pub fn run<const IMAGE: bool, const GUARDS: bool, const COMMANDS: bool>() {
    let path = std::env::args_os().nth(1).expect("supply a delivered plan");
    let plan = std::fs::read(path).unwrap();
    let mut links = Links::CORE;
    links.router = Some(checked_router);
    let mut engine = Interim::<CapturedInputs<false, true>>::from_captured_plan::<false>(
        &plan,
        7,
        Box::new(Measure),
        DEFAULT_VIEWPORT,
        std::hint::black_box(Linked(links, RECEIPTS)),
    )
    .unwrap();
    if GUARDS {
        #[cfg(exact_native)]
        if COMMANDS {
            assert!(engine.select_dialog_commands().unwrap());
        } else {
            assert!(engine.select_back_guards().unwrap());
        }
        #[cfg(not(exact_native))]
        assert!(engine.select_back_guards().unwrap());
    }
    engine.open("/").unwrap();
    let mut image = IMAGE.then(|| ImageScene::new(7).unwrap());
    let mut publish = |engine: &mut Interim<CapturedInputs<false, true>>| {
        let verdict = if IMAGE {
            let image = image.as_mut().expect("the standalone image publisher");
            let h = image.take(engine).unwrap().unwrap().header;
            image.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation))
        } else {
            let h = engine.take_revision().unwrap().unwrap().header;
            engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation))
        };
        assert_eq!(verdict, Verdict::Accepted);
    };
    publish(&mut engine);
    let Ok(exact_engine_api::Answered::Node(Some(push))) =
        engine.sync(exact_engine_api::Question::Find {
            test_id: "push".into(),
        })
    else {
        panic!("missing push");
    };
    assert_eq!(engine.post(Event::Press { node: push }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    publish(&mut engine);
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), if GUARDS { "/detail" } else { "/" });
    assert_eq!(
        engine.state(&["calls".into()]).unwrap(),
        [if GUARDS { "1" } else { "0" }]
    );
}
