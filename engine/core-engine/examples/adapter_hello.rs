use exact_core_engine::CoreEngine;
use exact_engine_api::{Acknowledgement, Engine, Verdict, Viewport};
use exact_plan::Plan;

fn main() {
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/hello.plan"));
    let plan = Plan::decode(std::hint::black_box(bytes)).unwrap();
    let viewport = Viewport {
        width: 320.,
        height: 640.,
        font: 16.,
    };
    let mut engine = CoreEngine::selected(
        &plan,
        1,
        viewport,
        include!(concat!(env!("OUT_DIR"), "/hello.links.rs")),
    )
    .unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    std::hint::black_box(revision);
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
}
