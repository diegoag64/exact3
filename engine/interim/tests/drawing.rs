#![cfg(exact_canvas_draw)]

use exact_canvas_fixture::Rectangle;
use exact_engine_api::*;
use exact_engine_carrier::{DrawCarrier, DrawWork};
use exact_engine_interim::{
    Answering, Calling, CapturedInputs, Declared, Drawing, DrawingCapability, Interim,
    DEFAULT_VIEWPORT,
};
use exact_runner::exact_canvas::list;
use exact_scene::Snapshot;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const FIXTURE: &str = include_str!("../../api/tests/completions/drawing.contract");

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

fn engine(count: usize, session: u64) -> Drawing {
    engine_at(count, DrawSession::new(session).advance())
}

fn engine_at(count: usize, incarnation: DrawIncarnation) -> Drawing {
    let mut source = FIXTURE.to_owned();
    for _ in 1..count {
        source.push_str("      canvas surface=rectangle(2) width=20 height=10\n");
    }
    engine_source(&source, incarnation)
}

fn engine_source(source: &str, incarnation: DrawIncarnation) -> Drawing {
    drawing_source(source, incarnation)
}

fn drawing_source<S: Answering>(source: &str, incarnation: DrawIncarnation) -> Drawing<S> {
    let session = incarnation.session();
    let plan = contract::compile(source).unwrap().encode();
    let links = Interim::required_links(&plan).unwrap();
    let engine =
        Calling::<S>::new(&plan, session, Box::new(Fixed), DEFAULT_VIEWPORT, links).unwrap();
    Drawing::new(engine, incarnation, &["rectangle"], 2.).unwrap()
}

fn post(engine: &mut Drawing<impl Answering>, name: &str) {
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: name.into(),
        })
        .unwrap()
    else {
        panic!("missing {name}");
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
}

fn press(engine: &mut Drawing<impl Answering>, name: &str, expected: Verdict) {
    post(engine, name);
    assert_eq!(engine.run(), expected, "{name}");
}

fn raw_ack(scene: &Revision) -> Acknowledgement {
    let h = scene.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

fn first(engine: &mut Drawing<impl Answering>, shown: &mut Snapshot) -> u64 {
    engine.open("/").unwrap();
    let initial = engine.take_canvas_revision().unwrap().unwrap();
    assert!(initial.drawings.is_empty());
    shown.apply(&initial.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&initial.acknowledgement),
        Verdict::Accepted
    );
    initial.scene.header.revision
}

fn carrier() -> (
    DrawCarrier<DrawingCapability>,
    mpsc::Receiver<(DrawingCapability, Reply)>,
) {
    let owner = thread::current().id();
    let (tell, hear) = mpsc::channel();
    let carrier = DrawCarrier::start(
        move || Rectangle::new(owner),
        move |capability, reply| tell.send((capability, reply)).unwrap(),
    )
    .unwrap();
    (carrier, hear)
}

fn request(engine: &mut Drawing<impl Answering>) -> DrawRequest<DrawingCapability> {
    let [request] = engine.take_draws().unwrap().try_into().expect("one draw");
    request
}

fn recorded_width(drawing: &CanvasDrawing) -> f64 {
    assert_eq!(drawing.list.lists.len(), 1);
    let records = list::records(&drawing.list.lists[0]).unwrap();
    assert_eq!(records[1].op.name(), "FillRect");
    records[1].at(2)
}

fn check_revision(
    publication: &CanvasPublication,
    prior: u64,
    version: u64,
    width: f64,
) -> Result<(), &'static str> {
    let [drawing] = publication.drawings.as_slice() else {
        return Err("the next revision must carry one drawing");
    };
    if publication.scene.header.revision != prior + 1
        || drawing.revision != publication.scene.header.revision
        || publication.scene.header.base != prior
    {
        return Err("the drawing does not belong to the next scene revision");
    }
    if drawing.identity.version != version || recorded_width(drawing) != width {
        return Err("the list does not draw the committed arguments");
    }
    Ok(())
}

#[test]
fn only_an_accepted_input_releases_a_draw_and_its_list_owns_the_next_revision() {
    let mut engine = engine(1, 7);
    let mut shown = Snapshot::default();
    let initial = first(&mut engine, &mut shown);
    let parked = request(&mut engine);
    let (carrier, replies) = carrier();
    post(&mut engine, "refuse");
    assert!(
        engine.take_draws().unwrap().is_empty(),
        "input is only queued"
    );
    assert_eq!(engine.run(), Verdict::CommitRefused);
    assert!(
        engine.take_draws().unwrap().is_empty(),
        "a refused turn leaks no request"
    );
    assert!(engine.take_draw_retirements().is_empty());
    assert!(engine.take_canvas_revision().unwrap().is_none());
    carrier.post(DrawWork::Draw(parked.clone())).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        engine.take_canvas_revision().unwrap().is_none(),
        "the reply has not entered the door"
    );
    assert_eq!(
        engine.deliver(&capability, reply.clone()),
        Verdict::Accepted
    );
    assert_eq!(engine.deliver(&capability, reply), Verdict::Consumed);

    let mut published = engine.take_canvas_revision().unwrap().unwrap();
    check_revision(&published, initial, parked.identity.version, 2.).unwrap();
    let correct = published.drawings[0].revision;
    published.drawings[0].revision = initial;
    assert_eq!(
        check_revision(&published, initial, parked.identity.version, 2.),
        Err("the drawing does not belong to the next scene revision")
    );
    published.drawings[0].revision = correct;
    shown.apply(&published.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&published.acknowledgement),
        Verdict::Accepted
    );
    assert!(engine.take_canvas_revision().unwrap().is_none());
}

fn queued_change(seed: bool) -> Result<(), &'static str> {
    let mut engine = engine(1, 7);
    first(&mut engine, &mut Snapshot::default());
    let old = request(&mut engine);
    post(&mut engine, "bump");
    if seed {
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    if !engine.take_draws().unwrap().is_empty() {
        return Err("a queued action released work before its acceptance");
    }
    assert_eq!(engine.run(), Verdict::Accepted);
    let current = request(&mut engine);
    assert_eq!(old.content, current.content);
    assert_ne!(old.identity.version, current.identity.version);
    Ok(())
}

