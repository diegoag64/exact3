mod common;
use common::*;
#[cfg(physics_profile)]
use exact_game_physics_3d::Profile;
use std::time::Instant;
#[cfg(not(debug_assertions))]
fn pages(_: &Sim) -> u64 {
    0
}
#[cfg(debug_assertions)]
fn pages(sim: &Sim) -> u64 {
    let world = sim.world();
    let hot = world.resource::<ManifoldImpulses3D>();
    let cold = world.resource::<ManifoldMetas3D>();
    let work = [
        hot.0.work(),
        hot.0.directory_work(),
        cold.0.work(),
        cold.0.directory_work(),
        world.resource::<TouchingSet>().0.work(),
    ];
    sim.counters().pages_copied()
        + work
            .iter()
            .map(|w| w.counters().pages_copied())
            .sum::<u64>()
}
fn timings(name: &str, mut run: impl FnMut() -> (u128, u64)) -> u128 {
    let mut samples = Vec::new();
    let mut copies = Vec::new();
    for _ in 0..600 {
        let (t, p) = run();
        samples.push(t);
        copies.push(p);
    }
    samples.sort_unstable();
    copies.sort_unstable();
    println!(
        "{name} p50={} ns p95={} ns, page copies p50/p95={}",
        samples[299],
        samples[569],
        if cfg!(debug_assertions) {
            format!("{}/{}", copies[299], copies[569])
        } else {
            "unavailable".into()
        }
    );
    samples[569]
}
#[test]
#[ignore = "native timing fixture"]
fn benchmark() {
    let mut sim = scene();
    sim.edit(|w| {
        resting(w, 8000);
    });
    sim.step(2);
    let capture = timings("checkpoint 8000", || {
        let before = pages(&sim);
        let now = Instant::now();
        let cp = sim.checkpoint();
        let elapsed = now.elapsed().as_nanos();
        std::hint::black_box(cp);
        (elapsed, pages(&sim) - before)
    });
    let cp = sim.checkpoint();
    let idle = timings("idle 8000", || {
        let before = pages(&sim);
        let now = Instant::now();
        sim.step(1);
        (now.elapsed().as_nanos(), pages(&sim) - before)
    });
    drop(cp);
    assert!(
        capture <= 5000 && idle < 200_000,
        "checkpoint and idle p95 budgets"
    );
    let (_, original) = pile("active 20x10x10 four-layer offsets", false);

    let (active, diagonal) = pile("active 20x10x10 diagonal offsets", true);
    check_density(diagonal[0], diagonal[1]);
    check_density(original[0], original[1]);
    if cfg!(physics_profile) {
        return;
    }
    println!("active p95={active} ns, target=12000000 ns");
    // The hourly row is awaited on this line; its record keeps the readings above.
    assert!(
        active <= 12_000_000,
        "spatial active p95 misses its 12000000 ns target"
    );
}

#[test]
#[ignore = "native timing comparison"]
fn diagonal_pile() {
    let (_, minimum) = pile("active 20x10x10 diagonal offsets", true);
    check_density(minimum[0], minimum[1]);
}

