//! The List plan's native runner selection, behind an opaque registry.
use exact_engine_api::*;
use exact_engine_interim::{Calling, CapturedInputs, Linked, Links, DEFAULT_VIEWPORT, RECEIPTS};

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

fn main() {
    let path = std::env::args_os().nth(1).expect("supply the List plan");
    let plan = std::fs::read(path).unwrap();
    let mut links = Links::CORE;
    links.requests = Links::ALL.requests;
    links.lists = Links::ALL.lists;
    let links = std::hint::black_box(Linked(links, RECEIPTS));
    let mut engine = Calling::<CapturedInputs<true, true>>::from_plan_inputs::<true>(
        &plan,
        7,
        Box::new(Measure),
        DEFAULT_VIEWPORT,
        links,
    )
    .unwrap();
    engine.open("/").unwrap();
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );

    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "search".into(),
    }) else {
        panic!("List must publish its search field");
    };
    let field = revision.nodes.iter().find(|row| row.node == node).unwrap();
    let shown = engine.shown_identity();
    assert_eq!(
        engine.post_shown(
            shown,
            h.revision,
            field.generation,
            Event::Text {
                node,
                text: "typed".into(),
            },
        ),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&["draft".into()]).unwrap(), ["\"typed\""]);
}
