//! The link check's seed (`engine/interim/tests/linking.rs`): core-host's construction with the
//! calling engine selected, which must link what core-host does not.
use exact_engine_api::*;
use exact_engine_calls::AppSources;
use exact_engine_interim::{Calling, Links, DEFAULT_VIEWPORT};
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
fn main() {
    let bytes = std::fs::read(std::env::args().nth(1).expect("supply hello's plan")).unwrap();
    let viewport = DEFAULT_VIEWPORT;
    let mut e =
        Calling::<AppSources>::new(&bytes, 7, Box::new(Fixed), viewport, Links::CORE).unwrap();
    e.open("/").unwrap();
    println!(
        "{:?} {}",
        e.take_revision().unwrap().unwrap().header,
        e.take_calls().len()
    );
}