#[test]
fn pending_input_releases_nothing_until_accepted() {
    queued_change(false).unwrap();
    assert_eq!(
        queued_change(true),
        Err("a queued action released work before its acceptance")
    );
}

#[derive(Clone, Copy)]
enum RetirementSeed {
    None,
    Arguments,
    Removal,
}

fn check_retirement(seed: RetirementSeed) -> Result<(), String> {
    let mut engine = engine(2, 7);
    first(&mut engine, &mut Snapshot::default());
    let [a, retained] = engine.take_draws().unwrap().try_into().expect("two draws");
    let mut other = self::engine(1, 8);
    first(&mut other, &mut Snapshot::default());
    let foreign = request(&mut other);
    let (carrier, replies) = carrier();
    carrier.post(DrawWork::Draw(a.clone())).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        engine.deliver(&foreign.capability, reply.clone()),
        Verdict::WrongSession
    );

    press(&mut engine, "bump", Verdict::Accepted);
    let b = request(&mut engine);
    let carried = if matches!(seed, RetirementSeed::Arguments) {
        &b.capability
    } else {
        &capability
    };
    let received = engine.deliver(carried, reply.clone());
    if received != Verdict::StaleGeneration {
        return Err(format!("changed arguments: {received:?}"));
    }
    assert_eq!(engine.take_draw_retirements(), [a.recorder]);
    assert!(engine.take_canvas_revision().unwrap().is_none());
    assert_eq!(a.content, b.content);
    assert_eq!(a.identity.generation, b.identity.generation);
    assert_ne!(a.identity.version, b.identity.version);
    assert_ne!(a.recorder, b.recorder);

    press(&mut engine, "hide", Verdict::Accepted);
    let carried = if matches!(seed, RetirementSeed::Removal) {
        &retained.capability
    } else {
        &b.capability
    };
    let received = engine.deliver(carried, reply);
    if received != Verdict::OwnerGone {
        return Err(format!("removed owner: {received:?}"));
    }
    assert_eq!(engine.take_draw_retirements(), [b.recorder]);
    assert!(engine
        .take_canvas_revision()
        .unwrap()
        .unwrap()
        .drawings
        .is_empty());
    Ok(())
}

#[test]
fn arguments_and_removal_retire_only_their_own_draws() {
    check_retirement(RetirementSeed::None).unwrap();
    assert_eq!(
        check_retirement(RetirementSeed::Arguments).unwrap_err(),
        "changed arguments: Accepted"
    );
    assert_eq!(
        check_retirement(RetirementSeed::Removal).unwrap_err(),
        "removed owner: Accepted"
    );
}

#[test]
fn a_committed_box_change_retires_a_parked_draw() {
    let mut engine = engine(1, 7);
    first(&mut engine, &mut Snapshot::default());
    let parked = request(&mut engine);
    let (carrier, replies) = carrier();
    carrier.post(DrawWork::Draw(parked.clone())).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    press(&mut engine, "grow", Verdict::Accepted);
    assert_eq!(engine.deliver(&capability, reply), Verdict::StaleGeneration);
    assert_eq!(engine.take_draw_retirements(), [parked.recorder]);
    let current = request(&mut engine);
    assert_eq!((parked.content.width, current.content.width), (20., 40.));
    let canvas = engine.take_canvas_revision().unwrap().unwrap().drawings;
    assert_eq!(canvas.len(), 1);
    assert_eq!(canvas[0].content, current.content);
    assert!(canvas[0].reset && canvas[0].list.lists.is_empty());
}

fn check_failure(seed: bool) -> Result<(), &'static str> {
    let mut engine = engine(1, 7);
    first(&mut engine, &mut Snapshot::default());
    press(&mut engine, "fail", Verdict::Accepted);
    let draw = request(&mut engine);
    let node = draw.identity.node;
    let (carrier, replies) = carrier();
    carrier.post(DrawWork::Draw(draw)).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    let reply = if seed {
        Reply::Drawn(Ok(DrawList {
            lists: vec![],
            wants_frame: false,
        }))
    } else {
        reply
    };
    assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
    if !matches!(engine.draw_failure(node), Some(DrawFailure::Drawer(why)) if why.contains("IndexSizeError"))
    {
        return Err("the current drawer failure was lost");
    }
    assert_eq!(engine.turns(0).last().unwrap().verdict, Verdict::Accepted);
    let blank = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(blank.drawings.len(), 1);
    assert_eq!(blank.drawings[0].identity.node, node);
    assert!(blank.drawings[0].reset && blank.drawings[0].list.lists.is_empty());
    assert_eq!(
        engine.acknowledge_canvas(&blank.acknowledgement),
        Verdict::Accepted
    );
    press(&mut engine, "bump", Verdict::Accepted);
    assert!(engine.draw_failure(node).is_none());
    Ok(())
}

#[test]
fn a_drawer_failure_settles_in_the_door_and_is_visible_as_its_own_type() {
    check_failure(false).unwrap();
    assert_eq!(
        check_failure(true),
        Err("the current drawer failure was lost")
    );
}

#[test]
fn selection_uses_only_a_plan_surface_with_a_registered_drawer() {
    let selected = exact_engine_interim::requires_draws;
    let plan = contract::compile(FIXTURE).unwrap();
    assert!(selected(&plan, &["rectangle"]));
    assert!(!selected(&plan, &["gpu"]));
    let plain = contract::compile(
        r#"component App
  view
    text "Hello"
"#,
    )
    .unwrap();
    assert!(!selected(&plain, &["rectangle"]));
}

