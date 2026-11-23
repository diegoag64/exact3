//! Checks 6, 7 and 8: a crossfade, blend spaces, the spring and the tween.

mod common;

use common::{id, library, playing, sim, Args, Scene, Seeded};
use exact_game_clips::{
    fade, sample, Blending, ClipId, Ease, Fading, Library, Mode, Playing, Retarget, SpaceId,
    Spring, ONE,
};
use exact_game_core::math::{sin, Vec2, Vec3};
use exact_game_core::{Curve, Sim, Tick, Track};

// ---- 6. Crossfade ----

fn check_crossfade(seeded: Seeded) -> Result<(), String> {
    let mut sim = sim(Args {
        scene: Scene::Empty,
        seeded,
        ..Args::default()
    });
    let e = sim.edit(|w| {
        let e = w.spawn(Playing::new(id("walk"), Mode::Loop));
        w.insert(e, exact_game_core::Transform(Default::default()));
        e
    });
    sim.step(7);
    sim.edit(|w| {
        let to = playing("run", Mode::Loop, 3 * ONE / 2, 0);
        fade(w, e, to, 12, Ease::InOut)
    });
    let read = |sim: &Sim| {
        let w = sim.world();
        (*w.require::<Playing>(e), *w.require::<Fading>(e))
    };
    let (mut playing, mut fading) = read(&sim);
    ensure!(
        fading.elapsed == 0 && fading.ticks == 12,
        "the fade starts at {fading:?}"
    );
    for t in 1..=12 {
        sim.step(1);
        let (now, faded) = read(&sim);
        ensure!(
            now.phase() != playing.phase(),
            "tick {t}: the second run stands still"
        );
        ensure!(
            faded.from.phase() != fading.from.phase(),
            "tick {t}: the first run stands still"
        );
        let [a, b] = faded.weights();
        ensure!((a + b - 1.0).abs() <= 1e-6, "tick {t}: weights {a} and {b}");
        let library = sim.world().resource::<Library>();
        for phase in [0.0, 0.5] {
            let mixed = faded.sample(&library, &now, phase);
            let sum: f32 = mixed.entries().map(|(_, _, w)| w).sum();
            ensure!(
                (sum - 1.0).abs() <= 1e-6,
                "tick {t}+{phase}: weights sum to {sum}"
            );
        }
        (playing, fading) = (now, faded);
    }
    ensure!(fading.done(), "the fade has not ended: {fading:?}");
    let library = sim.world().resource::<Library>();
    let (alone, mixed) = (
        playing.sample(&library, 0.0),
        fading.sample(&library, &playing, 0.0),
    );
    ensure!(
        mixed.get::<f32>("x") == alone.get::<f32>("x"),
        "at the end, x differs"
    );
    ensure!(
        mixed.get::<Vec3>("root") == alone.get::<Vec3>("root"),
        "at the end, root differs"
    );
    drop(library);
    // A finished fade stays as it ended.
    sim.step(1);
    ensure!(read(&sim).1 == fading, "a finished fade changed");
    Ok(())
}

