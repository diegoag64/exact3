//! The scenarios the engine's scenario crate runs: a played session from an empty
//! garden to an expanded one, a save and load in its middle, a rollback of late
//! input, and a recorded capsule replayed to the same hash.

mod support;

use exact_game_plant_life::*;
use support::played::{played, PINNED};

#[test]
fn a_played_garden_grows_from_empty_to_expanded() {
    let report = played(Args::default()).run::<PlantLife>();
    println!("{report}");
    report.assert();
    assert_ne!(PINNED, 0, "the session's hash is pinned");
}

/// A garden saved while the gardener walks, loaded, and walked on, against one
/// that was never saved, under the same arguments: the save holds the stride, so
/// the two are alike; a stride kept outside the save restarts after the load.
fn walked_on_after_a_load(seeded: Seeded) -> (Vec<u8>, Vec<u8>) {
    let args = Args {
        seeded,
        ..Args::default()
    };
    let mut kept = support::Garden::with(args, 7);
    kept.press("east");
    kept.step(10);
    let mut loaded = kept.reloaded();
    for g in [&mut kept, &mut loaded] {
        g.release("east");
        g.press("east");
        g.step(10);
    }
    (kept.sim.save(), loaded.sim.save())
}

#[test]
fn a_garden_loaded_while_walking_walks_on_as_one_never_saved() {
    let (kept, loaded) = walked_on_after_a_load(Seeded::None);
    assert!(kept == loaded, "the stride is saved");
}

#[test]
fn seeded_stride_outside_the_save_is_refused() {
    let (kept, loaded) = walked_on_after_a_load(Seeded::StrideNotSaved);
    assert!(
        kept != loaded,
        "a stride kept outside the save diverges after a load while walking"
    );
}

#[test]
fn the_drive_and_the_scenario_end_at_one_hash() {
    let drive = played(Args::default())
        .drive()
        .expect("a portable drive")
        .encode();
    let hashes = exact_game_scenario::drive::<PlantLife>(&drive).expect("the drive runs");
    let last = hashes.last().expect("a pin");
    assert_eq!(
        last.world, PINNED,
        "the drive, with no save, load or rollback, ends where the scenario does"
    );
}
