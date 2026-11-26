mod common;
use exact_game_core::math::{Pose, Vec3};
use exact_game_fx::{definition::*, *};

fn pose(x: u64) -> Pose {
    Pose {
        translation: Vec3::new(x as f32, 0.0, 0.0),
        ..Pose::IDENTITY
    }
}
fn sampled(end: u64) -> Ring {
    let mut ring = Ring::new(6);
    for t in 0..=end {
        ring.sample(Tick(t), Tick(t.saturating_sub(1)), pose(t), 65536, false);
    }
    ring
}
fn restored_births(mut ring: Ring, target: u64) {
    assert_eq!(ring.restore(Some(Tick(target))), Restored::Retained);
    for t in target - 5..=target {
        assert_eq!(
            ring.birth(Tick(t), 0, pose(target), 0),
            (pose(t), 65536),
            "live birth {t}"
        );
    }
}
#[test]
fn restore_to_twelve_after_twenty_keeps_birth_seven() {
    restored_births(sampled(20), 12);
}
#[test]
fn restore_at_depth_after_two_wraps_keeps_every_live_birth() {
    let end = Ring::new(6).capacity() as u64 * 2 + 20;
    restored_births(sampled(end), end - 16);
}
#[test]
fn past_the_horizon_resets_and_keeps_the_restore_base() {
    let end = Ring::new(6).capacity() as u64 * 2 + 20;
    let mut ring = sampled(end);
    let horizon = ring.earliest_restore();
    assert_eq!(horizon, Tick(end - 16));
    assert_eq!(ring.restore(Some(Tick(horizon.0 - 1))), Restored::Reset);
    assert!(ring.base().is_none());
    let t = horizon.0 - 1;
    ring.sample(Tick(t), Tick(t), pose(t), 65536, false);
    ring.sample(Tick(t + 1), Tick(t), pose(999), 0, false);
    for birth in t - 5..t {
        assert_eq!(ring.birth(Tick(birth), 255, pose(999), 0), (pose(t), 65536));
    }
    assert_eq!(ring.birth(Tick(t + 1), 0, pose(999), 0), (pose(999), 0));
}
#[test]
fn a_deep_restore_uses_the_same_birth_base_as_a_load() {
    let mut ring = Ring::new(36);
    for t in 0..=200 {
        ring.sample(Tick(t), Tick(t.saturating_sub(1)), pose(t), 32768, false);
    }
    assert_eq!(ring.restore(Some(Tick(50))), Restored::Reset);
    loaded_birth(ring, false);
}
#[test]
fn restores_cannot_move_the_horizon_into_overwritten_history() {
    let mut ring = sampled(100);
    assert_eq!(ring.restore(Some(Tick(84))), Restored::Retained);
    assert_eq!(ring.earliest_restore(), Tick(84));
    assert_eq!(ring.restore(Some(Tick(83))), Restored::Reset);
}
#[test]
fn a_long_gap_keeps_the_committed_anchor_after_fills_are_abandoned() {
    let mut ring = sampled(20);
    ring.sample(Tick(200), Tick(199), pose(200), 0, false);
    assert_eq!(ring.restore(Some(Tick(190))), Restored::Retained);
    ring.sample(Tick(190), Tick(190), pose(20), 65536, false);
    assert_eq!(
        ring.birth(Tick(185), 128, pose(20), 65536),
        (pose(20), 65536)
    );
    ring.sample(Tick(191), Tick(190), pose(191), 0, false);
    assert_eq!(ring.birth(Tick(185), 128, pose(191), 0), (pose(20), 65536));
}
fn loaded_birth(mut ring: Ring, drop_base: bool) {
    ring.sample(Tick(50), Tick(50), pose(0), 65536, false);
    if drop_base {
        ring.restore(None);
    }
    let table = Table::build(
        &[Named::new(
            "load",
            Effect::burst(1).life(36).world().definition(),
        )],
        60,
        1,
    )
    .unwrap();
    let owner = common::owner();
    for t in 51..76 {
        ring.sample(Tick(t), Tick(t - 1), pose(t - 50), 0, false);
        let look = Emit::burst(Id(0)).at(Tick(40)).density(0.0);
        let particle = Particles {
            effect: table.effect(Id(0)).unwrap(),
            look: &look.now,
            owner: &owner,
            pose: pose(t - 50),
            ring: Some(&ring),
            dimensions: 3,
        }
        .at(
            0,
            Time {
                tick: Tick(t),
                phase: 128,
            },
        )
        .unwrap();
        assert_eq!(
            particle.map(|p| p.position),
            Some(Vec3::ZERO),
            "load keeps birth pose and density at {t}"
        );
    }
}
#[test]
fn load_at_fifty_keeps_birth_forty_after_motion_and_zero_density() {
    loaded_birth(Ring::new(36), false);
}
#[test]
fn three_point_trail_restored_to_second_keeps_its_first() {
    let mut trail = TrailPoints::new(TrailEffect::points(3).life(6));
    for t in 1..=4 {
        trail.sample(Tick(t), pose(t), false);
    }
    trail.restore(Some(Tick(2)));
    assert_eq!(
        trail.points().map(|p| p.tick).collect::<Vec<_>>(),
        [Tick(1), Tick(2)]
    );
}
#[test]
fn trail_horizon_preserves_the_visible_window_and_deeper_restores_reset() {
    let mut trail = TrailPoints::new(TrailEffect::points(3).life(6));
    for t in 0..=100 {
        trail.sample(Tick(t), pose(t), false);
    }
    assert_eq!(trail.earliest_restore(), Tick(84));
    let mut deep = trail.clone();
    assert_eq!(trail.restore(Some(Tick(84))), Restored::Retained);
    assert_eq!(
        trail.points().map(|p| p.tick).collect::<Vec<_>>(),
        [Tick(82), Tick(83), Tick(84)]
    );
    assert_eq!(deep.restore(Some(Tick(83))), Restored::Reset);
    assert_eq!(deep.points().count(), 0);
    deep.sample(Tick(83), pose(83), false);
    deep.sample(Tick(84), pose(84), false);
    assert_eq!(deep.base().unwrap().pose, pose(83));
    assert_eq!(deep.restore(None), Restored::Reset);
    assert!(deep.base().is_none());
}
#[test]
fn the_table_build_sets_one_depth_for_particles_and_trails() {
    let rows = [
        Named::new("rain", Effect::rate(4800.0).life(36).definition()),
        Named::new("trail", TrailEffect::points(3).life(6).definition()),
    ];
    for depth in [0, 16, 64] {
        let table = Table::build_with(
            &rows,
            60,
            1,
            Build {
                restore_depth: depth,
            },
        )
        .unwrap();
        let mut ring = table.ring(Id(0)).unwrap();
        let mut trail = table.trail_points(Id(1)).unwrap();
        assert_eq!(
            ring.capacity(),
            (38u32 + u32::from(depth)).next_power_of_two() as usize
        );
        for t in 0..=100 {
            ring.sample(Tick(t), Tick(t.saturating_sub(1)), pose(t), 65536, false);
            trail.sample(Tick(t), pose(t), false);
        }
        assert_eq!(ring.earliest_restore(), Tick(100 - u64::from(depth)));
        assert_eq!(trail.earliest_restore(), ring.earliest_restore());
    }
}

