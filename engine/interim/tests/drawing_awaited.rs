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

fn drawing(source: &str) -> Drawing {
    let plan = contract::compile(source).unwrap().encode();
    let links = Interim::required_links(&plan).unwrap();
    let core =
        Calling::<Declared>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links).unwrap();
    Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap()
}

fn open(source: &str) -> Drawing {
    let mut drawing = drawing(source);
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
fn the_seventeenth_queued_draw_is_settled_and_retried() {
    for count in [17, 136] {
        let expected = (count, count - 16);
        assert_eq!(settle_burst(count, false).unwrap(), expected);
    }
    let refusal = settle_burst(17, true).unwrap_err();
    assert!(refusal.contains("only 16 of 17 draws settled"), "{refusal}");
    eprintln!("lost overflow reply seed refused: {refusal}");
}

fn settle_burst(count: usize, lose_overflow_reply: bool) -> Result<(usize, usize), String> {
    use std::collections::BTreeMap;

    const CAPACITY: usize = 16;
    let source = "component App\n  view\n    column\n".to_owned()
        + &"      canvas surface=rectangle(2) width=20 height=10\n".repeat(count);
    let mut engine = open(&source);
    let requests = engine.take_draws().unwrap();
    assert_eq!(requests.len(), count);
    let overflow: BTreeMap<_, _> = requests[CAPACITY..]
        .iter()
        .map(|request| (request.identity.node, request.identity.version))
        .collect();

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
        move |capability, reply| {
            if !lose_overflow_reply || !matches!(reply, Reply::Drawn(Err(DrawFailure::Full))) {
                send.send((capability, reply)).unwrap();
            }
        },
    )
    .unwrap();
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let start = std::time::Instant::now();
    for request in requests {
        carrier.post(DrawWork::Draw(request)).unwrap();
    }
    resume.send(()).unwrap();

    let mut settled = 0;
    let mut unavailable = 0;
    let mut retries = 0;
    while settled < count {
        let (capability, reply) = replies
            .recv_timeout(Duration::from_secs(1))
            .map_err(|error| format!("only {settled} of {count} draws settled: {error}"))?;
        let node = <Drawing as Engine>::info(&capability).owner as Node;
        let full = matches!(reply, Reply::Drawn(Err(DrawFailure::Full)));
        assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
        if full {
            unavailable += 1;
            assert!(overflow.contains_key(&node));
            assert!(engine.draw_failure(node).is_none());
        } else {
            settled += 1;
        }
        let room = carrier.room();
        engine.draw_queue_room(room);
        let ready = engine.take_draws().unwrap();
        assert!(ready.len() <= room, "retries fit available queue capacity");
        for retry in ready {
            retries += 1;
            assert!(retry.identity.version > overflow[&retry.identity.node]);
            carrier.post(DrawWork::Draw(retry)).unwrap();
        }
    }
    assert_eq!(retries, unavailable);
    let publication = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(publication.drawings.len(), count);
    assert!(publication
        .drawings
        .iter()
        .all(|draw| engine.draw_failure(draw.identity.node).is_none()));
    println!(
        "{count} canvases: {settled} settled, {retries} retries in {:?}",
        start.elapsed()
    );
    Ok((settled, retries))
}

#[test]
fn queued_retired_owners_cannot_strand_the_survivor() {
    let mut engine = open(
        r#"component App
  state count = 16
  action remove
    count = 0
  view
    column
      button press=remove testId="remove"
        text "Remove"
      for i in range(count) key=i
        canvas surface=rectangle(2) width=20 height=10
      canvas surface=rectangle(2) width=20 height=10
"#,
    );
    let mut requests = engine.take_draws().unwrap();
    assert_eq!(requests.len(), 17);
    let survivor = requests.pop().unwrap();
    let survivor_node = survivor.identity.node;
    let (resume, parked) = mpsc::channel();
    let (send, replies) = mpsc::channel();
    let owner = std::thread::current().id();
    let carrier = DrawCarrier::start(
        move || {
            parked.recv().unwrap();
            Rectangle::new(owner)
        },
        move |capability, reply| send.send((capability, reply)).unwrap(),
    )
    .unwrap();
    for request in requests {
        carrier.post(DrawWork::Draw(request)).unwrap();
    }
    carrier.post(DrawWork::Draw(survivor)).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "remove".into(),
        })
        .unwrap()
    else {
        panic!("missing remove action");
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    resume.send(()).unwrap();
    for _ in 0..16 {
        let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(engine.deliver(&capability, reply), Verdict::OwnerGone);
    }
    engine.draw_queue_room(carrier.room());
    let [retry] = engine
        .take_draws()
        .unwrap()
        .try_into()
        .ok()
        .expect("dequeue frees room for the surviving canvas");
    assert_eq!(retry.identity.node, survivor_node);
    carrier.post(DrawWork::Draw(retry)).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
    let publication = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(publication.drawings.len(), 1);
    assert!(!publication.drawings[0].list.lists.is_empty());
}

