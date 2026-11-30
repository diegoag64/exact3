//! Checks 3, 4, 5 and 9: a tick-run clip is saved state, a world at rest writes
//! nothing, root motion moves its entity by the channel's total, and presentation
//! moves no hash.

mod common;

use common::{heard, id, playing, sim, Args, Scene, Seeded, Shown};
use exact_game_clips::{Clip, Cursor, Library, Mode, Playing, ONE};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::{Component, Settings, Sim, Tick, Transform};

// ---- 3. A tick-run clip is saved state ----

/// Steps a simulation, returning each tick's hash and markers.
fn run(sim: &mut Sim, ticks: u32) -> Vec<(u64, Vec<[u64; 3]>)> {
    (0..ticks)
        .map(|_| {
            sim.step(1);
            (sim.hash(), heard(sim))
        })
        .collect()
}

fn check_saved(seeded: Seeded) -> Result<(), String> {
    let args = Args {
        seeded,
        ..Args::default()
    };
    let (mut a, mut b) = (sim(args), sim(args));
    let (ra, rb) = (run(&mut a, 120), run(&mut b, 120));
    ensure!(ra == rb, "two runs differ");
    let crossed: usize = ra.iter().map(|(_, m)| m.len()).sum();
    ensure!(crossed > 20, "the scene crosses only {crossed} markers");
    // A save in the middle of clips, of a crossfade and of a blend, loaded, continues
    // as the run it was taken from.
    let mut whole = sim(args);
    run(&mut whole, 25);
    let bytes = whole.save();
    let named = Sim::inspect(&bytes).map_err(|e| e.to_string())?.content;
    let digest = common::library().digest();
    ensure!(
        named == [(<Library as Component>::ID, digest)],
        "the save names content {named:?}, not the library's id and {digest:#x}"
    );
    let mut loaded = Sim::load::<common::Stage>(&bytes).map_err(|e| e.to_string())?;
    ensure!(loaded.hash() == whole.hash(), "a load hashes otherwise");
    let (rw, rl) = (run(&mut whole, 80), run(&mut loaded, 80));
    for (t, (w, l)) in rw.iter().zip(&rl).enumerate() {
        ensure!(
            w.1 == l.1,
            "after a load, tick {t} crosses {:?}, not {:?}",
            l.1,
            w.1
        );
        ensure!(w.0 == l.0, "after a load, tick {t} hashes otherwise");
    }
    // A rollback: a checkpoint, eight ticks, a restore, the same eight again.
    let mut sim = sim(args);
    run(&mut sim, 28);
    sim.hold_confirmation();
    let checkpoint = sim.checkpoint();
    let first = run(&mut sim, 8);
    sim.restore(&checkpoint).map_err(|e| e.to_string())?;
    let second = run(&mut sim, 8);
    ensure!(
        first.iter().any(|(_, m)| !m.is_empty()),
        "the eight ticks cross nothing"
    );
    ensure!(
        first == second,
        "after a restore, {:?}, not {:?}",
        second,
        first
    );
    Ok(())
}

