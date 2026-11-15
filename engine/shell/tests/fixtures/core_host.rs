use exact_engine_api::*;
use exact_engine_shell::{Links, Shell, DEFAULT_VIEWPORT};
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
fn run(links: Links) {
    let bytes = std::fs::read(std::env::args().nth(1).expect("supply hello's plan")).unwrap();
    let mut e = Shell::from_plan(&bytes, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links).unwrap();
    e.open("/").unwrap();
    println!("{:?}", e.take_revision().unwrap().unwrap().header);
}
fn main() {
    run(Links::CORE);
}