#[test]
fn retirement_wakes_a_canvas_after_two_full_replies() {
    fn check(lose_wake: bool) -> Result<(), String> {
        let mut engine = open(
            "component App
  view
    canvas surface=rectangle(2) width=20 height=10",
        );
        let (resume, parked) = mpsc::channel();
        let (send, replies) = mpsc::channel();
        let (freed, wake) = mpsc::channel();
        let owner = std::thread::current().id();
        let carrier = DrawCarrier::start_checked(
            move || {
                parked.recv().unwrap();
                Rectangle::new(owner)
            },
            |_| Ok(()),
            move |capability, reply| send.send((capability, reply)).unwrap(),
            move || {
                if !lose_wake {
                    let _ = freed.send(());
                }
            },
        )
        .unwrap();
        for recorder in 1..=16 {
            carrier.post(DrawWork::Retire(recorder)).unwrap();
        }
        for attempt in 0..2 {
            // Give the retry stale credit on its second attempt while the worker is parked.
            engine.draw_queue_room(attempt);
            let request = engine
                .take_draws()
                .unwrap()
                .pop()
                .expect("the current request");
            carrier.post(DrawWork::Draw(request)).unwrap();
            let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(matches!(reply, Reply::Drawn(Err(DrawFailure::Full))));
            assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
            assert!(
                engine.take_canvas_revision().unwrap().is_none(),
                "Full published a terminal row"
            );
        }
        resume.send(()).unwrap();
        wake.recv_timeout(Duration::from_secs(1))
            .map_err(|_| "retirement freed a slot without waking the waiting canvas")?;
        engine.draw_queue_room(carrier.room());
        let request = engine
            .take_draws()
            .unwrap()
            .pop()
            .expect("retry after two Full replies");
        carrier.post(DrawWork::Draw(request)).unwrap();
        let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
        let publication = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(publication.drawings.len(), 1);
        assert!(!publication.drawings[0].list.lists.is_empty());
        Ok(())
    }

    check(false).unwrap();
    let refusal = check(true).unwrap_err();
    eprintln!("lost retirement wake seed refused: {refusal}");
    assert_eq!(
        refusal,
        "retirement freed a slot without waking the waiting canvas"
    );
}

#[test]
fn whole_refusal_waits_for_a_new_input() {
    let mut engine = drawing(
        r#"routes nav
  refused "/"
  good "/good"
component App
  view
    main navigationKey=`${top(nav).id}`
      if top(nav).name == "refused"
        view role="feed" aria-label="Unavailable"
      else
        text "Recovered"
      canvas surface=rectangle(2) width=20 height=10
"#,
    );
    engine.open("/").unwrap();
    let initial = engine.take_canvas_revision().unwrap().unwrap();
    assert_ne!(initial.scene.header.whole, 0);
    assert!(initial
        .scene
        .roles
        .iter()
        .any(|role| role.role == exact_scene::Role::Feed as u32));
    assert_eq!(
        engine.refuse_canvas(&initial.acknowledgement),
        Verdict::Accepted
    );
    for _ in 0..3 {
        assert!(
            engine.take_canvas_revision().unwrap().is_none(),
            "a refused whole frame was published again without a new input"
        );
        assert!(engine.take_draws().unwrap().is_empty());
    }
    engine.open("/good").unwrap();
    let recovered = engine
        .take_canvas_revision()
        .unwrap()
        .expect("a fresh whole after input");
    assert_ne!(recovered.scene.header.whole, 0);
    assert!(!recovered
        .scene
        .roles
        .iter()
        .any(|role| role.role == exact_scene::Role::Feed as u32));
    assert_eq!(
        engine.acknowledge_canvas(&recovered.acknowledgement),
        Verdict::Accepted
    );
    let request = engine.take_draws().unwrap().pop().unwrap();
    let (carrier, replies) = carrier();
    carrier.post(DrawWork::Draw(request)).unwrap();
    let (cap, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(engine.deliver(&cap, reply), Verdict::Accepted);
    let drawing = engine.take_canvas_revision().unwrap().unwrap();
    assert!(!drawing.drawings[0].list.lists.is_empty());
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
#[ignore = "awaits one native preprocessing walk for routed and semantic-tag plans"]
fn native_preprocessing_walks_each_node_at_most_once() {
    let mut findings = Vec::new();
    for (kind, routes, container, text) in [
        (
            "router",
            "routes nav\n  home \"/\"\n",
            "column",
            "`${top(nav).name}`",
        ),
        ("semantic tag", "", "main", "\"Ready\""),
    ] {
        for retained in [2, 16] {
            let mut source = format!(
                "{routes}component App\n  view\n    {container}\n      text {text}\n      canvas surface=rectangle(2) width=20 height=10\n"
            );
            source += &"      text \"Retained\"\n".repeat(retained);
            let mut engine = drawing(&source);
            let before = engine.draw_visits()[3];
            let start = std::time::Instant::now();
            engine.open("/").unwrap();
            let mounted = engine.take_canvas_revision().unwrap().unwrap();
            let nodes = mounted.scene.nodes.len();
            assert!(nodes >= retained + 2);
            let visits = engine.draw_visits()[3] - before;
            eprintln!(
                "{kind}, {retained} retained: {visits} visits for {nodes} nodes in {:?}",
                start.elapsed()
            );
            if visits > nodes {
                findings.push(format!("{kind}, {retained} retained: {visits} > {nodes}"));
            }
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}