#[test]
fn a_refused_or_superseded_publication_does_not_reuse_a_drawing() {
    let mut engine = engine(1, 7);
    let mut shown = Snapshot::default();
    let base = first(&mut engine, &mut shown);
    let (carrier, replies) = carrier();
    let answer = |engine: &mut Drawing| {
        let draw = request(engine);
        let version = draw.identity.version;
        for retired in engine.take_draw_retirements() {
            carrier.post(DrawWork::Retire(retired)).unwrap();
        }
        carrier.post(DrawWork::Draw(draw)).unwrap();
        let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
        version
    };
    let retired_version = answer(&mut engine);
    let discarded = engine.take_canvas_revision().unwrap().unwrap();
    check_revision(&discarded, base, retired_version, 2.).unwrap();
    assert_eq!(
        engine.refuse_canvas(&discarded.acknowledgement),
        Verdict::Accepted
    );
    assert_eq!(
        engine.acknowledge_canvas(&discarded.acknowledgement),
        Verdict::OutOfOrder
    );
    let whole = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(whole.scene.header.whole, 1);
    assert!(whole
        .drawings
        .iter()
        .all(|draw| draw.reset && draw.list.lists.is_empty()));
    shown.apply(&whole.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&whole.acknowledgement),
        Verdict::Accepted
    );

    let superseded = answer(&mut engine);
    assert_ne!(superseded, retired_version);
    press(&mut engine, "bump", Verdict::Accepted);
    assert!(engine.take_canvas_revision().unwrap().is_none());
    let current = answer(&mut engine);
    assert_ne!(current, superseded);
    let publication = engine.take_canvas_revision().unwrap().unwrap();
    check_revision(&publication, whole.scene.header.revision, current, 3.).unwrap();
    assert!(publication.drawings[0].reset);
    shown.apply(&publication.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&publication.acknowledgement),
        Verdict::Accepted
    );

    let mut cold = self::engine(1, 8);
    first(&mut cold, &mut Snapshot::default());
    press(&mut cold, "bump", Verdict::Accepted);
    let (cold_carrier, cold_replies) = self::carrier();
    cold_carrier
        .post(DrawWork::Draw(request(&mut cold)))
        .unwrap();
    let (capability, reply) = cold_replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(cold.deliver(&capability, reply), Verdict::Accepted);
    let rebuilt = cold.take_canvas_revision().unwrap().unwrap();
    assert_eq!(rebuilt.drawings[0].content, publication.drawings[0].content);
    assert_eq!(rebuilt.drawings[0].list, publication.drawings[0].list);
}

// A press updates one drawing record. Its reply and publication cost one step each.
// A quiet turn emits no drawing work. These fixtures have no native layout consumers.
#[cfg(debug_assertions)]
fn check_counts(actual: [usize; 7], visits: [usize; 6], changed: bool) -> Result<(), String> {
    let expected = if changed { [1, 0, 1, 1, 1, 1] } else { [0; 6] };
    if actual[0] > 8 || actual[1..] != expected || visits[..3] != [0; 3] {
        return Err(format!(
            "receipt/update/box/due/request/reply/publication counts {actual:?}; scans {visits:?}"
        ));
    }
    check_native_visits(visits)
}

#[cfg(debug_assertions)]
fn check_native_visits(visits: [usize; 6]) -> Result<(), String> {
    let actual = &visits[3..];
    if actual != [0; 3] {
        return Err(format!(
            "native visits {actual:?}; expected no retained scan"
        ));
    }
    Ok(())
}

#[cfg(debug_assertions)]
fn visits_since(engine: &Drawing, before: [usize; 6]) -> [usize; 6] {
    let now = engine.draw_visits();
    std::array::from_fn(|i| now[i] - before[i])
}

fn count_draw_work(seed: bool) -> Result<(), String> {
    #[cfg(not(debug_assertions))]
    assert!(!seed);
    #[cfg(debug_assertions)]
    let mut failures = Vec::new();
    for retained in [2, 16] {
        let mut engine = engine(retained, 7);
        let mut shown = Snapshot::default();
        first(&mut engine, &mut shown);
        let (carrier, replies) = carrier();
        let initial = engine.take_draws().unwrap();
        assert_eq!(initial.len(), retained);
        for work in initial {
            carrier.post(DrawWork::Draw(work)).unwrap();
        }
        for _ in 0..retained {
            let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
        }
        let baseline = engine.take_canvas_revision().unwrap().unwrap();
        shown.apply(&baseline.scene).unwrap();
        assert_eq!(
            engine.acknowledge_canvas(&baseline.acknowledgement),
            Verdict::Accepted
        );

        #[cfg(debug_assertions)]
        if seed {
            engine.seed_retained_draw_scan();
        }
        let start = Instant::now();
        #[cfg(debug_assertions)]
        let (before, before_visits) = (engine.draw_counts(), engine.draw_visits());
        press(&mut engine, "bump", Verdict::Accepted);
        let changed = request(&mut engine);
        let version = changed.identity.version;
        carrier.post(DrawWork::Draw(changed)).unwrap();
        let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
        let publication = engine.take_canvas_revision().unwrap().unwrap();
        check_revision(&publication, baseline.scene.header.revision, version, 3.).unwrap();
        shown.apply(&publication.scene).unwrap();
        assert_eq!(
            engine.acknowledge_canvas(&publication.acknowledgement),
            Verdict::Accepted
        );
        assert!(engine.take_draws().unwrap().is_empty());
        assert!(engine.take_canvas_revision().unwrap().is_none());
        #[cfg(not(debug_assertions))]
        println!("retained={retained} changed elapsed={:?}", start.elapsed());
        #[cfg(debug_assertions)]
        {
            let changed = std::array::from_fn(|i| engine.draw_counts()[i] - before[i]);
            let visits = visits_since(&engine, before_visits);
            if let Err(reason) = check_counts(changed, visits, true) {
                failures.push(format!("{retained} canvases, changed input: {reason}"));
            }
            println!(
                "retained={retained} changed={changed:?} scans={visits:?} elapsed={:?}",
                start.elapsed()
            );
        }

        let start = Instant::now();
        #[cfg(debug_assertions)]
        let (before, before_visits) = (engine.draw_counts(), engine.draw_visits());
        press(&mut engine, "unrelated", Verdict::Accepted);
        assert!(engine.take_draws().unwrap().is_empty());
        let unrelated = engine.take_canvas_revision().unwrap().unwrap();
        assert!(unrelated.drawings.is_empty());
        assert_eq!(
            engine.acknowledge_canvas(&unrelated.acknowledgement),
            Verdict::Accepted
        );
        #[cfg(not(debug_assertions))]
        println!(
            "retained={retained} unrelated elapsed={:?}",
            start.elapsed()
        );
        #[cfg(debug_assertions)]
        {
            let unchanged = std::array::from_fn(|i| engine.draw_counts()[i] - before[i]);
            let visits = visits_since(&engine, before_visits);
            if let Err(reason) = check_counts(unchanged, visits, false) {
                failures.push(format!("{retained} canvases, unrelated input: {reason}"));
            }
            println!(
                "retained={retained} unrelated={unchanged:?} scans={visits:?} elapsed={:?}",
                start.elapsed()
            );
        }
    }
    #[cfg(debug_assertions)]
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    Ok(())
}