fn pile(label: &str, diagonal: bool) -> (u128, [u64; 4]) {
    let mut sim = scene();
    let (floor, boxes) = sim.edit(|w| {
        if diagonal {
            return measured_pile(w);
        }
        w.resource_mut::<PhysicsConfig>().quiet_ticks = u16::MAX.into();
        stack(w, 20, 10, true)
    });
    assert_eq!(boxes.len(), 2000);
    let mut tick = 0;
    let mut minimum = [u64::MAX; 4];
    #[cfg(physics_profile)]
    let mut profiles = Vec::new();
    let mut sample = || {
        let before = pages(&sim);
        let held = sim.checkpoint();
        let start = Instant::now();
        sim.edit(|w| pile_floor(w, floor, tick));
        sim.step(1);
        let elapsed = start.elapsed().as_nanos();
        #[cfg(physics_profile)]
        {
            let (phase, report) = sim.edit(|w| {
                let tier = w.capability_mut::<Physics3D>();
                (tier.take_profile(), tier.last_report())
            });
            if tick >= 120 {
                profiles.push((elapsed, phase, report));
            }
        }
        if tick >= 120 {
            let r = sim.edit(|w| w.capability::<Physics3D>().last_report());
            assert_eq!(r.active_bodies, 2000);
            let observed = [
                r.support_manifolds,
                r.support_points,
                r.scalar_visits,
                r.work.written_rows + r.changed_manifold_rows,
            ];
            for (low, now) in minimum.iter_mut().zip(observed) {
                *low = (*low).min(now)
            }
        }
        tick += 1;
        drop(held);
        (elapsed, pages(&sim) - before)
    };
    for _ in 0..120 {
        sample();
    }
    let active = timings(label, sample);
    #[cfg(physics_profile)]
    print_profile(profiles, ["box", "sphere", "capsule", "hull", "mesh"]);
    println!(
        "{label} minimum support manifolds={} support points={} scalar visits={} changed body and manifold rows={}",
        minimum[0], minimum[1], minimum[2], minimum[3]
    );
    (active, minimum)
}

fn check_density(manifolds: u64, points: u64) {
    assert!(
        manifolds >= 4500 && points >= 16000,
        "active contact density"
    );
}

#[test]
#[should_panic(expected = "active contact density")]
fn seeded_density_shortfall_is_refused() {
    check_density(4500, 15999);
}

/// A box `gap` above a floor, with or without gravity: its report after ten steps.
fn hovering(gap: f32, gravity: bool) -> (u64, u64, u64, u64) {
    let mut sim = scene();
    sim.edit(|w| {
        if !gravity {
            no_gravity(w);
        }
        floor(w);
        body(w, 0., 0.5 + gap, 2, block(0.5, 0.5));
    });
    sim.step(10);
    let r = sim.edit(|w| w.capability::<Physics3D>().last_report());
    (r.manifolds, r.points, r.support_manifolds, r.support_points)
}
#[test]
fn benchmark_density_counts_only_supporting_points() {
    let (manifolds, points, support, _) = hovering(0.01, false);
    assert!(
        manifolds == 1 && points > 0,
        "the open gap keeps a speculative row"
    );
    assert_eq!(support, 0, "an open gap supports nothing");
    let (_, _, support, points) = hovering(0., true);
    assert_eq!(
        (support, points),
        (1, 4),
        "a resting box is supported at four points"
    );
}

#[cfg(physics_profile)]
fn print_profile(mut profiles: Vec<(u128, Profile, StepReport)>, shapes: [&str; 5]) {
    assert_eq!(profiles.len(), 600);
    profiles.sort_unstable_by_key(|p| p.0);
    let (elapsed, profile, report) = &profiles[569];
    profile.check_pile(report.manifolds, report.points, report.work.constraint_rows);
    profile.print(&shapes, *elapsed);
}

#[cfg(physics_profile)]
#[test]
#[ignore = "runs with the pile profile"]
#[should_panic(expected = "velocity pass 0 must account for every coordinate")]
fn benchmark_seeded_skipped_solver_group_is_refused() {
    // The solver skips one group of its first velocity pass and keeps the timer.
    let mut sim = scene();
    sim.edit(|w| {
        stack(w, 2, 2, true);
    });
    sim.step(1);
    let (profile, report) = sim.edit(|w| {
        let tier = w.capability_mut::<Physics3D>();
        (tier.take_profile(), tier.last_report())
    });
    profile.check_pile(report.manifolds, report.points, report.work.constraint_rows);
    let (profile, report) = sim.edit(|w| {
        let tier = w.capability_mut::<Physics3D>();
        tier.seed_skip_solver_group();
        step(w).unwrap();
        let tier = w.capability_mut::<Physics3D>();
        (tier.take_profile(), tier.last_report())
    });
    profile.check_pile(report.manifolds, report.points, report.work.constraint_rows);
}
