mod common;
use common::*;
use exact_game_core::math::{Pose, Vec3};
use exact_game_fx::{definition::*, *};

fn slot_reference(row: &Compiled, look: &Generation, slot: u32, time: Time) -> Option<(u32, u32)> {
    let start = u128::from(look.since.0) * 256 + u128::from(look.phase);
    let displayed = u128::from(time.tick.0) * 256 + u128::from(time.phase);
    let offset = if look.burst {
        0
    } else {
        (slot / row.m) * row.q + (slot % row.m) * row.q / row.m
    };
    let moved = displayed.checked_sub(start + u128::from(offset))?;
    let age = if look.burst {
        moved
    } else {
        moved % u128::from(row.period)
    };
    let birth = displayed - age;
    if look.until.is_some_and(|t| birth >= u128::from(t.0) * 256) || age >= u128::from(row.period) {
        return None;
    }
    Some((
        age as u32,
        if look.burst {
            0
        } else {
            (moved / u128::from(row.period)) as u32
        },
    ))
}

#[test]
fn law4_named_moments_follow_wide_integer_births() {
    for effect in [Effect::burst(24), Effect::rate(40.0), Effect::rate(4800.0)] {
        let table = Table::build(
            &[Named::new(
                "moment",
                effect.life(36).picture(2, 4).definition(),
            )],
            60,
            6,
        )
        .unwrap();
        let row = table.effect(Id(0)).unwrap();
        for since in [0, (1 << 32) - 3, (1 << 40) + 91] {
            for phase in [0, 128, 255] {
                let mut look = if effect.count == 0 {
                    Emit::stream(Id(0))
                } else {
                    Emit::burst(Id(0))
                };
                look = look.since(Tick(since)).phase(phase);
                for end in [None, Some(Tick(since + 20))] {
                    look.now.until = end;
                    for elapsed in [
                        0,
                        1,
                        18,
                        19,
                        20,
                        35,
                        36,
                        u64::from(row.period / 256),
                        1 << 32,
                        1 << 40,
                    ] {
                        for sub in [0, 127, 128, 255] {
                            let time = Time {
                                tick: Tick(since + elapsed),
                                phase: sub,
                            };
                            let who = owner();
                            let particles = Particles {
                                effect: row,
                                look: &look.now,
                                owner: &who,
                                pose: Pose::IDENTITY,
                                ring: None,
                                dimensions: 3,
                            };
                            for slot in 0..row.slots {
                                let expected = slot_reference(row, &look.now, slot, time);
                                let actual = particles.at(slot, time).unwrap();
                                assert_eq!(
                                    actual.is_some(),
                                    expected.is_some(),
                                    "slot {slot} at {time:?}"
                                );
                                if let (Some(p), Some((age, generation))) = (actual, expected) {
                                    assert_eq!(p.generation, generation);
                                    assert_eq!(
                                        u128::from(p.birth.0) * 256 + u128::from(p.phase),
                                        u128::from(time.tick.0) * 256 + u128::from(sub)
                                            - u128::from(age)
                                    );
                                    assert_eq!(p.frame, 2 + (age * 4 / (36 * 256)).min(3));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn law5_reach_contains_every_shape_at_two_extents() {
    for shape in 0..4 {
        let mut effect = table(128).effect(Id(0)).unwrap().effect;
        effect.shape.kind = shape;
        let table = Table::build(&[Named::new("reach", effect.definition())], 60, 8).unwrap();
        for extent in [1.0, 8.0] {
            let look = Emit::burst(Id(0)).extent(extent);
            let who = owner();
            let particles = Particles {
                effect: table.effect(Id(0)).unwrap(),
                look: &look.now,
                owner: &who,
                pose: Pose::IDENTITY,
                ring: None,
                dimensions: 3,
            };
            let reach = particles.effect.reach(extent);
            for tick in 0..44 {
                for slot in 0..128 {
                    if let Some(p) = particles
                        .at(
                            slot,
                            Time {
                                tick: Tick(tick),
                                phase: 128,
                            },
                        )
                        .unwrap()
                    {
                        for (value, limit) in [p.position.x, p.position.y, p.position.z]
                            .into_iter()
                            .zip(reach)
                        {
                            assert!(value.abs() <= limit);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn law15_density_belongs_to_birth_and_extent_moves_only_origins() {
    let e = Effect::rate(600.0).sphere(2.0).life(16).speed(2.0, 4.0);
    let table = Table::build(&[Named::new("density", e.definition())], 60, 1).unwrap();
    let mut ring = Ring::new(16);
    for tick in 0..=24 {
        ring.sample(
            Tick(tick),
            Tick(tick.saturating_sub(1)),
            Pose::IDENTITY,
            65536 - (tick.min(16) as u32 * 3072),
            false,
        );
    }
    let who = owner();
    let small = Emit::stream(Id(0)).density(0.25);
    let large = small.clone().extent(2.0);
    let particles = |look| Particles {
        effect: table.effect(Id(0)).unwrap(),
        look,
        owner: &who,
        pose: Pose::IDENTITY,
        ring: Some(&ring),
        dimensions: 3,
    };
    for slot in 0..particles(&small.now).effect.slots {
        let time = Time {
            tick: Tick(24),
            phase: 128,
        };
        let (age, generation) =
            slot_reference(particles(&small.now).effect, &small.now, slot, time).unwrap();
        let birth = (24 * 256 + 128 - age) / 256;
        let draw = fx_draw(small.now.seed_word(&who), slot, generation, 0);
        let expected = (draw >> 16) < 65536 - birth.min(16) * 3072;
        let a = particles(&small.now).at(slot, time).unwrap();
        assert_eq!(a.is_some(), expected);
        if let Some(a) = a {
            let b = particles(&large.now).at(slot, time).unwrap().unwrap();
            assert_eq!(a.velocity, b.velocity);
            assert_eq!(a.size, b.size);
            let r = |c| fx_fraction(fx_draw(small.now.seed_word(&who), slot, generation, c));
            let origin = Vec3::new(
                fx_origin(1, 0, 3, 2.0, 2.0, 2.0, r(2), r(3), r(4)),
                fx_origin(1, 1, 3, 2.0, 2.0, 2.0, r(2), r(3), r(4)),
                fx_origin(1, 2, 3, 2.0, 2.0, 2.0, r(2), r(3), r(4)),
            );
            assert!((b.position - a.position - origin).length() < 0.00001);
        }
    }
}

#[test]
fn particle_bits_have_one_architecture_pin() {
    assert_eq!(digest(), PINNED_DIGEST);
}

pub const PINNED_DIGEST: u64 = 0x89cfa4cc9ce34682;

fn scaled_velocity() -> Vec3 {
    let table = Table::build(
        &[Named::new(
            "scale",
            Effect::burst(1).life(120).speed(2.0, 2.0).definition(),
        )],
        60,
        1,
    )
    .unwrap();
    let look = Emit::burst(Id(0));
    let who = owner();
    let pose = Pose {
        scale: Vec3::new(2.0, 3.0, 4.0),
        ..Pose::IDENTITY
    };
    let p = Particles {
        effect: table.effect(Id(0)).unwrap(),
        look: &look.now,
        owner: &who,
        pose,
        ring: None,
        dimensions: 3,
    }
    .at(
        0,
        Time {
            tick: Tick(60),
            phase: 0,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(p.position, Vec3::new(0.0, 6.0, 0.0));
    p.velocity
}
fn velocity_check(velocity: Vec3) {
    assert_eq!(
        velocity,
        Vec3::new(0.0, 6.0, 0.0),
        "velocity uses the pose linear transform"
    );
}
#[test]
fn velocity_uses_the_same_pose_scale_as_position() {
    velocity_check(scaled_velocity());
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "velocity uses the pose linear transform")]
fn seeded_velocity_without_pose_scale_is_refused() {
    velocity_check(scaled_velocity() / 3.0);
}

fn boundary_reach_check(bound: f32) {
    let table = Table::build(
        &[Named::new(
            "boundary",
            Effect::burst(1)
                .life(3600)
                .speed(1.0, 1.0)
                .drag(1.0 / 960.0)
                .size(0.0, 0.0)
                .definition(),
        )],
        60,
        1,
    )
    .unwrap();
    let look = Emit::burst(Id(0));
    let who = owner();
    let p = Particles {
        effect: table.effect(Id(0)).unwrap(),
        look: &look.now,
        owner: &who,
        pose: Pose::IDENTITY,
        ring: None,
        dimensions: 3,
    }
    .at(
        0,
        Time {
            tick: Tick(3599),
            phase: 255,
        },
    )
    .unwrap()
    .unwrap();
    assert!(
        p.position.y <= bound,
        "reach contains the series boundary: {} > {bound}",
        p.position.y
    );
}
#[test]
fn reach_contains_motion_at_the_series_boundary() {
    let table = Table::build(
        &[Named::new(
            "boundary",
            Effect::burst(1)
                .life(3600)
                .speed(1.0, 1.0)
                .drag(1.0 / 960.0)
                .size(0.0, 0.0)
                .definition(),
        )],
        60,
        1,
    )
    .unwrap();
    boundary_reach_check(table.effect(Id(0)).unwrap().reach(1.0)[1]);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "reach contains the series boundary")]
fn seeded_shortened_life_reach_at_the_series_boundary_is_refused() {
    boundary_reach_check(fx_a(1.0 / 960.0, 59.0));
}

#[test]
fn reach_is_the_drag_free_envelope_even_under_heavy_drag() {
    let table = Table::build(
        &[Named::new(
            "reach",
            Effect::burst(1)
                .life(3600)
                .speed(1.0, 1.0)
                .drag(4.0)
                .size(0.0, 0.0)
                .definition(),
        )],
        60,
        1,
    )
    .unwrap();
    let bound = table.effect(Id(0)).unwrap().reach(1.0)[1];
    assert_eq!(bound, 60.0);
    assert_eq!(bound / fx_a(4.0, 60.0), 240.0);
}