#[test]
fn draw_registry_and_native_preprocessing_have_measured_visit_bounds() {
    count_draw_work(false).unwrap();
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn seeded_retained_native_scan_is_refused() {
    for (changed, draws, seed) in [
        (true, [0, 1, 0, 1, 1, 1, 1], [0, 0, 0, 64, 64, 24]),
        (false, [1, 0, 0, 0, 0, 0, 0], [0, 0, 0, 64, 48, 18]),
    ] {
        check_counts(draws, [0; 6], changed).unwrap();
        let refused = check_counts(draws, seed, changed).unwrap_err();
        assert!(refused.contains("expected no retained scan"), "{refused}");
        println!("refused native count seed: {refused}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_retained_canvas_scan_breaks_the_same_cost_law() {
    let reason = count_draw_work(true).unwrap_err();
    println!("{reason}");
    for retained in [2, 16] {
        assert!(
            reason.contains(&format!(
                "{retained} canvases, changed input: receipt/update/box/due/request/reply/publication counts [0, 1,"
            )),
            "{reason}"
        );
    }
}

#[test]
fn whole_scene_recovery_repaints_both_canvases_from_fresh_recorders() {
    for drawing_only in [false, true] {
        let mut engine = engine(2, 7);
        first(&mut engine, &mut Snapshot::default());
        let (carrier, replies) = carrier();
        let draw_all = |engine: &mut Drawing, expected: usize| {
            for retired in engine.take_draw_retirements() {
                carrier.post(DrawWork::Retire(retired)).unwrap();
            }
            let draws = engine.take_draws().unwrap();
            assert_eq!(
                draws.len(),
                expected,
                "whole-scene recovery must repaint every live canvas"
            );
            for draw in draws {
                carrier.post(DrawWork::Draw(draw)).unwrap();
            }
            for _ in 0..expected {
                let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
                assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
            }
        };
        draw_all(&mut engine, 2);
        let initial = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(
            engine.acknowledge_canvas(&initial.acknowledgement),
            Verdict::Accepted
        );

        let changed = if drawing_only { "bump" } else { "unrelated" };
        press(&mut engine, changed, Verdict::Accepted);
        if drawing_only {
            draw_all(&mut engine, 1);
        }
        let refused = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(refused.drawings.len(), usize::from(drawing_only));
        assert_eq!(
            engine.refuse_canvas(&refused.acknowledgement),
            Verdict::Accepted
        );
        draw_all(&mut engine, 2);

        let recovered = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(recovered.scene.header.whole, 1);
        Snapshot::default().apply(&recovered.scene).unwrap();
        assert_eq!(recovered.drawings.len(), 2);
        for (old, new) in initial.drawings.iter().zip(&recovered.drawings) {
            assert_eq!(old.identity.node, new.identity.node);
            assert!(new.reset);
            let expected = refused
                .drawings
                .iter()
                .find(|draw| draw.identity.node == new.identity.node)
                .map_or(2., recorded_width);
            assert_eq!(recorded_width(new), expected);
            // The fixture translates on every draw. Recovery must start from the same
            // transform state as a cold recorder, including for the unchanged canvas.
            assert_eq!(
                list::records(&new.list.lists[0]).unwrap()[0],
                list::records(&old.list.lists[0]).unwrap()[0],
            );
        }
    }
}

#[test]
fn reopening_refuses_an_old_reply_even_when_node_and_version_repeat() {
    let mut session = DrawSession::new(7);
    let mut original = engine_at(1, session.advance());
    original.open("/").unwrap();
    let old_first = original.take_canvas_revision().unwrap().unwrap();
    assert_eq!(
        original.acknowledge_canvas(&old_first.acknowledgement),
        Verdict::Accepted
    );
    let old = request(&mut original);
    let (carrier, replies) = carrier();
    carrier.post(DrawWork::Draw(old.clone())).unwrap();
    let (old_capability, old_reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();

    let mut reopened = engine_at(1, session.advance());
    reopened.open("/").unwrap();
    let current_first = reopened.take_canvas_revision().unwrap().unwrap();
    assert_eq!(
        old_first.scene.header.revision,
        current_first.scene.header.revision
    );
    let retired_ack = reopened.acknowledge_canvas(&old_first.acknowledgement);
    assert_eq!(
        reopened.refuse_canvas(&old_first.acknowledgement),
        Verdict::StaleGeneration
    );
    assert_eq!(
        reopened.acknowledge(raw_ack(&current_first.scene)),
        Verdict::StaleGeneration
    );
    assert!(
        reopened.take_canvas_revision().unwrap().is_none(),
        "the first flight still awaits presentation"
    );
    assert_eq!(
        reopened.acknowledge_canvas(&current_first.acknowledgement),
        Verdict::Accepted
    );
    press(&mut reopened, "bump", Verdict::Accepted);
    let current = request(&mut reopened);
    assert_eq!(old.identity.session, current.identity.session);
    assert_eq!(old.identity.node, current.identity.node);
    assert_eq!(old.identity.generation, current.identity.generation);
    assert_eq!(old.identity.version, current.identity.version);
    assert_ne!(old.args, current.args);
    assert_ne!(old.identity.incarnation, current.identity.incarnation);
    let retired_reply = reopened.deliver(&old_capability, old_reply);
    assert_eq!(
        (retired_ack, retired_reply),
        (Verdict::StaleGeneration, Verdict::StaleGeneration)
    );
    assert!(reopened.take_canvas_revision().unwrap().is_none());

    let (carrier, replies) = self::carrier();
    carrier.post(DrawWork::Draw(current)).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(reopened.deliver(&capability, reply), Verdict::Accepted);
    let publication = reopened.take_canvas_revision().unwrap().unwrap();
    assert_eq!(recorded_width(&publication.drawings[0]), 3.);
}

#[test]
fn reopening_refuses_an_ordinary_reply_when_its_ticket_repeats() {
    let source = r#"shape Answer
  value: number
source read() as shape Answer
  url "https://door.example/answer"
component App
  resource answer = read() as shape Answer
  view
    column
      text `${answer.value}`
      canvas surface=rectangle(2) width=20 height=10
"#;
    let mut session = DrawSession::new(7);
    let mut open = || {
        let mut engine = engine_source(source, session.advance());
        engine.open("/").unwrap();
        let [work] = engine.take_work().try_into().expect("one HTTP request");
        (engine, work)
    };
    let (old, held) = open();
    drop(old);
    let (mut new, work) = open();
    let mut previous = Drawing::<Declared>::info(&held.capability);
    let current = Drawing::<Declared>::info(&work.capability);
    assert_ne!(previous.generation, current.generation);
    previous.generation = current.generation;
    assert_eq!(previous, current);
    let reply = || Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"value":42}"#.to_vec(),
    };
    assert_eq!(
        new.deliver(&held.capability, reply()),
        Verdict::StaleGeneration
    );
    assert_eq!(new.deliver(&work.capability, reply()), Verdict::Accepted);
}

#[cfg(debug_assertions)]
#[test]
fn a_retired_reply_never_visits_other_draw_records() {
    for (action, expected) in [
        ("bump", Verdict::StaleGeneration),
        ("hide", Verdict::OwnerGone),
    ] {
        let mut engine = engine(2, 7);
        first(&mut engine, &mut Snapshot::default());
        let parked = engine.take_draws().unwrap().remove(0);
        let (carrier, replies) = carrier();
        carrier.post(DrawWork::Draw(parked)).unwrap();
        let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
        press(&mut engine, action, Verdict::Accepted);
        // Make a trip through refresh visible even if the normal layout is quiet.
        engine.seed_retained_draw_scan();
        let before = (engine.draw_counts(), engine.draw_visits());
        assert_eq!(engine.deliver(&capability, reply), expected);
        assert_eq!(
            (engine.draw_counts(), engine.draw_visits()),
            before,
            "retired reply after {action}"
        );
    }
}

#[test]
fn changed_inherited_color_retires_a_parked_draw_at_the_same_box_and_arguments() {
    let source = r##"component App
  state alternate = false
  action recolor
    alternate = true
  view
    column color=(alternate ? "#00ff00" : "#ff0000") direction="rtl"
      button press=recolor testId="recolor"
        text "Recolor"
      canvas surface=rectangle(2) width=20 height=10 color-space="display-p3"
"##;
    let plan = contract::compile(source).unwrap().encode();
    let links = Interim::required_links(&plan).unwrap();
    let core =
        Calling::<Declared>::new(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links).unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
    first(&mut engine, &mut Snapshot::default());
    let parked = request(&mut engine);
    let (carrier, replies) = carrier();
    carrier.post(DrawWork::Draw(parked.clone())).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();

    press(&mut engine, "recolor", Verdict::Accepted);
    assert_eq!(engine.deliver(&capability, reply), Verdict::StaleGeneration);
    assert_eq!(engine.take_draw_retirements(), [parked.recorder]);
    let current = request(&mut engine);
    assert_eq!(parked.content, current.content);
    assert_eq!(parked.args, current.args);
    assert_eq!(parked.environment.current_color, Some([255, 0, 0, 255]));
    assert_eq!(
        current.environment,
        DrawEnvironment {
            current_color: Some([0, 255, 0, 255]),
            rtl: true,
            p3: true,
        }
    );
    assert_ne!(parked.identity.version, current.identity.version);
}

#[test]
fn closing_does_not_wait_for_a_parked_worker_and_the_late_reply_is_stale() {
    use exact_runner::exact_canvas::{Context2d, DrawError, Frame};
    use exact_runner::{DataError, DataSource, Value};

    struct Parked {
        started: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    }
    impl DataSource for Parked {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn canvas_surfaces(&self) -> Vec<(String, usize)> {
            vec![("rectangle".into(), 1)]
        }
        fn draw_2d(
            &mut self,
            _: &str,
            _: &[Value],
            ctx: &Context2d,
            _: &Frame,
        ) -> Result<bool, DrawError> {
            self.started.send(()).unwrap();
            self.release.recv().unwrap();
            ctx.fill_rect(0., 0., 2., 5.);
            Ok(false)
        }
    }

    let mut original = engine(1, 7);
    first(&mut original, &mut Snapshot::default());
    let (started, drawing) = mpsc::channel();
    let (release, parked) = mpsc::channel();
    let (tell, replies) = mpsc::channel();
    let carrier = DrawCarrier::start(
        move || Parked {
            started,
            release: parked,
        },
        move |cap, reply| drop(tell.send((cap, reply))),
    )
    .unwrap();
    carrier
        .post(DrawWork::Draw(request(&mut original)))
        .unwrap();
    drawing.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(original);
    let (closed, close) = mpsc::channel();
    let closing = thread::spawn(move || {
        drop(carrier);
        closed.send(()).unwrap();
    });
    let closed_without_waiting = close.recv_timeout(Duration::from_secs(5));
    release.send(()).unwrap();
    closing.join().unwrap();
    closed_without_waiting.unwrap();

    let mut reopened = engine(1, 7);
    first(&mut reopened, &mut Snapshot::default());
    request(&mut reopened);
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(reply, Reply::Drawn(Ok(_))));
    assert_eq!(
        reopened.deliver(&capability, reply),
        Verdict::StaleGeneration
    );
}

#[test]
fn shown_press_resolves_the_acknowledged_and_in_flight_drawing_revisions() {
    shown_press_resolves_drawing_revisions(
        engine(1, 7),
        |_| (),
        |engine, (), revision, generation, input| {
            engine.post(Event::Shown {
                revision,
                generation,
                input: Box::new(input),
            })
        },
    );
    shown_press_resolves_drawing_revisions(
        drawing_source::<CapturedInputs<false, true>>(FIXTURE, DrawSession::new(7).advance()),
        ShownInputs::shown_identity,
        ShownInputs::post_shown,
    );
}

fn shown_press_resolves_drawing_revisions<S: Answering, Identity: Copy>(
    mut engine: Drawing<S>,
    capture: impl FnOnce(&mut Drawing<S>) -> Identity,
    post_shown: impl Fn(&mut Drawing<S>, Identity, u64, u32, Event) -> Verdict,
) {
    let mut shown = Snapshot::default();
    let first_revision = first(&mut engine, &mut shown);
    let (carrier, replies) = carrier();
    let mut publish_draw = |engine: &mut Drawing<S>| {
        carrier.post(DrawWork::Draw(request(engine))).unwrap();
        let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
        let publication = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(publication.scene.header.tables, 0, "a drawing-only delta");
        assert_eq!(publication.drawings.len(), 1);
        shown.apply(&publication.scene).unwrap();
        publication
    };
    let acknowledged = publish_draw(&mut engine);
    let second = acknowledged.scene.header.revision;
    assert_eq!(second, 2);
    assert_eq!(
        engine.acknowledge_canvas(&acknowledged.acknowledgement),
        Verdict::Accepted
    );

    press(&mut engine, "bump", Verdict::Accepted);
    let in_flight = publish_draw(&mut engine);
    let third = in_flight.scene.header.revision;
    assert_eq!(third, 3);
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "bump".into(),
        })
        .unwrap()
    else {
        panic!("missing press target");
    };
    let generation = shown.item(node).unwrap().node.generation;
    let identity = capture(&mut engine);
    let press_at = |engine: &mut Drawing<S>, revision| {
        let input = Event::Press { node };
        let posted = post_shown(engine, identity, revision, generation, input);
        assert_eq!(posted, Verdict::Queued);
        engine.run()
    };
    assert_eq!(press_at(&mut engine, first_revision), Verdict::Dropped);
    assert!(engine.take_draws().unwrap().is_empty());
    assert_eq!(press_at(&mut engine, second), Verdict::Accepted);
    let pressed = request(&mut engine);
    assert_eq!(
        exact_runner::Value::from_bytes(&pressed.args).unwrap(),
        exact_runner::Value::list(vec![exact_runner::Value::Number(4.)])
    );
    assert_eq!(press_at(&mut engine, third), Verdict::Accepted);
    let pressed = request(&mut engine);
    assert_eq!(
        exact_runner::Value::from_bytes(&pressed.args).unwrap(),
        exact_runner::Value::list(vec![exact_runner::Value::Number(5.)])
    );
    assert_eq!(
        engine.acknowledge_canvas(&in_flight.acknowledgement),
        Verdict::Accepted
    );
    assert_eq!(press_at(&mut engine, second), Verdict::Dropped);
    assert!(engine.take_draws().unwrap().is_empty());
}

