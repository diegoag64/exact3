//! The fixture build runs this with its generated rows and host transport.
#![cfg(debug_assertions)]
use exact_game_core::*;
use exact_game_look_rows_fixture::Picture;
use std::rc::Rc;

#[test]
#[ignore = "the fixture build supplies EXACT_LOOK_ROWS and EXACT_LOOK_PART"]
fn baked_rows_start_development_and_an_equal_part_reruns_nothing() {
    acceptance(false);
    assert!(std::panic::catch_unwind(|| acceptance(true)).is_err());
}
fn acceptance(seed: bool) {
    let bytes =
        std::fs::read(std::env::var("EXACT_LOOK_PART").expect("run the fixture build")).unwrap();
    let description = u64::from_le_bytes(bytes[..8].try_into().unwrap());
    let part = LookPart::decode(&bytes).unwrap();
    let mut sim = Sim::new::<Picture>(Default::default(), 1, Identity::default()).unwrap();
    let settings = Settings::default();
    assert_eq!(sim.present(&settings).scopes_rerun, 6);
    let rows = part
        .read::<exact_game_look_rows_fixture::Listed>(description)
        .unwrap();
    sim.lend_look_rows(Rc::new(rows));
    if seed {
        sim.inject(Fault::RerunEveryScope);
    }
    assert_eq!(
        sim.present(&settings).scopes_rerun,
        0,
        "a part equal to the baked rows reruns no reader"
    );
}
