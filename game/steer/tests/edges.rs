//! Edge-case acceptance checks and seeded refusals: blend limits, swept avoidance,
//! finite inputs, caller filter preservation, pure wander, and crowded-cell metering
//! (LLP 1177.010 W1, W10).

#[cfg(debug_assertions)]
use exact_game_core::engine::EngineKey;
use exact_game_core::math::{cos, sin, Pose, Quat, Vec3};
#[cfg(debug_assertions)]
use exact_game_core::{data, Capability, Cost};
use exact_game_core::{Entity, Game, Identity, Input, Registration, Sim, Transform, World};
use exact_game_spatial::{self as spatial, Extent, Filter, Grid, Layers};
use exact_game_steer::{
    arrive, avoid, blend_priority, blend_weighted, evade, flee, follow, pursue, school_each, seek,
    wander, Limits, Plane, SchoolRule, Steer, UNIT_TOLERANCE,
};
#[cfg(debug_assertions)]
use exact_game_steer::{school_each_counted, Fault};
use std::panic::{catch_unwind, AssertUnwindSafe};

fn pose(translation: Vec3, rotation: Quat) -> Pose {
    Pose {
        translation,
        rotation,
        scale: Vec3::ONE,
    }
}

fn step_pose(mut p: Pose, s: Steer, dt: f32) -> Pose {
    p.translation += s.velocity * dt;
    p.rotation = s.facing;
    p
}

fn steer_bits(s: Steer) -> [u32; 7] {
    [
        s.velocity.x.to_bits(),
        s.velocity.y.to_bits(),
        s.velocity.z.to_bits(),
        s.facing.x.to_bits(),
        s.facing.y.to_bits(),
        s.facing.z.to_bits(),
        s.facing.w.to_bits(),
    ]
}

fn check_finite_unit(s: Steer, label: &str) -> Result<(), String> {
    let vf = s.velocity.x.is_finite() && s.velocity.y.is_finite() && s.velocity.z.is_finite();
    if !vf {
        return Err(format!("{label}: non-finite velocity {:?}", s.velocity));
    }
    let q = s.facing;
    let qf = q.x.is_finite() && q.y.is_finite() && q.z.is_finite() && q.w.is_finite();
    if !qf {
        return Err(format!("{label}: non-finite facing {q:?}"));
    }
    let (x, y, z, w) = (
        f64::from(q.x),
        f64::from(q.y),
        f64::from(q.z),
        f64::from(q.w),
    );
    let len = (x * x + y * y + z * z + w * w).sqrt();
    if (len - 1.0).abs() > f64::from(UNIT_TOLERANCE) {
        return Err(format!("{label}: non-unit facing {q:?} (len={len})"));
    }
    Ok(())
}

