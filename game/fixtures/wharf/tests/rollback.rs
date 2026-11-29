//! Rollback, saves and replay carry the physics: each equals the straight run hash
//! for hash, and the late input is one that changes the run.
mod hashes;
use exact_game_core::*;
use exact_game_replay::{Recorder, Replay};
use exact_game_wharf::{Args, Phase, Seeded, Wharf, WharfGame, IDENTITY};
use hashes::*;

/// The table `examples/wharf_hashes.rs` prints and the wasm32 export returns: for each
/// depth the straight run at the late input's arrival, the rollback there and at
/// the end; then the straight run at the save, the load, and both at the end.
pub const PINNED: [u64; 16] = [
    0x073b720bbd676ac0,
    0x073b720bbd676ac0,
    0xbf30b3792595af52,
    0x9c61214d96ca9591,
    0x9c61214d96ca9591,
    0xbf30b3792595af52,
    0xa7db51603965ca94,
    0xa7db51603965ca94,
    0xbf30b3792595af52,
    0x7550422c9a48f0c1,
    0x7550422c9a48f0c1,
    0xbf30b3792595af52,
    0xac7e6f76dc9f358e,
    0xac7e6f76dc9f358e,
    0xbf30b3792595af52,
    0xbf30b3792595af52,
];

/// One straight run, a rollback at each depth and a save loaded mid-run: each
/// continuation equals the straight run at every tick from the late input's arrival
/// and from the load, the late input changes the run, and the table is pinned.
#[test]
fn every_continuation_equals_the_straight_run_and_the_table_is_pinned() {
    let runs = runs(Args::default());
    let run = &runs.straight;
    for (depth, (after, _)) in DEPTHS.iter().zip(&runs.rollbacks) {
        let from = (LATE + depth - 1) as usize;
        assert_eq!(after.len(), run.len() - from, "depth {depth}");
        for (i, hash) in after.iter().enumerate() {
            assert_eq!(
                *hash,
                run[from + i],
                "depth {depth} at tick {}",
                from + i + 1
            );
        }
    }
    let from = (SAVED_AT - 1) as usize;
    assert_eq!(runs.loaded.len(), run.len() - from, "the load");
    for (i, hash) in runs.loaded.iter().enumerate() {
        assert_eq!(*hash, run[from + i], "the load at tick {}", from + i + 1);
    }
    let without = straight(Args::default(), END, Some(LATE));
    assert_ne!(
        without[END as usize - 1],
        run[END as usize - 1],
        "the late input changes the run"
    );
    let table = table_of(&runs);
    println!(
        "{}",
        table
            .iter()
            .map(|h| format!("{h:#018x}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert_eq!(table, PINNED);
}

#[test]
fn a_recorded_run_replays_to_the_same_hash() {
    let mut live = start(Args::default());
    let mut recorder = Recorder::start(&live, 30).unwrap();
    while live.tick().0 < END {
        for e in inputs(live.tick().0) {
            live.input(e).unwrap();
        }
        live.step(1);
        recorder.observe(&live).unwrap();
    }
    let capsule = recorder.finish().unwrap();
    let mut replay = Replay::open::<WharfGame>(&capsule, IDENTITY).unwrap();
    replay.step_to(Tick(END)).unwrap();
    assert_eq!(replay.sim().hash(), live.hash());
    let run = *live.world().resource::<Wharf>();
    assert_eq!((run.phase, run.dropped), (Phase::Won, 6), "{run:?}");
}

/// A tick that reads the report the step returns continues after a load and
/// after a rollback as the straight run: the report is a function of the
/// saved state.
#[test]
fn reading_the_step_report_continues_after_a_load_and_a_rollback() {
    let args = Args {
        seeded: Seeded::ReadsStepReport,
        ..Args::default()
    };
    let runs = runs(args);
    let run = &runs.straight;
    let from = (SAVED_AT - 1) as usize;
    assert_eq!(
        runs.loaded,
        run[from..],
        "the load continues as the straight run"
    );
    let (after, _) = &runs.rollbacks[2];
    let from = (LATE + DEPTHS[2] - 1) as usize;
    assert_eq!(
        after[..],
        run[from..],
        "the rollback continues as the straight run"
    );
}
