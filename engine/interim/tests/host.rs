//! The host seam runs from delivered plan bytes, with no source files.
use exact_engine_api::*;
use exact_engine_interim::Interim;
use exact_scene::{Snapshot, Text};
use std::{cell::RefCell, rc::Rc};

fn viewport() -> Viewport {
    Viewport {
        width: 390.,
        height: 844.,
        font: 17.,
    }
}
type Calls = Rc<RefCell<Vec<(String, f32, f32)>>>;
struct Measured(Calls);
impl Platform for Measured {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        self.0.borrow_mut().push((text.into(), size, width));
        Metrics {
            width: 40.,
            height: size * 2.,
            baseline: size,
        }
    }
}
fn engine() -> (Interim, Calls) {
    let plan = contract::compile("component App\n  state draft = \"start\"\n  action edit(v: string)\n    draft = v\n  view\n    column\n      input value=draft input=edit testId=\"field\" aria-label=\"Draft\"\n      text draft\n").unwrap();
    let calls = Rc::new(RefCell::new(vec![]));
    let host = Box::new(Measured(calls.clone()));
    let engine = Interim::from_plan(
        &plan.encode(),
        7,
        host,
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    (engine, calls)
}
fn field(e: &mut Interim) -> u32 {
    let Answered::Node(Some(n)) = e
        .sync(Question::Find {
            test_id: "field".into(),
        })
        .unwrap()
    else {
        panic!()
    };
    n
}
fn ack(r: &Revision) -> Acknowledgement {
    Acknowledgement::new(r.header.session, r.header.revision, r.header.generation)
}
fn edit(e: &mut Interim, node: u32, text: &str) {
    assert_eq!(
        e.post(Event::Text {
            node,
            text: text.into()
        }),
        Verdict::Queued
    );
    assert_eq!(e.run(), Verdict::Accepted);
}
#[test]
fn plan_boot_measures_through_the_host_and_has_no_source_map() {
    let (mut e, calls) = engine();
    e.open("/").unwrap();
    let n = field(&mut e);
    let r = e.take_revision().unwrap().unwrap();
    assert!(!calls.borrow().is_empty());
    assert!(calls.borrow().iter().all(|(_, size, _)| *size == 17.));
    assert!(r.nodes.iter().any(|n| n.height == 34.));
    assert_eq!(e.sync(Question::Site { node: n }), Err(Verdict::AppRefused));
    assert_eq!(e.sync(Question::Sources), Ok(Answered::Texts(vec![])));
    assert_eq!(
        e.sync(Question::SetToken {
            name: "ink".into(),
            value: "red".into()
        }),
        Err(Verdict::AppRefused)
    );
}
#[test]
fn withheld_writes_coalesce_against_the_acknowledged_revision_and_equal_a_walk() {
    let (mut e, _) = engine();
    e.open("/").unwrap();
    let n = field(&mut e);
    let first = e.take_revision().unwrap().unwrap();
    let mut snapshot = Snapshot::default();
    snapshot.apply(&first).unwrap();
    edit(&mut e, n, "first");
    assert!(e.take_revision().unwrap().is_none());
    edit(&mut e, n, "second");
    assert!(e.take_revision().unwrap().is_none());
    assert_eq!(e.acknowledge(ack(&first)), Verdict::Accepted);
    let change = e.take_revision().unwrap().unwrap();
    assert_eq!(change.header.base, first.header.revision);
    assert_eq!(change.header.whole, 0);
    snapshot.apply(&change).unwrap();
    assert_eq!(Some(snapshot.tables()), e.walk().unwrap());
    assert_eq!(
        snapshot
            .tables()
            .sides
            .texts
            .values()
            .filter(|(_, t)| t == "second")
            .count(),
        2
    );
    assert!(snapshot.row::<Text>(n).is_some());
}
#[test]
fn acknowledgement_checks_session_generation_and_taken_identity() {
    let (mut e, _) = engine();
    assert_eq!(
        e.acknowledge(Acknowledgement::new(7, 1, 1)),
        Verdict::OutOfOrder
    );
    e.open("/").unwrap();
    let r = e.take_revision().unwrap().unwrap();
    assert_eq!(
        e.acknowledge(Acknowledgement::new(8, r.header.revision, 1)),
        Verdict::WrongSession
    );
    assert_eq!(
        e.acknowledge(Acknowledgement::new(7, r.header.revision, 2)),
        Verdict::StaleGeneration
    );
    assert_eq!(
        e.acknowledge(Acknowledgement::new(7, r.header.revision + 1, 1)),
        Verdict::OutOfOrder
    );
    assert!(e.take_revision().unwrap().is_none());
    assert_eq!(e.acknowledge(ack(&r)), Verdict::Accepted);
}
#[test]
fn resize_drains_posted_input_and_refuses_nonpositive_or_nonfinite_components() {
    let (mut e, calls) = engine();
    e.open("/").unwrap();
    let n = field(&mut e);
    let r = e.take_revision().unwrap().unwrap();
    assert_eq!(e.acknowledge(ack(&r)), Verdict::Accepted);
    e.post(Event::Text {
        node: n,
        text: "queued".into(),
    });
    let small = Viewport {
        width: 320.,
        height: 568.,
        font: 21.,
    };
    assert_eq!(e.resize(small), Verdict::Accepted);
    assert_eq!(e.run(), Verdict::Idle);
    let r = e.take_revision().unwrap().unwrap();
    assert_eq!(
        r.nodes
            .iter()
            .find(|n| n.node == r.children[0])
            .unwrap()
            .width,
        320.
    );
    assert!(calls.borrow().iter().any(|(_, size, _)| *size == 21.));
    assert_eq!(
        e.sync(Question::Text { node: n }),
        Ok(Answered::Texts(vec!["queued".into()]))
    );
    assert_eq!(e.acknowledge(ack(&r)), Verdict::Accepted);
    for bad in [0., -1., f32::NAN, f32::INFINITY] {
        for v in [
            Viewport {
                width: bad,
                ..small
            },
            Viewport {
                height: bad,
                ..small
            },
            Viewport { font: bad, ..small },
        ] {
            let measured = calls.borrow().len();
            assert_eq!(e.resize(v), Verdict::AppRefused);
            assert!(e.take_revision().unwrap().is_none());
            assert_eq!(calls.borrow().len(), measured);
        }
    }
}

#[test]
fn shown_input_keeps_its_cause_and_drops_unresolvable_or_noninput_targets() {
    let (mut e, _) = engine();
    e.open("/").unwrap();
    let n = field(&mut e);
    let r = e.take_revision().unwrap().unwrap();
    let generation = r.nodes.iter().find(|row| row.node == n).unwrap().generation;
    let input = Event::Text {
        node: n,
        text: "shown".into(),
    };
    let shown = Event::Shown {
        revision: r.header.revision,
        generation,
        input: Box::new(input.clone()),
    };
    e.post(shown.clone());
    assert_eq!(e.run(), Verdict::Accepted);
    assert_eq!(e.turns(1)[0].cause, Cause::Event(shown));
    for (revision, generation, input) in [
        (r.header.revision + 1, generation, input.clone()),
        (r.header.revision, generation + 1, input),
        (
            r.header.revision,
            generation,
            Event::Press { node: u32::MAX },
        ),
        (r.header.revision, generation, Event::Back),
    ] {
        let event = Event::Shown {
            revision,
            generation,
            input: Box::new(input),
        };
        let from = e.turns(0).len() as u64;
        e.post(event.clone());
        assert_eq!(e.run(), Verdict::Dropped);
        let turn = &e.turns(from)[0];
        assert_eq!(turn.cause, Cause::Event(event));
        assert!(turn.writes.is_empty());
    }
}

#[test]
fn text_queries_preserve_password_masking_and_descendant_order() {
    let plan = contract::compile("component App\n  view\n    column testId=\"root\"\n      text \"Before\"\n      input type=\"password\" value=\"secret\" aria-label=\"Password\"\n      text \"After\"\n").unwrap();
    let mut e = Interim::from_plan(
        &plan.encode(),
        7,
        Box::new(Measured(Rc::default())),
        viewport(),
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    e.open("/").unwrap();
    let Answered::Node(Some(node)) = e
        .sync(Question::Find {
            test_id: "root".into(),
        })
        .unwrap()
    else {
        panic!("root");
    };
    assert_eq!(
        e.sync(Question::Text { node }),
        Ok(Answered::Texts(vec![
            "Before".into(),
            exact_runner::agent::MASKED.into(),
            "After".into()
        ]))
    );
}