fn panic_msg(f: impl FnOnce()) -> Option<String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(()) => None,
        Err(e) => {
            if let Some(s) = e.downcast_ref::<&str>() {
                Some((*s).to_owned())
            } else if let Some(s) = e.downcast_ref::<String>() {
                Some(s.clone())
            } else {
                Some("<non-string panic>".into())
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Weighted blend holds a behaviour's own cap (1,000-tick cycle check)
// ---------------------------------------------------------------------------

fn check_weighted_seek_cap(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let lim = mutate(Limits::new(1.0, 4.0, 1).in_plane(Plane::Xy));
    let target = Vec3::new(0.25, 0.0, 0.0);
    let mut p = Pose::IDENTITY;
    for tick in 0..1_000u32 {
        let sk = seek(p, target, 0.01, lim);
        let bl = blend_weighted(p, &[(sk, 2.0)], lim);
        check_finite_unit(bl, "weighted seek blend")?;
        if (bl.velocity - sk.velocity).length() > 1e-6 {
            return Err(format!(
                "tick {tick}: single weighted seek {:?} != raw seek {:?}",
                bl.velocity, sk.velocity
            ));
        }
        p = step_pose(p, bl, lim.dt());
        if p.translation.x > 0.25 + 1e-5 || p.translation.x < -1e-5 {
            return Err(format!(
                "tick {tick}: mover overshot target to {:?}",
                p.translation
            ));
        }
    }
    if (p.translation - target).length() > 0.01 {
        return Err(format!(
            "mover did not settle at target after 1,000 ticks: {:?}",
            p.translation
        ));
    }
    Ok(())
}

#[test]
fn weighted_blend_holds_seek_cap() {
    check_weighted_seek_cap(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unnormalized_blend_refused() {
    let err = check_weighted_seek_cap(|l| l.seeded(Fault::UnnormalizedBlend)).unwrap_err();
    assert!(
        err.contains("single weighted seek") || err.contains("overshot"),
        "{err}"
    );
}

// ---------------------------------------------------------------------------
// Priority blend enforces limits and lets zero-speed turn win at 0
// ---------------------------------------------------------------------------

fn check_priority_limits(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let lim = mutate(Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy));
    let ok = Steer::new(Vec3::new(2.0, 0.0, 0.0), Quat::IDENTITY);
    let cases: &[(&str, Steer, &str)] = &[
        (
            "speed",
            Steer::new(Vec3::new(100.0, 0.0, 0.0), Quat::IDENTITY),
            "clamp the candidate's velocity to `max_speed`",
        ),
        (
            "off-plane vel",
            Steer::new(Vec3::new(1.0, 0.0, 0.5), Quat::IDENTITY),
            "project the candidate's velocity onto the plane of its limits",
        ),
        (
            "tilted facing",
            Steer::new(Vec3::ZERO, Quat::from_axis_angle(Vec3::X, 0.2)),
            "flatten the candidate's facing onto the plane of its limits",
        ),
        (
            "non-unit facing",
            Steer::new(
                Vec3::ZERO,
                Quat {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: 2.0,
                },
            ),
            "normalize the candidate's facing",
        ),
    ];
    for &(label, bad, needle) in cases {
        let msg = panic_msg(|| {
            let _ = blend_priority(Pose::IDENTITY, &[bad], 0.0, lim);
        });
        if !msg.as_deref().is_some_and(|m| m.contains(needle)) {
            return Err(format!(
                "{label}: expected refusal naming `{needle}`, got {msg:?}"
            ));
        }
        // Even when an earlier valid candidate would win, a broken trailing candidate is refused.
        let msg2 = panic_msg(|| {
            let _ = blend_priority(Pose::IDENTITY, &[ok, bad], 0.0, lim);
        });
        if !msg2.as_deref().is_some_and(|m| m.contains(needle)) {
            return Err(format!(
                "{label} (trailing): expected refusal naming `{needle}`, got {msg2:?}"
            ));
        }
    }
    let valid_a = Steer::new(
        Vec3::new(1.25, -0.75, 0.0),
        Quat::from_axis_angle(Vec3::Z, 0.31),
    );
    let valid_b = Steer::new(Vec3::new(4.0, 0.0, 0.0), Quat::IDENTITY);
    let got = blend_priority(Pose::IDENTITY, &[valid_a, valid_b], 0.5, lim);
    check_finite_unit(got, "priority valid")?;
    if steer_bits(got) != steer_bits(valid_a) {
        return Err("valid priority winner was not returned bit for bit".into());
    }
    Ok(())
}

fn check_priority_zero_speed_turn(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let lim = mutate(Limits::new(5.0, 3.0, 10).in_plane(Plane::Xy));
    let from = Pose::IDENTITY; // faces +X
    let still_s = avoid(from, Vec3::new(-50.0, 0.0, 0.0), 1.0, 10, lim);
    let neg_same = Steer::new(
        Vec3::ZERO,
        Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: -1.0,
        },
    );
    let turn_s = seek(from, Vec3::new(-5.0, 0.0, 0.0), 0.01, lim); // turns in place, speed 0
    let move_s = seek(from, Vec3::new(5.0, 0.0, 0.0), 0.01, lim);
    if turn_s.velocity != Vec3::ZERO {
        return Err(format!(
            "expected zero-speed turn, got {:?}",
            turn_s.velocity
        ));
    }
    // At threshold 0: still and sign-flipped same facing do not win; zero-speed turn wins bit for bit.
    let at_zero = blend_priority(from, &[still_s, neg_same, turn_s, move_s], 0.0, lim);
    check_finite_unit(at_zero, "priority zero-speed turn")?;
    if steer_bits(at_zero) != steer_bits(turn_s) {
        return Err(format!(
            "at threshold 0 expected zero-speed turn {turn_s:?}, got {at_zero:?}"
        ));
    }
    // At positive threshold: zero-speed turn does not exceed speed threshold; move_s wins.
    let at_pos = blend_priority(from, &[still_s, turn_s, move_s], 0.1, lim);
    if steer_bits(at_pos) != steer_bits(move_s) {
        return Err(format!(
            "at threshold 0.1 expected move_s {move_s:?}, got {at_pos:?}"
        ));
    }
    Ok(())
}

#[test]
fn priority_limits_and_zero_speed_turn() {
    check_priority_limits(|l| l).unwrap();
    check_priority_zero_speed_turn(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_priority_unchecked_refused() {
    let err = check_priority_limits(|l| l.seeded(Fault::PriorityUnchecked)).unwrap_err();
    assert!(err.contains("expected refusal"), "{err}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_priority_ignores_turn_refused() {
    let err = check_priority_zero_speed_turn(|l| l.seeded(Fault::PriorityIgnoresTurn)).unwrap_err();
    assert!(err.contains("zero-speed turn"), "{err}");
}

// ---------------------------------------------------------------------------
// Avoiding never ends inside what it avoids (swept step check)
// ---------------------------------------------------------------------------

fn seg_min_dist(a: Vec3, b: Vec3, c: Vec3, plane: Option<Plane>) -> f64 {
    let proj = |v: Vec3| match plane {
        Some(Plane::Xy) => [f64::from(v.x), f64::from(v.y), 0.0],
        Some(Plane::Xz) => [f64::from(v.x), 0.0, f64::from(v.z)],
        _ => [f64::from(v.x), f64::from(v.y), f64::from(v.z)],
    };
    let (pa, pb, pc) = (proj(a), proj(b), proj(c));
    let ab = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
    let ac = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
    let ab2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if ab2 > 0.0 {
        ((ac[0] * ab[0] + ac[1] * ab[1] + ac[2] * ab[2]) / ab2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = pa[0] + ab[0] * t - pc[0];
    let dy = pa[1] + ab[1] * t - pc[1];
    let dz = pa[2] + ab[2] * t - pc[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn check_avoid_swept(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    // Zero turn rate with obstacle dead ahead at 2X, radius 1, speed 2, hz 1, horizon 2.
    let lim0 = mutate(Limits::new(2.0, 0.0, 1).in_plane(Plane::Xy));
    let obs = Vec3::new(2.0, 0.0, 0.0);
    let s0 = avoid(Pose::IDENTITY, obs, 1.0, 2, lim0);
    check_finite_unit(s0, "avoid zero-turn dead-ahead")?;
    let p1 = step_pose(Pose::IDENTITY, s0, lim0.dt());
    let min_d0 = seg_min_dist(
        Pose::IDENTITY.translation,
        p1.translation,
        obs,
        Some(Plane::Xy),
    );
    if min_d0 < 1.0 {
        return Err(format!(
            "zero-turn dead-ahead entered obstacle: vel={:?} next={:?} min_dist={min_d0}",
            s0.velocity, p1.translation
        ));
    }
    // Second tick starting from contact must also not enter.
    let s1 = avoid(p1, obs, 1.0, 2, lim0);
    check_finite_unit(s1, "avoid contact follow-up")?;
    let p2 = step_pose(p1, s1, lim0.dt());
    let min_d1 = seg_min_dist(p1.translation, p2.translation, obs, Some(Plane::Xy));
    if min_d1 < 1.0 {
        return Err(format!(
            "second tick from contact entered obstacle: min_dist={min_d1}"
        ));
    }

    // Sweep across turn rates from zero up, ahead / grazing / touching / tangent, in XY, XZ, 3D.
    for &plane in &[Some(Plane::Xy), Some(Plane::Xz), None] {
        for &turn_rate in &[0.0f32, 0.05, 0.3, 1.0, 5.0] {
            for &speed in &[2.0f32, 10.0, 50.0] {
                let lim = mutate(Limits::new(speed, turn_rate, 1).with_plane(plane));
                let cases: &[(Pose, Vec3, f32)] = match plane {
                    Some(Plane::Xy) => &[
                        (Pose::IDENTITY, Vec3::new(2.0, 0.0, 0.0), 1.0),
                        (Pose::IDENTITY, Vec3::new(1.5, 0.99, 0.0), 1.0),
                        (Pose::IDENTITY, Vec3::new(1.5, -0.99, 0.0), 1.0),
                        (Pose::IDENTITY, Vec3::new(1.0, 0.0, 0.0), 1.0),
                        (Pose::IDENTITY, Vec3::new(2.0, 1.0, 0.0), 1.0),
                        (
                            pose(
                                Vec3::new(1.0, 0.0, 0.0),
                                Quat::from_axis_angle(Vec3::Z, 1.4),
                            ),
                            Vec3::new(2.0, 0.0, 0.0),
                            1.0,
                        ),
                    ],
                    Some(Plane::Xz) | None => &[
                        (Pose::IDENTITY, Vec3::new(0.0, 0.0, -2.0), 1.0),
                        (Pose::IDENTITY, Vec3::new(0.99, 0.0, -1.5), 1.0),
                        (Pose::IDENTITY, Vec3::new(-0.99, 0.0, -1.5), 1.0),
                        (Pose::IDENTITY, Vec3::new(0.0, 0.0, -1.0), 1.0),
                        (Pose::IDENTITY, Vec3::new(1.0, 0.0, -2.0), 1.0),
                    ],
                    _ => unreachable!(),
                };
                for &(start, c, r) in cases {
                    let s = avoid(start, c, r, 4, lim);
                    check_finite_unit(s, "avoid sweep")?;
                    let next = start.translation + s.velocity * lim.dt();
                    let min_d = seg_min_dist(start.translation, next, c, plane);
                    if min_d < f64::from(r) {
                        return Err(format!(
                            "plane={plane:?} turn={turn_rate} speed={speed} obs={c:?} r={r}: vel={:?} min_d={min_d}",
                            s.velocity
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn avoid_swept_step_never_enters_obstacle() {
    check_avoid_swept(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_avoid_uncapped_refused() {
    let err = check_avoid_swept(|l| l.seeded(Fault::AvoidUncapped)).unwrap_err();
    assert!(err.contains("entered obstacle"), "{err}");
}

// ---------------------------------------------------------------------------
// Finite inputs give finite answers or a refusal that says what is wrong
// ---------------------------------------------------------------------------

fn check_finite_edges(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let lim = mutate(Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy));
    // Seeking a point 1e20 away moves toward it instead of stopping.
    let far = seek(Pose::IDENTITY, Vec3::new(1e20, 0.0, 0.0), 0.01, lim);
    check_finite_unit(far, "seek 1e20")?;
    if far.velocity.x < 4.9 {
        return Err(format!(
            "seek(1e20) stopped or lost direction: {:?}",
            far.velocity
        ));
    }

    // Pursuing a target with velocity f32::MAX (to=2X, speed=1, hz=1, lead=10).
    let lim_a = mutate(Limits::new(1.0, 4.0, 1).in_plane(Plane::Xy));
    let pa = pursue(
        Pose::IDENTITY,
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(f32::MAX, 0.0, 0.0),
        10,
        0.01,
        lim_a,
    );
    check_finite_unit(pa, "pursue f32::MAX vel")?;
    if pa.velocity.x < 0.9 {
        return Err(format!("pursue f32::MAX vel velocity {:?}", pa.velocity));
    }

    // Pursuing a far fast target with maximum lead (to=1e20X, vel=1e30X, lead_t=u32::MAX).
    let lim_b = mutate(Limits::new(10.0, 1.0, 1));
    let pb = pursue(
        Pose::IDENTITY,
        Vec3::new(1e20, 0.0, 0.0),
        Vec3::new(1e30, 0.0, 0.0),
        u32::MAX,
        0.01,
        lim_b,
    );
    check_finite_unit(pb, "pursue 1e20/1e30 u32::MAX")?;

    // Extreme finite inputs across evade, flee, follow, avoid, blend_weighted, wander.
    check_finite_unit(
        evade(
            Pose::IDENTITY,
            Vec3::new(1e20, 0.0, 0.0),
            Vec3::new(-f32::MAX, 0.0, 0.0),
            f32::MAX,
            u32::MAX,
            lim,
        ),
        "evade extreme",
    )?;
    check_finite_unit(
        flee(Pose::IDENTITY, Vec3::new(1e20, 0.0, 0.0), f32::MAX, lim),
        "flee extreme",
    )?;
    check_finite_unit(
        follow(
            Pose::IDENTITY,
            &[Vec3::new(1e20, 0.0, 0.0)],
            0,
            1.0,
            0.01,
            lim,
        )
        .0,
        "follow extreme",
    )?;
    check_finite_unit(
        avoid(Pose::IDENTITY, Vec3::new(1e20, 0.0, 0.0), 1e19, 10, lim),
        "avoid extreme",
    )?;
    check_finite_unit(
        blend_weighted(
            Pose::IDENTITY,
            &[(
                Steer::new(Vec3::new(f32::MAX, 0.0, 0.0), Quat::IDENTITY),
                f32::MAX,
            )],
            lim,
        ),
        "blend_weighted extreme",
    )?;
    check_finite_unit(
        wander(
            Pose::IDENTITY,
            |i| u64::from(i) * 12345,
            Limits::new(f32::MAX, f32::MAX, 1),
        ),
        "wander extreme",
    )?;

    // Non-unit pose rotation (0, 0, 0, 2) refused by name.
    let bad_pose = pose(
        Vec3::ZERO,
        Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 2.0,
        },
    );
    for (name, msg) in [
        (
            "seek",
            panic_msg(|| {
                let _ = seek(bad_pose, Vec3::X, 0.01, lim);
            }),
        ),
        (
            "blend_weighted",
            panic_msg(|| {
                let _ = blend_weighted(bad_pose, &[], lim);
            }),
        ),
        (
            "wander",
            panic_msg(|| {
                let _ = wander(bad_pose, |_| 0, lim);
            }),
        ),
    ] {
        if !msg
            .as_deref()
            .is_some_and(|m| m.contains("normalize the rotation before steering"))
        {
            return Err(format!(
                "{name}: expected unit-rotation repair, got {msg:?}"
            ));
        }
    }

    // Plane::facing returns a normalized rotation across angles in both planes.
    for plane in [Plane::Xy, Plane::Xz] {
        let l = mutate(Limits::new(5.0, 100.0, 1).in_plane(plane));
        for i in 0..500u32 {
            let a = (i as f32) * 0.025 - 6.0;
            let target = match plane {
                Plane::Xy => Vec3::new(cos(a) * 10.0, sin(a) * 10.0, 0.0),
                Plane::Xz => Vec3::new(cos(a) * 10.0, 0.0, sin(a) * 10.0),
                _ => unreachable!(),
            };
            let s = seek(Pose::IDENTITY, target, 0.01, l);
            let q = s.facing;
            let len2 = f64::from(q.x) * f64::from(q.x)
                + f64::from(q.y) * f64::from(q.y)
                + f64::from(q.z) * f64::from(q.z)
                + f64::from(q.w) * f64::from(q.w);
            if (len2 - 1.0).abs() > 2e-6 {
                return Err(format!(
                    "{plane:?} angle {a}: facing not normalized ({q:?}, len2={len2})"
                ));
            }
        }
    }

    // arrive refuses 0 < slow_radius <= reached, accepts slow_radius == 0.
    let ok0 = arrive(Pose::IDENTITY, Vec3::new(5.0, 0.0, 0.0), 0.0, 1.0, lim);
    check_finite_unit(ok0, "arrive slow=0")?;
    for bad_sr in [0.5f32, 1.0] {
        let msg = panic_msg(|| {
            let _ = arrive(Pose::IDENTITY, Vec3::new(5.0, 0.0, 0.0), bad_sr, 1.0, lim);
        });
        if !msg
            .as_deref()
            .is_some_and(|m| m.contains("set `slow_radius` above `reached` or to 0.0"))
        {
            return Err(format!(
                "arrive(slow={bad_sr}, reached=1.0): expected slow_radius repair, got {msg:?}"
            ));
        }
    }
    Ok(())
}

#[test]
fn finite_edges_and_validation() {
    check_finite_edges(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_narrow_distance_refused() {
    let err = check_finite_edges(|l| l.seeded(Fault::NarrowDistance)).unwrap_err();
    assert!(err.contains("seek(1e20)"), "{err}");
}

// ---------------------------------------------------------------------------
// School keeps the caller's filter
// ---------------------------------------------------------------------------

struct Grid4;
impl Grid for Grid4 {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 64;
}

struct FilterSchool;
impl Game for FilterSchool {
    type Args = ();
    fn registration() -> Registration {
        spatial::register::<Grid4>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        // a at origin facing +X; b very close (strong separation); c farther along +Y on layer 1;
        // d very close on layer 2.
        w.spawn((
            Transform(pose(Vec3::ZERO, Quat::IDENTITY)),
            Extent { half: Vec3::ZERO },
            Layers(1),
        ));
        w.spawn((
            Transform(pose(
                Vec3::new(0.3, 0.2, 0.0),
                Quat::from_axis_angle(Vec3::Z, -1.5),
            )),
            Extent { half: Vec3::ZERO },
            Layers(1),
        ));
        w.spawn((
            Transform(pose(
                Vec3::new(0.0, 2.5, 0.0),
                Quat::from_axis_angle(Vec3::Z, core::f32::consts::FRAC_PI_2),
            )),
            Extent { half: Vec3::ZERO },
            Layers(1),
        ));
        w.spawn((
            Transform(pose(
                Vec3::new(-0.2, -0.2, 0.0),
                Quat::from_axis_angle(Vec3::Z, 2.0),
            )),
            Extent { half: Vec3::ZERO },
            Layers(2),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn check_school_keeps_filter(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let mut sim_with_b = Sim::new::<FilterSchool>((), 1, Identity::default()).unwrap();
    let ents: Vec<Entity> = sim_with_b
        .world()
        .query::<&Transform>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    let (a, b) = (ents[0], ents[1]);
    let lim = mutate(Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy));
    let rule = SchoolRule::new(5.0, 1, lim)
        .with_separation(1.5, 10.0)
        .with_weights(10.0, 2.0, 1.0)
        .with_filter(Filter::layers(1).except(b));
    let mut out_filtered = [Steer::ZERO];
    sim_with_b.edit(|w| {
        let view = spatial::of(w);
        school_each(&view, &[a], &rule, &mut out_filtered);
    });

    // Compare against a world where b is despawned: a must steer solely from c (layer 1), bit for bit.
    let mut sim_without_b = Sim::new::<FilterSchool>((), 1, Identity::default()).unwrap();
    let ents2: Vec<Entity> = sim_without_b
        .world()
        .query::<&Transform>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    let mut out_no_b = [Steer::ZERO];
    sim_without_b.edit(|w| {
        w.despawn(ents2[1]);
        w.propagate();
        let view = spatial::of(w);
        let rule_no_b = rule.with_filter(Filter::layers(1));
        school_each(&view, &[ents2[0]], &rule_no_b, &mut out_no_b);
    });
    if steer_bits(out_filtered[0]) != steer_bits(out_no_b[0]) {
        return Err(format!(
            "school_each replaced Filter::except(b): with filter={:?}, without b={:?}",
            out_filtered[0], out_no_b[0]
        ));
    }
    // Verify a actually saw c (turned toward +Y rather than holding +X with zero neighbours).
    if out_filtered[0].facing == Quat::IDENTITY {
        return Err("mover a lost its remaining neighbour c after self-drop".into());
    }
    Ok(())
}

#[test]
fn school_keeps_caller_filter() {
    check_school_keeps_filter(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_overwrite_filter_refused() {
    let err = check_school_keeps_filter(|l| l.seeded(Fault::OverwriteFilter)).unwrap_err();
    assert!(err.contains("Filter::except"), "{err}");
}

// ---------------------------------------------------------------------------
// wander is purely a function of its roll closure (no World needed)
// ---------------------------------------------------------------------------

#[test]
fn wander_pure_from_roll() {
    let lim = Limits::new(4.0, 6.0, 20).in_plane(Plane::Xy);
    let a = wander(
        Pose::IDENTITY,
        |i| 0xdead_beef_u64.wrapping_add(u64::from(i)),
        lim,
    );
    let b = wander(
        Pose::IDENTITY,
        |i| 0xdead_beef_u64.wrapping_add(u64::from(i)),
        lim,
    );
    check_finite_unit(a, "wander pure").unwrap();
    assert_eq!(steer_bits(a), steer_bits(b));
}

// ---------------------------------------------------------------------------
// Crowded cell of 2,000 movers reading (no bar)
// ---------------------------------------------------------------------------

#[cfg(debug_assertions)]
struct CrowdMeter(EngineKey);
#[cfg(debug_assertions)]
impl Capability for CrowdMeter {
    fn name(&self) -> &'static str {
        "steer-crowd-meter"
    }
    fn checkpoint(&self) -> Box<dyn std::any::Any> {
        Box::new(())
    }
    fn restore(&mut self, _: &dyn std::any::Any) {}
    fn save(&self, _: &mut data::Writer) {}
    fn load(&mut self, _: &mut data::Reader) -> Result<(), data::DecodeError> {
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Bytes(0)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(debug_assertions)]
struct CrowdedCell;
#[cfg(debug_assertions)]
impl Game for CrowdedCell {
    type Args = u32;
    fn registration() -> Registration {
        spatial::register::<Grid4>(Registration::new())
            .capability(None, |key| Box::new(CrowdMeter(key)))
    }
    fn setup(w: &mut World, &n: &u32) {
        // Place all n movers inside one cell [0, 4) x [0, 4).
        let side = 45usize;
        for i in 0..n as usize {
            let x = 0.1 + ((i % side) as f32 / side as f32) * 3.8;
            let y = 0.1 + ((i / side) as f32 / side as f32) * 3.8;
            let rot = Quat::from_axis_angle(Vec3::Z, (i as f32 * 0.29) % core::f32::consts::TAU);
            w.spawn((
                Transform(pose(Vec3::new(x, y, 0.0), rot)),
                Extent { half: Vec3::ZERO },
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

#[cfg(debug_assertions)]
#[test]
fn crowded_cell_2000_reading() {
    let n = 2_000usize;
    let mut sim = Sim::new::<CrowdedCell>(n as u32, 1, Identity::default()).unwrap();
    let movers: Vec<Entity> = sim
        .world()
        .query::<&Transform>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    let mut out = vec![Steer::ZERO; n];
    let rule = SchoolRule::new(4.0, 16, Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy))
        .with_separation(1.5, 6.0)
        .with_weights(6.0, 2.0, 1.0);
    sim.edit(|w| {
        let _ = spatial::of(w);
        let key = w.capability::<CrowdMeter>().0;
        spatial::reset_work(w, &key);
        let view = spatial::of(w);
        let t0 = std::time::Instant::now();
        let school = school_each_counted(&view, &movers, &rule, &mut out);
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        let sw = spatial::work(w, &key);
        println!(
            "crowded_cell N={n}: spatial_cells={} spatial_entries={} ({:.1}/m) school_returned={} ({:.1}/m) school_visits={} ({:.1}/m) elapsed={ms:.2} ms (no bar)",
            sw.cells,
            sw.entries,
            sw.entries as f64 / n as f64,
            school.returned,
            school.returned as f64 / n as f64,
            school.visits,
            school.visits as f64 / n as f64
        );
    });
    for &s in &out {
        check_finite_unit(s, "crowded cell").unwrap();
    }
}
