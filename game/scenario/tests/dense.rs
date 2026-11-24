//! The dense form of a query keeps the world the ordinary traversal keeps
//! through the scenario steps: a checkpoint restored, a save loaded, a rollback
//! and a replay (LLP 1183.005 P1). The twin games are the core's.

#[path = "../../core/tests/dense/twins.rs"]
mod twins;

use exact_game_core::{Game, Identity};
use exact_game_scenario::*;
use twins::{Layout, Twins, LAYOUTS};

/// Runs the steps on one form, every line passing; its pins' world hashes and
/// its stopping save.
fn steps<G: Game<Args = Layout>>(layout: Layout) -> (Vec<u64>, Vec<u8>) {
    let pin = || Expect::pin(Pin::default());
    let report = Scenario::new("dense", Start::new(&layout, 5, Identity::default()))
        .step(Step::advance(60))
        .expect(pin())
        .step(Step::checkpoint_restore(40))
        .expect(pin())
        .step(Step::save_load())
        .expect(pin())
        .step(Step::rollback(30))
        .expect(pin())
        .step(Step::advance(37))
        .step(Step::record_replay())
        .expect(pin())
        .run::<G>();
    report.assert();
    let pins = report.pins.iter().map(|p| p.world).collect();
    (pins, report.stopping_save)
}

#[test]
fn both_forms_pass_the_steps_with_the_same_world_at_each_pin() {
    for layout in LAYOUTS {
        let (by_rows, by_runs) = (steps::<Twins<false>>(layout), steps::<Twins<true>>(layout));
        assert_eq!(by_rows.0.len(), 5, "{layout:?}");
        assert_eq!(by_rows, by_runs, "{layout:?}");
    }
}