#[test]
fn a_shown_press_for_a_removed_node_is_dropped_with_a_new_scene_in_flight() {
    let mut engine = engine_source(
        r#"component App
  state shown = true
  state n = 2
  action bump
    n = n + 1
  action hide
    shown = false
  view
    column
      button press=hide testId="hide"
        text "Hide"
      if shown
        button press=bump testId="bump"
          text "Bump"
      canvas surface=rectangle(n) width=20 height=10
"#,
        DrawSession::new(7).advance(),
    );
    let mut shown = Snapshot::default();
    let revision = first(&mut engine, &mut shown);
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "bump".into(),
        })
        .unwrap()
    else {
        panic!("missing shown press target");
    };
    let generation = shown.item(node).unwrap().node.generation;
    let initial_draw = request(&mut engine);
    press(&mut engine, "hide", Verdict::Accepted);
    let next = engine.take_canvas_revision().unwrap().unwrap();
    assert_ne!(next.scene.header.tables, 0, "a scene change is in flight");
    assert_eq!(
        engine.post(Event::Shown {
            revision,
            generation,
            input: Box::new(Event::Press { node }),
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Dropped);
    assert!(engine.take_draws().unwrap().is_empty());
    assert!(engine.take_draw_retirements().is_empty());
    assert_eq!(initial_draw.cause, DrawCause::Mount);
}

fn refused_drawing_environment(target: &str, input: impl FnOnce(&Snapshot, Node) -> Event) {
    let mut engine = engine_source(
        include_str!("fixtures/refused_drawing.contract"),
        DrawSession::new(7).advance(),
    );
    let mut shown = Snapshot::default();
    first(&mut engine, &mut shown);
    let before = request(&mut engine);
    assert_eq!(before.environment.current_color, Some([255, 0, 0, 255]));
    assert_eq!(before.content.width, DEFAULT_VIEWPORT.font);
    let (carrier, replies) = carrier();
    carrier.post(DrawWork::Draw(before.clone())).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();

    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: target.into(),
        })
        .unwrap()
    else {
        panic!("missing refusal target");
    };
    assert_eq!(engine.post(input(&shown, node)), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::CommitRefused);
    assert!(
        engine.take_draws().unwrap().is_empty(),
        "the refusal reissued drawing work"
    );
    assert!(engine.take_draw_retirements().is_empty());
    assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
    let settled = engine.take_canvas_revision().unwrap().unwrap();
    assert_eq!(settled.drawings.len(), 1);
    assert_eq!(
        engine.acknowledge_canvas(&settled.acknowledgement),
        Verdict::Accepted
    );

    press(&mut engine, "bump", Verdict::Accepted);
    let after = request(&mut engine);
    assert_eq!(after.content, before.content);
    assert_eq!(after.environment, before.environment);
    assert_eq!(
        exact_runner::Value::from_bytes(&after.args).unwrap(),
        exact_runner::Value::list(vec![exact_runner::Value::Number(3.)])
    );
}