#[test]
fn a_tick_run_clip_is_saved_state() {
    check_saved(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_phase_kept_outside_the_component_is_refused() {
    let refused = check_saved(Seeded::PhaseOutside).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("after a"), "{refused}");
}

// ---- 4. Rest ----

/// One tick's work: rows written, rows marked and rows a query considered, and the
/// markers it crossed.
fn rest(entities: u32, playing: u32, seeded: Seeded) -> (u64, u64, u64, usize) {
    let args = Args {
        scene: Scene::Rest,
        seeded,
        entities,
        playing,
        ..Args::default()
    };
    let mut sim = sim(args);
    sim.step(3);
    sim.reset_counters();
    sim.step(1);
    let c = sim.counters();
    (
        c.rows_written(),
        c.rows_marked(),
        c.rows_inspected(),
        heard(&sim).len(),
    )
}

/// The law, stated before the run: a tick writes and marks one row for each run that
/// moves (`k`) and none for a finished one; it considers each entity holding a run at
/// most once (`N`); a world with none moving crosses no marker.
fn check_rest(seeded: Seeded) -> Result<(), String> {
    for n in [1_000, 64_000] {
        for k in [10, 0] {
            let (written, marked, inspected, crossed) = rest(n, k, seeded);
            println!(
                "N = {n}, k = {k}: {written} written, {marked} marked, {inspected} considered"
            );
            if cfg!(debug_assertions) {
                ensure!(
                    written == k as u64,
                    "N = {n}, k = {k}: {written} rows written"
                );
                ensure!(marked == k as u64, "N = {n}, k = {k}: {marked} rows marked");
                ensure!(
                    inspected <= n as u64,
                    "N = {n}, k = {k}: {inspected} rows considered"
                );
            }
            ensure!(k > 0 || crossed == 0, "N = {n}, at rest: {crossed} markers");
        }
    }
    Ok(())
}

#[test]
fn a_world_at_rest_writes_and_marks_nothing() {
    check_rest(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_finished_clip_written_each_tick_is_refused() {
    let refused = check_rest(Seeded::WriteFinished).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("rows written"), "{refused}");
}

// ---- 5. Root motion ----

/// Where an entity driven by `walk`'s root channel (three units along x over its
/// 30 ticks) ends: from `phase`, at `rate`, for `ticks`, facing a quarter turn
/// about z when `turned`.
fn walked(seeded: Seeded, mode: Mode, phase: u32, rate: i32, ticks: u64, turned: bool) -> Vec3 {
    let args = Args {
        scene: Scene::Empty,
        seeded,
        ..Args::default()
    };
    let mut sim = sim(args);
    let rotation = match turned {
        true => Quat::from_axis_angle(Vec3::Z, core::f32::consts::FRAC_PI_2),
        false => Quat::IDENTITY,
    };
    let e = sim.edit(|w| {
        let playing = playing("walk", mode, rate, phase);
        let pose = Pose {
            rotation,
            ..Pose::IDENTITY
        };
        w.spawn((playing, Transform(pose)))
    });
    sim.step(ticks);
    let moved = sim.world().require::<Transform>(e).0.translation;
    moved
}

/// Within this of the channel's total, in units: the sum of a tick's changes in
/// `f32` over at most 90 ticks.
const TOLERANCE: f32 = 1e-4;

fn check_root(seeded: Seeded) -> Result<(), String> {
    let total = Vec3::new(3.0, 0.0, 0.0);
    for (rate, ticks) in [(ONE / 2, 60), (ONE, 30), (2 * ONE, 15)] {
        let moved = walked(seeded, Mode::Once, 0, rate, ticks, false);
        ensure!(
            (moved - total).length() < TOLERANCE,
            "at rate {rate}: moved {moved:?}"
        );
    }
    let back = walked(seeded, Mode::Once, 30 * ONE as u32, -ONE, 30, false);
    ensure!(
        (back + total).length() < TOLERANCE,
        "backward: moved {back:?}"
    );
    // Across a loop's seam: from the middle, one lap; at twice the rate, three.
    let lap = walked(seeded, Mode::Loop, 10 * ONE as u32, ONE, 30, false);
    ensure!(
        (lap - total).length() < TOLERANCE,
        "one lap from the middle: moved {lap:?}"
    );
    let laps = walked(seeded, Mode::Loop, 10 * ONE as u32, 2 * ONE, 45, false);
    ensure!(
        (laps - total * 3.0).length() < 3.0 * TOLERANCE,
        "three laps: moved {laps:?}"
    );
    let turned = walked(seeded, Mode::Once, 0, ONE, 30, true);
    let along_y = Vec3::new(0.0, 3.0, 0.0);
    ensure!(
        (turned - along_y).length() < TOLERANCE,
        "turned: moved {turned:?}"
    );
    Ok(())
}

#[test]
fn root_motion_moves_its_entity_by_the_channel_total() {
    check_root(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_root_motion_that_skips_a_wrap_is_refused() {
    let refused = check_root(Seeded::RootSkipsWrap).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("lap"), "{refused}");
}

#[test]
#[should_panic(expected = "give it a `Transform`")]
fn a_root_channel_on_an_entity_without_a_transform_is_refused() {
    let mut sim = sim(Args {
        scene: Scene::Empty,
        ..Args::default()
    });
    sim.edit(|w| w.spawn(Playing::new(id("walk"), Mode::Loop)));
    sim.step(1);
}

// ---- 9. Presentation writes nothing ----

#[test]
fn a_sampled_flipbook_moves_no_hash() {
    let args = Args {
        flipbook: true,
        ..Args::default()
    };
    let (mut drawn, mut stepped) = (sim(args), sim(args));
    let mut frames = std::collections::BTreeSet::new();
    let settings = Settings::default();
    for _ in 0..60 {
        drawn.advance(1, &settings);
        stepped.step(1);
        assert_eq!(drawn.hash(), stepped.hash(), "at tick {:?}", drawn.tick());
        let first = drawn
            .world()
            .query::<&Playing>()
            .iter()
            .map(|(e, _)| e)
            .next()
            .unwrap();
        frames.insert(drawn.looks().get::<Shown>(first).unwrap().0);
    }
    assert_eq!(frames.into_iter().collect::<Vec<_>>(), [4, 5, 6, 7]);
}

#[test]
fn a_cursor_crosses_the_markers_a_tick_run_crosses() {
    let library = common::library();
    let clip: &Clip = library.clip(id("wave"));
    let mut crossed = 0;
    for (mode, rate) in [
        (Mode::Loop, 3 * ONE / 2),
        (Mode::PingPong, -ONE / 3),
        (Mode::Once, 5 * ONE),
    ] {
        let cursor = Cursor {
            start: Tick(4),
            rate,
            mode,
        };
        let phase = if rate < 0 { 24 * ONE as u32 } else { 0 };
        let mut playing = playing("wave", mode, rate, phase);
        for t in 4..200u64 {
            let (mut ticked, mut drawn) = (Vec::new(), Vec::new());
            playing.step(&library, &mut ticked);
            cursor.markers(clip, (Tick(t), 0.0), (Tick(t + 1), 0.0), &mut drawn);
            assert_eq!(ticked, drawn, "{mode:?} at tick {t}");
            crossed += ticked.len();
            let now = cursor.sample(clip, Tick(t + 1), 0.0).get::<f32>("x");
            assert_eq!(
                now,
                playing.sample(&library, 0.0).get::<f32>("x"),
                "{mode:?} at {t}"
            );
        }
        // Between two samples a tick apart at a phase, the travel is the same.
        let mut halves = Vec::new();
        cursor.markers(clip, (Tick(10), 0.5), (Tick(11), 0.5), &mut halves);
        let mut parts = Vec::new();
        cursor.markers(clip, (Tick(10), 0.5), (Tick(11), 0.0), &mut parts);
        cursor.markers(clip, (Tick(11), 0.0), (Tick(11), 0.5), &mut parts);
        assert_eq!(halves, parts, "{mode:?}");
    }
    assert!(crossed > 30, "the runs crossed {crossed} markers");
}

#[test]
fn cursor_prestart_and_large_ticks_do_not_advance_or_wrap() {
    use exact_game_clips::{Key, Kind};
    let clip = Clip::build("ramp", 10)
        .channel(
            "x",
            Kind::Number,
            vec![Key::linear(0, 0.0f32), Key::linear(10, 100.0f32)],
        )
        .marker(0, "start")
        .finish()
        .unwrap();

    let cursor = Cursor::new(Tick(10));
    assert_eq!(
        cursor.sample(&clip, Tick(5), 0.5).get::<f32>("x"),
        Some(0.0)
    );
    let mut markers = Vec::new();
    cursor.markers(&clip, (Tick(5), 0.0), (Tick(5), 0.5), &mut markers);
    cursor.markers(&clip, (Tick(6), 0.0), (Tick(6), 0.5), &mut markers);
    assert!(markers.is_empty(), "pre-start emitted {markers:?}");

    let once = Cursor {
        start: Tick(0),
        rate: ONE,
        mode: Mode::Once,
    };
    assert_eq!(
        once.sample(&clip, Tick((1u64 << 48) - 1), 0.0)
            .get::<f32>("x"),
        Some(100.0)
    );
    assert_eq!(
        once.sample(&clip, Tick(1u64 << 48), 0.0).get::<f32>("x"),
        Some(100.0)
    );
}
