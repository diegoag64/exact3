//! Notebook over its origin collection through `Collecting::new`, the unstyled sibling the
//! styled host is measured against (`engine/interim/tests/linking/origin_styled.rs`).
include!("notebook_host.rs");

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
    let envelope = input(1);
    let platform = Box::new(Fixed);
    let engine = Collecting::new(&envelope, 7, platform, DEFAULT_VIEWPORT, links(), origin());
    drive(engine, &envelope);
}
