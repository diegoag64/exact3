//! Notes over the captured source, for the kept allowance (`tests/linking/kept.rs`).
include!("notes_pair.rs");
use exact_engine_interim::{CapturedInputs, Interim};

fn main() {
    let plan = input(1);
    let mut engine = Interim::<CapturedInputs<false, true>>::from_captured_plan::<true>(
        &plan,
        7,
        platform(),
        viewport(),
        links(),
    )
    .unwrap();
    engine.open("/").unwrap();
    let mut shown = Snapshot::default();
    drive(&mut engine, &mut shown, !input(2).is_empty());
}
