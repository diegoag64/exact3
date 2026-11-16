use exact_engine_api::*;
use exact_engine_interim::{Links, DEFAULT_VIEWPORT};
struct Fixed;
impl Platform for Fixed {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        Metrics {
            width: (text.len() as f32 * size).min(width),
            height: size,
            baseline: size,
        }
    }
}
fn main() {
    let bytes = std::fs::read(std::env::args().nth(1).expect("supply the delivered plan")).unwrap();
    let mut engine = Interim::from_plan_inputs::<INPUTS>(
        &bytes,
        7,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        exact_engine_interim::Linked(
            if INPUTS { Links::ALL } else { Links::CORE },
            exact_engine_interim::WALK,
        ),
    )
    .unwrap();
    engine.open("/").unwrap();
    let test_id = std::env::args().nth(3).unwrap_or_else(|| "list".into());
    let node = match engine.sync(Question::Find { test_id }).unwrap() {
        Answered::Node(node) => node.unwrap_or(0),
        _ => panic!("find returns a node"),
    };
    let event = match std::env::args().nth(2).as_deref() {
        Some("clock") => Event::Clock { by_ms: Some(20.0) },
        _ => Event::Scroll {
            node,
            motion: ScrollMotion::End,
            position: None,
        },
    };
    assert_eq!(engine.post(event), Verdict::Queued);
    println!("{:?}", engine.run());
    println!("{:?}", engine.take_revision().unwrap().unwrap().header);
}