#[test]
fn a_refused_press_preserves_the_draw_environment() {
    refused_drawing_environment("refuse", |_, node| Event::Press { node });
}

#[cfg(exact_native)]
#[test]
fn a_refused_native_cancel_preserves_the_canvas_root_font() {
    refused_drawing_environment("dialog", |shown, node| Event::Native {
        target: exact_scene::Target::new(
            shown.header.revision,
            node,
            shown.item(node).unwrap().node.generation,
        ),
        kind: exact_scene::NativeEvent::RequestClose,
        request: 1,
        value: String::new(),
    });
}

#[cfg(exact_native)]
#[test]
fn a_refused_native_cancel_never_releases_a_draw_or_changes_its_inputs() {
    let mut engine = engine_source(
        r#"component App
  state n = 2
  state reject = true
  action cancel
    n = n + 1
    if reject
      setScheme("dark")
      focus("target")
    else
      preventDefault()
  action allow
    reject = false
  view
    column color="light-dark(red,blue)"
      button press=allow testId="allow"
        text "Allow"
      input id="target" aria-label="Target"
      dialog testId="dialog" cancel=cancel aria-label="Dialog"
        text "Dialog"
      canvas surface=rectangle(n) width=20 height=10
"#,
        DrawSession::new(7).advance(),
    );
    first(&mut engine, &mut Snapshot::default());
    let old = request(&mut engine);
    let Answered::Node(Some(dialog)) = engine
        .sync(Question::Find {
            test_id: "dialog".into(),
        })
        .unwrap()
    else {
        panic!("missing dialog");
    };
    let cancel = |engine: &mut Drawing| {
        assert_eq!(
            engine.post(Event::Native {
                target: exact_scene::Target::new(1, dialog, 1),
                kind: exact_scene::NativeEvent::RequestClose,
                request: 1,
                value: String::new(),
            }),
            Verdict::Queued,
        );
        engine.run()
    };

    assert_eq!(cancel(&mut engine), Verdict::CommitRefused);
    assert!(
        engine.take_draws().unwrap().is_empty(),
        "the refused cancel released a request"
    );
    assert!(engine.take_draw_retirements().is_empty());
    press(&mut engine, "allow", Verdict::Accepted);
    assert!(
        engine.take_draws().unwrap().is_empty(),
        "an accepted turn released the refused request"
    );
    assert_eq!(cancel(&mut engine), Verdict::Accepted);
    let current = request(&mut engine);
    assert_eq!(old.content, current.content);
    assert_eq!(old.environment, current.environment);
    assert_eq!(
        exact_runner::Value::from_bytes(&current.args).unwrap(),
        exact_runner::Value::list(vec![exact_runner::Value::Number(3.)]),
        "the accepted turn starts from the arguments before the refusal",
    );
}

