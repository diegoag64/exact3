use exact_engine_api::*;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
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
fn run(links: Links) -> Interim {
    let bytes = std::fs::read(std::env::args().nth(1).expect("supply hello's plan")).unwrap();
    let mut e =
        Interim::from_plan_inputs::<false>(&bytes, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links)
            .unwrap();
    e.open("/").unwrap();
    println!("{:?}", e.take_revision().unwrap().unwrap().header);
    e
}
fn main() {
    run(Links::CORE);
}
