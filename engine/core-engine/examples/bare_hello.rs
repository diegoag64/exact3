use exact_core::layout_seam::Constraints;
use exact_plan::Plan;

fn main() {
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/hello.plan"));
    let plan = Plan::decode(std::hint::black_box(bytes)).unwrap();
    let mut session = exact_core_plan::boot_selected(
        &plan,
        1,
        Constraints::new(320 * 64, 640 * 64),
        "/",
        0.,
        include!(concat!(env!("OUT_DIR"), "/hello.links.rs")),
    )
    .unwrap();
    let revision = session.take_revision().unwrap();
    let epoch = revision.epoch;
    std::hint::black_box(revision);
    session.acknowledge(epoch).unwrap();
}