#[cfg(debug_assertions)]
#[test]
fn expired_commit_history_counts_its_canvas_visits() {
    let fixture = r#"component App
  state tick = 0
  action advance
    tick = tick + 1
  task timer mount
    every(10, advance)
  view
    column
      text `${tick}`
"#;
    for retained in [2, 16] {
        let source = fixture.to_owned()
            + &"      canvas surface=rectangle(2) width=20 height=10\n".repeat(retained);
        let mut engine = engine_source(&source, DrawSession::new(7).advance());
        first(&mut engine, &mut Snapshot::default());
        assert_eq!(engine.take_draws().unwrap().len(), retained);
        let start = Instant::now();
        let before = (engine.draw_counts(), engine.draw_visits());
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(800.) }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        assert!(engine.take_draws().unwrap().is_empty());
        let publication = engine.take_canvas_revision().unwrap().unwrap();
        assert!(publication.drawings.is_empty());
        assert_eq!(
            engine.acknowledge_canvas(&publication.acknowledgement),
            Verdict::Accepted
        );
        let counts = std::array::from_fn::<_, 7, _>(|i| engine.draw_counts()[i] - before.0[i]);
        let visits = visits_since(&engine, before.1);
        println!(
            "retained={retained} expired-commit={counts:?} scans={visits:?} elapsed={:?}",
            start.elapsed()
        );
        // Eighty commits cross the 64-entry history. One recovery pass examines
        // every track and then its box. Neither changes this fixture's canvas inputs.
        assert_eq!(counts[1..], [0, retained, 0, 0, 0, 0]);
        assert_eq!(visits[..3], [retained, 0, 0]);
        check_native_visits(visits).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn expired_layout_history_counts_its_canvas_visits() {
    const RESIZES: usize = 65;
    for retained in [2, 16] {
        let mut engine = engine(retained, 7);
        first(&mut engine, &mut Snapshot::default());
        assert_eq!(engine.take_draws().unwrap().len(), retained);
        let start = Instant::now();
        let before = (engine.draw_counts(), engine.draw_visits());
        for i in 1..=RESIZES {
            let viewport = Viewport {
                width: DEFAULT_VIEWPORT.width + i as f32,
                ..DEFAULT_VIEWPORT
            };
            assert_eq!(engine.resize(viewport), Verdict::Accepted);
        }
        assert!(engine.take_draws().unwrap().is_empty());
        let publication = engine.take_canvas_revision().unwrap().unwrap();
        assert!(publication.drawings.is_empty());
        assert_eq!(
            engine.acknowledge_canvas(&publication.acknowledgement),
            Verdict::Accepted
        );
        let counts = std::array::from_fn::<_, 7, _>(|i| engine.draw_counts()[i] - before.0[i]);
        let visits = visits_since(&engine, before.1);
        println!(
            "retained={retained} expired-layout={counts:?} scans={visits:?} elapsed={:?}",
            start.elapsed()
        );
        assert_eq!(counts[1..], [0, retained, 0, 0, 0, 0]);
        assert_eq!(visits[..3], [0, retained, 0]);
        check_native_visits(visits).unwrap();
    }
}

#[test]
fn a_page_color_scheme_change_refreshes_live_drawing_environments() {
    let fixture = r#"component App
  action theme
    setScheme("dark")
  view
    column color="light-dark(red,blue)"
      button press=theme testId="theme"
        text "Change theme"
"#;
    for count in [2, 16] {
        let source = fixture.to_owned()
            + &"      canvas surface=rectangle(2) width=20 height=10\n".repeat(count);
        let mut engine = engine_source(&source, DrawSession::new(7).advance());
        first(&mut engine, &mut Snapshot::default());
        let old = engine.take_draws().unwrap();
        assert_eq!(old.len(), count);
        #[cfg(debug_assertions)]
        let before = engine.draw_counts();
        let start = Instant::now();
        assert!(old
            .iter()
            .all(|draw| draw.environment.current_color == Some([255, 0, 0, 255])));
        press(&mut engine, "theme", Verdict::Accepted);
        let current = engine.take_draws().unwrap();
        assert_eq!(
            current.len(),
            count,
            "page scheme changed every canvas colour"
        );
        assert!(current
            .iter()
            .all(|draw| draw.environment.current_color == Some([0, 0, 255, 255])));
        assert_eq!(engine.take_draw_retirements().len(), count);
        assert!(engine.take_draws().unwrap().is_empty());
        #[cfg(debug_assertions)]
        {
            let counts = std::array::from_fn::<_, 7, _>(|i| engine.draw_counts()[i] - before[i]);
            assert_eq!(counts, [count, 0, count, count, count, 0, 0]);
            println!(
                "retained={count} page-scheme={counts:?} elapsed={:?}",
                start.elapsed()
            );
        }
        #[cfg(not(debug_assertions))]
        let _ = start;
    }
}

#[test]
fn an_http_answer_to_a_draw_capability_is_a_refused_commit() {
    let mut engine = engine(1, 7);
    first(&mut engine, &mut Snapshot::default());
    let draw = request(&mut engine);
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: vec![],
    };
    assert_eq!(
        engine.deliver(&draw.capability, reply.clone()),
        Verdict::CommitRefused
    );
    assert_eq!(engine.deliver(&draw.capability, reply), Verdict::Consumed);
}