#[test]
fn a_crossfade_advances_both_runs_and_ends_on_the_second() {
    check_crossfade(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_first_clip_frozen_at_the_fade_start_is_refused() {
    let refused = check_crossfade(Seeded::FadeFreezesFirst).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("first run stands still"), "{refused}");
}

#[test]
fn a_mid_fade_mix_is_both_clips_by_their_weights() {
    let library = library();
    let fading = Fading {
        from: playing("walk", Mode::Loop, ONE, 6 * ONE as u32),
        elapsed: 3,
        ticks: 12,
        ease: Ease::Linear,
    };
    let to = playing("run", Mode::Loop, ONE, 4 * ONE as u32);
    let [a, b] = fading.weights();
    assert_eq!([a, b], [0.75, 0.25]);
    let x = fading.sample(&library, &to, 0.0).get::<f32>("x").unwrap();
    let want = 0.75 * (6.0 / 30.0) + 0.25 * (4.0 / 20.0);
    assert!((x - want).abs() < 1e-6, "{x} {want}");
}

// ---- 7. Blend spaces ----

fn check_spaces(seeded: Seeded) -> Result<(), String> {
    let library = common::seeded(library(), seeded);
    let (gait, plane) = (SpaceId::of("gait"), SpaceId::of("plane"));
    let weights = |space, p| {
        let w = library.weights(space, p).unwrap();
        let entries: Vec<(ClipId, f32)> = (0..3).map(|i| (w.clips[i], w.weights[i])).collect();
        entries
            .into_iter()
            .filter(|e| e.1 != 0.0)
            .collect::<Vec<_>>()
    };
    // At a clip's own point, that clip alone; and a blend there samples as it does.
    for (p, clip) in [(0.0, "idle"), (1.0, "walk"), (2.0, "run")] {
        ensure!(weights(gait, [p, 0.0]) == [(id(clip), 1.0)], "gait at {p}");
    }
    for (p, clip) in [
        ([0.0, 0.0], "short"),
        ([1.0, 0.0], "middle"),
        ([0.0, 1.0], "long"),
        ([1.0, 1.0], "walk"),
    ] {
        ensure!(weights(plane, p) == [(id(clip), 1.0)], "plane at {p:?}");
    }
    let mut blending = Blending::new(gait, [1.0, 0.0]);
    blending.seek(1 << 30);
    let x = blending.sample(&library, 0.0).get::<f32>("x");
    ensure!(
        x == sample(library.clip(id("walk")), 7, 0.5).get::<f32>("x"),
        "walk alone: {x:?}"
    );
    // Between two points, by distance.
    let between = weights(gait, [1.25, 0.0]);
    ensure!(
        between == [(id("walk"), 0.75), (id("run"), 0.25)],
        "gait at 1.25: {between:?}"
    );
    let edge = weights(plane, [0.5, 0.0]);
    ensure!(
        edge == [(id("short"), 0.5), (id("middle"), 0.5)],
        "plane at (0.5, 0): {edge:?}"
    );
    // Never negative, summing to one, over a grid that reaches outside both spaces.
    for i in -40..=120 {
        let x = i as f32 * 0.025;
        for j in -40..=80 {
            let y = j as f32 * 0.025;
            let w = library.weights(plane, [x, y]).unwrap().weights;
            ensure!(w.iter().all(|w| *w >= 0.0), "plane at ({x}, {y}): {w:?}");
            let sum: f32 = w.iter().sum();
            ensure!(
                (sum - 1.0).abs() <= 1e-5,
                "plane at ({x}, {y}) sums to {sum}"
            );
        }
        let w = library.weights(gait, [x * 2.0, 0.0]).unwrap().weights;
        ensure!(w.iter().all(|w| *w >= 0.0), "gait at {}: {w:?}", x * 2.0);
        ensure!(
            (w.iter().sum::<f32>() - 1.0).abs() <= 1e-5,
            "gait at {}",
            x * 2.0
        );
    }
    Ok(())
}

#[test]
fn blend_space_weights_are_by_segment_and_triangle() {
    check_spaces(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_weights_extrapolated_outside_the_triangles_are_refused() {
    let refused = check_spaces(Seeded::Extrapolates).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("plane at ("), "{refused}");
}

/// Phases stay synchronized as fractions of each clip's length, for 1,000 ticks of a
/// parameter that moves across a space of clips 20, 30 and 50 ticks long; and a
/// blend's cycle lasts its clips' lengths weighted.
fn check_sync(seeded: Seeded) -> Result<(), String> {
    let mut sim = sim(Args {
        scene: Scene::Empty,
        seeded,
        ..Args::default()
    });
    let blending = Blending::new(SpaceId::of("plane"), [0.0, 0.0]);
    let e = sim.edit(|w| w.spawn((blending, exact_game_core::Transform(Default::default()))));
    for t in 0..1_000u32 {
        let param = [
            0.5 + 0.5 * sin(t as f32 * 0.013),
            0.5 + 0.5 * sin(t as f32 * 0.007),
        ];
        sim.edit(|w| w.require_mut::<Blending>(e).param = param);
        sim.step(1);
        let w = sim.world();
        let blending = *w.require::<Blending>(e);
        let library = w.resource::<Library>();
        let fraction = blending.fraction() as f64 / 4_294_967_296.0;
        for (clip, time, weight) in blending.sample(&library, 0.0).entries() {
            let of = time as f64 / clip.length() as f64;
            let apart = (of - fraction).abs().min(1.0 - (of - fraction).abs());
            ensure!(
                apart < 1e-4,
                "tick {t}: `{}` (weight {weight}) at {of}, not {fraction}",
                clip.name()
            );
        }
    }
    // Half `short` (20 ticks) and half `middle` (30): a cycle is 25 ticks.
    let half = Blending::new(SpaceId::of("plane"), [0.5, 0.0]);
    sim.edit(|w| *w.require_mut::<Blending>(e) = half);
    let fraction = |sim: &Sim| {
        let blending = *sim.world().require::<Blending>(e);
        blending.fraction() as f64 / 4_294_967_296.0
    };
    sim.step(10);
    ensure!(
        (fraction(&sim) - 0.4).abs() < 1e-4,
        "after 10 ticks of 25, at {}",
        fraction(&sim)
    );
    sim.step(15);
    let apart = fraction(&sim).min(1.0 - fraction(&sim));
    ensure!(
        apart < 1e-4,
        "after 25 ticks of a 25-tick cycle, at {}",
        fraction(&sim)
    );
    Ok(())
}

#[test]
fn blend_space_phases_stay_synchronized() {
    check_sync(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_blend_whose_clips_share_a_time_is_refused() {
    let refused = check_sync(Seeded::BlendByTime).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("tick"), "{refused}");
}

// ---- 8. Spring and tween ----

const HZ: u32 = 60;

/// The spring's displacement and velocity by a fourth-order integration in `f64`,
/// a hundred steps a tick.
fn integrated(s: &Spring, ticks: u32) -> (f64, f64) {
    let (k, c, m) = (s.stiffness as f64, s.damping as f64, s.mass as f64);
    let (mut x, mut v) = ((s.value - s.target) as f64, s.velocity as f64);
    let dt = 1.0 / (HZ as f64 * 100.0);
    let a = |x: f64, v: f64| -(k * x + c * v) / m;
    for _ in 0..ticks * 100 {
        let (k1x, k1v) = (v, a(x, v));
        let (k2x, k2v) = (
            v + 0.5 * dt * k1v,
            a(x + 0.5 * dt * k1x, v + 0.5 * dt * k1v),
        );
        let (k3x, k3v) = (
            v + 0.5 * dt * k2v,
            a(x + 0.5 * dt * k2x, v + 0.5 * dt * k2v),
        );
        let (k4x, k4v) = (v + dt * k3v, a(x + dt * k3x, v + dt * k3v));
        x += dt / 6.0 * (k1x + 2.0 * k2x + 2.0 * k3x + k4x);
        v += dt / 6.0 * (k1v + 2.0 * k2v + 2.0 * k3v + k4v);
    }
    (x, v)
}

/// The three regimes: under-damped, critically damped and over-damped.
fn springs() -> [Spring; 3] {
    let at = |k, c| Spring {
        velocity: 3.0,
        target: 1.0,
        ..Spring::new(2.0, k, c, 1.0)
    };
    [at(170.0, 10.0), at(100.0, 20.0), at(100.0, 50.0)]
}

/// Within this of a fine integration, in units of a displacement that starts at one.
const SPRING_TOLERANCE: f64 = 1e-4;

/// How a check reads a spring: its value and velocity at a tick and a phase.
type Reads = dyn Fn(&Spring, u64, f32) -> (f32, f32);

fn check_spring(read: &Reads) -> Result<(), String> {
    for (regime, spring) in ["under", "critical", "over"].iter().zip(springs()) {
        for tick in [0, 1, 7, 30, 61, 240] {
            let (x, v) = integrated(&spring, tick);
            let (value, velocity) = read(&spring, tick as u64, 0.0);
            let (dx, dv) = ((value - spring.target) as f64 - x, velocity as f64 - v);
            ensure!(
                dx.abs() < SPRING_TOLERANCE,
                "{regime} at {tick}: off by {dx}"
            );
            ensure!(
                dv.abs() < 10.0 * SPRING_TOLERANCE,
                "{regime} at {tick}: velocity off by {dv}"
            );
        }
        // The value at tick 600 is the same bits read after every tick before it, and
        // alone.
        (1..600).for_each(|t| {
            read(&spring, t, 0.0);
        });
        let (a, b) = (read(&spring, 600, 0.0).0, spring.at(Tick(600), 0.0, HZ).0);
        ensure!(
            a.to_bits() == b.to_bits(),
            "{regime}: at 600, {a} after every tick, {b} alone"
        );
        // A retarget at a tick and a phase is continuous in value and velocity.
        let mut moved = spring;
        let before = read(&moved, 30, 0.25);
        moved.retarget(Tick(30), 0.25, -4.0, HZ);
        let after = read(&moved, 30, 0.25);
        ensure!(
            (before.0 - after.0).abs() < 1e-5,
            "{regime}: a retarget jumps {before:?} to {after:?}"
        );
        ensure!(
            (before.1 - after.1).abs() < 1e-4,
            "{regime}: a retarget jumps {before:?} to {after:?}"
        );
        let settled = read(&moved, 30 + 60 * 20, 0.0).0;
        ensure!(
            (settled + 4.0).abs() < 1e-3,
            "{regime}: settles at {settled}"
        );
    }
    Ok(())
}

#[test]
fn the_spring_is_closed_form_in_all_three_regimes() {
    check_spring(&|s, tick, phase| s.at(Tick(tick), phase, HZ)).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_spring_that_steps_from_its_start_is_refused() {
    let steps = |s: &Spring, tick, phase| s.at_seeded(Tick(tick), phase, HZ, Seeded::SpringSteps);
    let refused = check_spring(&steps).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("off by"), "{refused}");
}

fn check_tween(seeded: Seeded) -> Result<(), String> {
    let number = Track {
        value: 0.0f32,
        target: 10.0,
        start: Tick(0),
        ticks: 20,
        curve: Curve::EaseInOut,
    };
    for (now, phase) in [(8, 0.5), (0, 0.0), (19, 0.75), (25, 0.0)] {
        let before = number.at(Tick(now), phase);
        let moved = common::retarget(&number, Tick(now), phase, -5.0, 10, seeded);
        let after = moved.at(Tick(now), phase);
        ensure!(
            (before - after).abs() < 1e-5,
            "a retarget at {now}+{phase} jumps {before} to {after}"
        );
        let end = moved.at(Tick(now + 11), 0.0);
        ensure!((end + 5.0).abs() < 1e-5, "it ends at {end}, not its target");
    }
    let vector = Track {
        value: Vec2::new(1.0, 2.0),
        target: Vec2::new(-3.0, 4.0),
        start: Tick(5),
        ticks: 12,
        curve: Curve::Linear,
    };
    let before = vector.at(Tick(9), 0.25);
    let after = vector.retarget(Tick(9), 0.25, Vec2::ZERO, 6);
    let after = after.map_err(|e| e.0)?.at(Tick(9), 0.25);
    ensure!(
        (before - after).length() < 1e-5,
        "a vector's retarget jumps"
    );
    Ok(())
}

#[test]
fn a_tween_retargeted_in_flight_is_continuous() {
    check_tween(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_tween_that_restarts_from_its_old_start_is_refused() {
    let refused = check_tween(Seeded::TweenFromStart).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("jumps"), "{refused}");
}
