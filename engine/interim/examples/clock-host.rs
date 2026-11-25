use exact_engine_api::{Deadlines, Engine, Metrics, Platform, Verdict};
use exact_engine_interim::{CapturedInputs, Interim, Links, DEFAULT_VIEWPORT};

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
    let plan = std::fs::read(std::env::args_os().nth(1).expect("supply a timer plan")).unwrap();
    let mut engine = Interim::<CapturedInputs<true, false>>::from_captured_plan::<true>(
        &plan,
        7,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::CORE,
    )
    .unwrap();
    engine.open("/").unwrap();
    assert_eq!(engine.state(&["count".into()]).unwrap(), ["0"]);
    let arm = engine.armed_deadline().expect("the timer is armed");
    assert_eq!(arm.time.at_ms, 10.);
    assert_eq!(engine.post_deadline(arm, 10.), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&["count".into()]).unwrap(), ["1"]);
}