#[test]
fn a_spent_reply_whose_commit_is_refused_retires_the_previous_clock_arm() {
    let source = r#"shape Item
  title: string
source load() as shape Item
  url "https://fixture.example/item"
component App
  resource item = load() as shape Item else empty(title="Loading")
  resource audit = check(item.title) when item.title != "Loading" as shape Item
  state count = 0
  action tick
    count = count + 1
  task timer when true
    after(10, tick)
  view
    column
      canvas surface=rectangle(2) width=20 height=10
      text item.title
      text `${count}`
"#;
    let mut engine =
        drawing_source::<CapturedInputs<true, false>>(source, DrawSession::new(7).advance());
    first(&mut engine, &mut Snapshot::default());
    let arm = engine.armed_deadline().unwrap();
    let [work] = engine.take_work().try_into().expect("one HTTP request");
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"title":"Loaded"}"#.to_vec(),
    };
    // The reply is spent and its request settles as failed: that settlement is a commit.
    assert_eq!(
        engine.deliver(&work.capability, reply),
        Verdict::CommitRefused
    );
    let before = engine.turns(0);
    let posted = engine.post_deadline(arm, 10.);
    let verdict = if posted == Verdict::Queued {
        engine.run()
    } else {
        posted
    };
    assert_eq!(verdict, Verdict::OwnerGone);
    assert_eq!(engine.turns(0), before);
}

#[test]
fn viewport_scheme_and_accepted_draw_reply_retire_the_previous_clock_arm() {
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
    let mut engine =
        drawing_source::<CapturedInputs<true, false>>(source, DrawSession::new(7).advance());
    first(&mut engine, &mut Snapshot::default());
    let light = engine.armed_deadline().unwrap();
    let (carrier, replies) = carrier();
    for change in ["scheme", "reply"] {
        let arm = if change == "scheme" {
            assert!(engine.set_platform_dark(true).unwrap());
            light
        } else {
            let arm = engine.armed_deadline().unwrap();
            carrier.post(DrawWork::Draw(request(&mut engine))).unwrap();
            let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
            arm
        };
        let before = engine.turns(0);
        let posted = engine.post_deadline(arm, 10.);
        let verdict = if posted == Verdict::Queued {
            engine.run()
        } else {
            posted
        };
        assert_eq!(verdict, Verdict::OwnerGone, "{change} must retire the arm");
        assert_eq!(engine.turns(0), before);
        let fresh = engine.armed_deadline().unwrap();
        assert_eq!(fresh.time, arm.time);
        assert_ne!(fresh.owner, arm.owner);
    }
    let current = engine.armed_deadline().unwrap();
    assert_eq!(engine.post_deadline(current, 10.), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
}

#[test]
#[ignore = "engine/interim/src/drawing.rs owns refused canvas observation order"]
fn a_tied_timer_precedes_the_refused_canvas_observation() {
    use exact_scene::{Observed, Phase};
    use std::{cell::Cell, rc::Rc};

    let source = "component App\n  state count = 0\n  action tick\n    count = count + 1\n  task alarm mount\n    after(5, tick)\n  view\n    column\n      canvas surface=rectangle(2) width=20 height=10\n      text `${count}` testId=\"count\"\n";
    let mut drawing: Drawing<CapturedInputs<true, true>> =
        drawing_source(source, DrawSession::new(7).advance());
    let mut shown = Snapshot::default();
    first(&mut drawing, &mut shown);
    let work = request(&mut drawing);
    let (draw, replies) = carrier();
    draw.post(DrawWork::Draw(work)).unwrap();
    let (capability, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(drawing.deliver(&capability, reply), Verdict::Accepted);
    let flight = drawing.take_canvas_revision().unwrap().unwrap();
    let h = flight.scene.header;
    let item = shown.tables().items.first().unwrap().node;
    let time = Rc::new(Cell::new(0.));
    let read = time.clone();
    assert_eq!(
        drawing.live_clock(Box::new(move || read.get())),
        Verdict::Accepted
    );
    let arm = drawing.armed_deadline().unwrap();
    let before = drawing.turns(0).len() as u64;
    time.set(5.);
    let record = Observation::new(
        h.session,
        h.revision + 10,
        h.generation,
        item.node,
        item.generation,
        1,
        Observed::Value as u32,
        Phase::Completed as u32,
    );
    assert_eq!(
        drawing.post(Event::Observed {
            record,
            value: vec![]
        }),
        Verdict::Queued
    );
    time.set(10.);
    let Answered::Node(Some(node)) = drawing
        .sync(Question::Find {
            test_id: "count".into(),
        })
        .unwrap()
    else {
        panic!("missing count")
    };
    let at_question = drawing.sync(Question::Text { node }).unwrap();
    if drawing.deadline().is_some() {
        assert_eq!(drawing.post_deadline(arm, 10.), Verdict::Queued);
        assert_eq!(drawing.run(), Verdict::Accepted);
    }
    let order: Vec<_> = drawing
        .turns(before)
        .iter()
        .map(|turn| (matches!(turn.cause, Cause::ClockFired(_)), turn.verdict))
        .collect();
    assert_eq!(
        (at_question, order.as_slice()),
        (
            Answered::Texts(vec!["1".into()]),
            [(true, Verdict::Accepted), (false, Verdict::Dropped)].as_slice()
        )
    );
}

#[path = "drawing/accent.rs"]
mod accent;
