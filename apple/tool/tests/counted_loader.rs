use exact_apple_session::{captured_session, Session};
use exact_engine_api::{Engine, Metrics, Platform};
use exact_engine_interim::{Calling, CapturedInputs, Links, DEFAULT_VIEWPORT};
use exact_loader::Loaded;
use std::any::{type_name, type_name_of_val};

struct Measure;

impl Platform for Measure {
    fn measure(&self, _: &str, _: f32, _: f32) -> Metrics {
        Metrics {
            width: 20.0,
            height: 12.0,
            baseline: 9.0,
        }
    }
}

fn missing_count<E: Engine, C>(loader: &Loaded<E, C>) -> bool {
    type_name_of_val(loader) != type_name::<Loaded<E, fn(&E) -> usize>>()
}

#[test]
#[ignore = "awaits counted loader wiring through the Apple input, image and development callers"]
fn apple_loader_refusals_use_the_retained_turn_count() {
    let plan = contract::compile("component App\n  view\n    text \"Hello\"\n")
        .unwrap()
        .encode();
    let viewport = DEFAULT_VIEWPORT;
    let mut plain = Session::boot::<true>(
        &plan,
        1,
        viewport.width,
        viewport.height,
        viewport.font,
        Box::new(Measure),
        Links::ALL,
    )
    .unwrap();
    let engine = Calling::<CapturedInputs<true, true>>::new(
        &plan,
        2,
        Box::new(Measure),
        viewport,
        Links::ALL,
    )
    .unwrap();
    let mut captured = captured_session::Session::prepared::<true>(engine).unwrap();
    let copying: Vec<_> = [
        ("plain", missing_count(plain.engine().unwrap())),
        ("captured", missing_count(captured.engine().unwrap())),
    ]
    .into_iter()
    .filter_map(|(session, missing)| missing.then_some(session))
    .collect();
    assert!(
        copying.is_empty(),
        "Apple loaders that still copy retained turns to count a refusal: {copying:?}"
    );
}
