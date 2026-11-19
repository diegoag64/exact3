#![cfg(exact_canvas_draw)]

use exact_canvas_fixture::Rectangle;
use exact_engine_api::*;
use exact_engine_carrier::{DrawCarrier, DrawWork};
use exact_engine_interim::{
    Calling, Declared, Drawing, DrawingCapability, Interim, DEFAULT_VIEWPORT,
};
use std::sync::mpsc;
use std::time::Duration;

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

fn open(source: &str) -> Drawing {
    let plan = contract::compile(source).unwrap().encode();
    let links = Interim::required_links(&plan).unwrap();
    let core =
        Calling::<Declared>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links).unwrap();
    let mut drawing =
        Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    drawing.open("/").unwrap();
    let first = drawing.take_canvas_revision().unwrap().unwrap();
    assert_eq!(
        drawing.acknowledge_canvas(&first.acknowledgement),
        Verdict::Accepted
    );
    drawing
}

fn carrier() -> (
    DrawCarrier<DrawingCapability>,
    mpsc::Receiver<(DrawingCapability, Reply)>,
) {
    let owner = std::thread::current().id();
    let (send, receive) = mpsc::channel();
    let carrier = DrawCarrier::start(
        move || Rectangle::new(owner),
        move |capability, reply| send.send((capability, reply)).unwrap(),
    )
    .unwrap();
    (carrier, receive)
}

#[test]
fn a_refused_later_timer_preserves_the_first_timers_draw_update() {
    let mut engine = open(
        r#"component App
  state n = 2
  state divisor = 1
  action first
    n = n + 1
  action later
    divisor = 0
  task firstTask mount
    after(1, first)
  task laterTask mount
    after(2, later)
  view
    column
      canvas surface=rectangle(n) width=20 height=10
      for i in range(1 / divisor) key=i
        text `${i}`
"#,
    );
    let [old] = engine.take_draws().unwrap().try_into().expect("one draw");
    let previous = old.identity.clone();
    let (carrier, replies) = carrier();
    carrier.post(DrawWork::Draw(old)).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();

    let from = engine.turns(0).len() as u64;
    assert_eq!(
        engine.post(Event::Clock { by_ms: Some(3.) }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::CommitRefused);
    let turns = engine.turns(from);
    assert_eq!(
        turns.iter().map(|turn| turn.verdict).collect::<Vec<_>>(),
        [Verdict::Accepted, Verdict::CommitRefused]
    );
    assert_eq!(engine.deliver(&capability, reply), Verdict::StaleGeneration);
    let [current] = engine
        .take_draws()
        .unwrap()
        .try_into()
        .expect("one replacement request");
    assert_eq!(current.identity.node, previous.node);
    assert!(current.identity.version > previous.version);
    assert_eq!(
        exact_runner::Value::from_bytes(&current.args).unwrap(),
        exact_runner::Value::list(vec![exact_runner::Value::Number(3.)])
    );
}

#[test]
fn a_stale_geometry_or_scheme_reply_visits_only_its_record() {
    let fixture = r#"component App
  state wide = 20
  action scheme
    setScheme("dark")
  action grow
    wide = 40
  view
    column color="light-dark(red,blue)"
      button press=scheme testId="scheme"
        text "Scheme"
      button press=grow testId="grow"
        text "Grow"
"#;
    for count in [2, 16] {
        for change in ["scheme", "grow"] {
            let source = fixture.to_owned()
                + &"      canvas surface=rectangle(2) width=wide height=10\n".repeat(count);
            let mut engine = open(&source);
            let mut parked = engine.take_draws().unwrap();
            assert_eq!(parked.len(), count);
            let (carrier, replies) = carrier();
            let first = parked.remove(0);
            let first_node = first.identity.node;
            carrier.post(DrawWork::Draw(first)).unwrap();
            let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
            let Answered::Node(Some(node)) = engine
                .sync(Question::Find {
                    test_id: change.into(),
                })
                .unwrap()
            else {
                panic!("missing {change} action");
            };
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);

            #[cfg(debug_assertions)]
            let before = engine.draw_counts()[2];
            let start = std::time::Instant::now();
            assert_eq!(engine.deliver(&capability, reply), Verdict::StaleGeneration);
            #[cfg(debug_assertions)]
            {
                let boxes = engine.draw_counts()[2] - before;
                println!(
                    "{change} with {count} parked draws: {boxes} box visits in {:?}",
                    start.elapsed()
                );
                assert!(
                    boxes <= 1,
                    "{change} with {count} parked draws visited {boxes} boxes"
                );
            }
            #[cfg(not(debug_assertions))]
            println!(
                "{change} with {count} parked draws in {:?}",
                start.elapsed()
            );
            let replacements = engine.take_draws().unwrap();
            assert_eq!(replacements.len(), count);
            let current = replacements
                .iter()
                .find(|draw| draw.identity.node == first_node)
                .unwrap();
            if change == "scheme" {
                assert_eq!(current.environment.current_color, Some([0, 0, 255, 255]));
            } else {
                assert_eq!(current.content.width, 40.);
            }
        }
    }
}

#[test]
#[ignore = "settle the seventeenth queued draw as Unavailable and retry it when space returns"]
fn the_seventeenth_queued_draw_is_settled_and_retried() {
    use std::sync::mpsc::TrySendError;

    const CAPACITY: usize = 16;
    let source = "component App\n  view\n    column\n".to_owned()
        + &"      canvas surface=rectangle(2) width=20 height=10\n".repeat(CAPACITY + 1);
    let mut engine = open(&source);
    let mut requests = engine.take_draws().unwrap();
    assert_eq!(requests.len(), CAPACITY + 1);
    let last = requests.pop().unwrap();
    let overflow = last.identity.clone();
    let owner = std::thread::current().id();
    let (ready, started) = mpsc::channel();
    let (resume, parked) = mpsc::channel();
    let (send, replies) = mpsc::channel();
    let carrier = DrawCarrier::start(
        move || {
            ready.send(()).unwrap();
            parked.recv().unwrap();
            Rectangle::new(owner)
        },
        move |capability, reply| send.send((capability, reply)).unwrap(),
    )
    .unwrap();
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    for request in requests {
        carrier.post(DrawWork::Draw(request)).unwrap();
    }
    match carrier.post(DrawWork::Draw(last)) {
        Err(TrySendError::Full(DrawWork::Draw(unposted))) => {
            assert_eq!(unposted.identity, overflow);
        }
        Ok(()) => {}
        Err(error) => panic!("posting with a live full queue returned {error}"),
    }
    resume.send(()).unwrap();

    for settled in 0..=CAPACITY {
        let (capability, reply) = replies.recv_timeout(Duration::from_secs(1)).unwrap_or_else(|error| {
            let retry = engine.take_draws().unwrap().len();
            panic!(
                "the seventeenth draw remained pending after {settled} replies with failure {:?} and {retry} retries: {error}",
                engine.draw_failure(overflow.node)
            );
        });
        assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
    }
    assert!(matches!(
        engine.draw_failure(overflow.node),
        Some(DrawFailure::Unavailable(_))
    ));
    let [retry] = engine.take_draws().unwrap().try_into().expect("one retry");
    assert_eq!(retry.identity.node, overflow.node);
    assert!(retry.identity.version > overflow.version);
    carrier.post(DrawWork::Draw(retry)).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
    let publication = engine.take_canvas_revision().unwrap().unwrap();
    assert!(publication
        .drawings
        .iter()
        .any(|draw| draw.identity.node == overflow.node));
}
