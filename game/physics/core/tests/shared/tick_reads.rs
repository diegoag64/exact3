//! What a tick may read (LLP 1188 D1): every field of the report `step`
//! returns is a function of the saved state and the tick's inputs, so a world
//! loaded mid-run gives a tick the same answers; what is not (how indices were
//! obtained, development work) is read by tools through `tool_report`.
use super::*;

fn scene_running() -> Sim {
    let mut sim = scene();
    sim.edit(|w| {
        gravity(w);
        floor(w);
        for i in 0..3 {
            body(
                w,
                0.,
                0.5 + i as f32 * 1.05,
                MotionKind::DYNAMIC,
                block(0.5, 0.5),
            );
        }
        let ball = body(w, 3., 3., MotionKind::DYNAMIC, circle(0.5));
        select_sweep(w, ball, true);
        velocity(w, ball, -2., 0.);
    });
    sim
}

/// The answers `step` gives a tick, for `ticks` ticks: everything a tick can
/// read of the report, its `Debug` text included.
fn answers(sim: &mut Sim, ticks: usize, seed: bool) -> Vec<(u64, u64, u64, String)> {
    sim.edit(|w| w.capability_mut::<Tier>().state.1.report_seed = seed);
    (0..ticks)
        .map(|_| {
            let r = sim.edit(step).unwrap();
            (r.active_bodies, r.manifolds, r.points, format!("{r:?}"))
        })
        .collect()
}

type Answers = Vec<(u64, u64, u64, String)>;

fn loaded_mid_run(seed: bool) -> (Answers, Answers) {
    let mut sim = scene_running();
    answers(&mut sim, 20, seed);
    let mut loaded = Sim::load::<Scene>(&sim.save()).unwrap();
    (answers(&mut sim, 20, seed), answers(&mut loaded, 20, seed))
}

#[test]
fn a_world_loaded_mid_run_gives_a_tick_the_same_answers() {
    let (running, loaded) = loaded_mid_run(false);
    assert_eq!(running, loaded);
    assert!(running.iter().any(|a| a.1 > 0), "{running:?}");
    // What only tools read differs: the loaded world rebuilt its indices.
    let mut sim = scene_running();
    sim.step(20);
    let mut reloaded = Sim::load::<Scene>(&sim.save()).unwrap();
    sim.step(1);
    reloaded.step(1);
    assert_eq!(tool_report(&mut sim).indices, Indices::Kept);
    assert_eq!(tool_report(&mut reloaded).indices, Indices::Rebuilt);
}

/// Seed: a report that counts how its indices were obtained differs after a
/// load.
#[test]
fn a_report_that_reads_unsaved_state_is_refused() {
    let (running, loaded) = loaded_mid_run(true);
    assert_ne!(running, loaded);
}