fn crossover(motion: impl Fn(f32, f32, f32, f32, f32) -> f32) {
    for switch in [0.0625, 1.0] {
        let age = 3599.0 / 60.0;
        for drag in [switch / age - 0.00000001, switch / age + 0.00000001] {
            for (velocity, gravity) in [(2.0, 0.0), (0.0, 1.0)] {
                let (mut x, mut v) = (0.0, f64::from(velocity));
                let dt = f64::from(age) / 100000.0;
                for _ in 0..100000 {
                    let a = f64::from(gravity) - f64::from(drag) * v;
                    x += (v + a * dt * 0.5) * dt;
                    v += (f64::from(gravity) - f64::from(drag) * (v + a * dt * 0.5)) * dt;
                }
                let error = (f64::from(motion(0.0, velocity, gravity, drag, age)) - x).abs();
                eprintln!("crossover x={switch} gravity={gravity} error={error}");
                assert!(error < 0.0002, "motion crossover error {error}");
            }
        }
    }
}
#[test]
fn longest_life_motion_and_gravity_meet_at_the_crossover() {
    crossover(fx_motion);
}
#[test]
fn consecutive_phase_readings_do_not_reverse_at_either_switch() {
    for boundary in [0.0625, 1.0] {
        for drag in [boundary / (3599.0 / 60.0), 1.0 / 512.0] {
            for (v, g) in [(2.0, 0.0), (0.0, 1.0)] {
                let step = ((boundary / drag) * 60.0 * 256.0) as u32;
                let mut previous = 0.0;
                for s in step - 8..=step + 8 {
                    let next = fx_motion(0.0, v, g, drag, s as f32 / (60.0 * 256.0));
                    assert!(next >= previous, "motion reverses at a branch");
                    previous = next;
                }
            }
        }
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "load keeps birth")]
fn seeded_fallback_dropped_at_next_sample_is_refused() {
    loaded_birth(Ring::new(36), true);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "motion crossover")]
fn seeded_three_term_series_is_refused() {
    crossover(|o, v, g, d, t| {
        let x = d * t;
        let a = t * (1.0 - x / 2.0 + x * x / 6.0);
        let b = t * t * (0.5 - x / 6.0 + x * x / 24.0);
        o + v * a + g * b
    });
}
