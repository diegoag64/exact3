//! Steering laws, refusal repairs, and seeded failures:
//! - A lone positive-weight blend equals the candidate bit for bit, and tiny-turn seek reaches target.
//! - School weight accumulation in `f64` never overflows for any admitted finite weight.
//! - `avoid` cuts travel only where the swept step would enter (laws a, b, c).
//! - Every refusal names the argument, its value, and the repair.
//! - `wander` carries no mutable state in the crate; stateful-roll test owns its own cell.
//!
//! Also verifies documented blend cap and priority fallback contracts (LLP 1177.010 W1).

use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::{Entity, Game, Identity, Input, Registration, Sim, Transform, World};
use exact_game_spatial::{self as spatial, Extent, Grid};
#[cfg(debug_assertions)]
use exact_game_steer::Fault;
use exact_game_steer::{
    arrive, avoid, blend_priority, blend_weighted, evade, flee, follow, pursue, school_each, seek,
    wander, Limits, Plane, SchoolRule, Steer, UNIT_TOLERANCE,
};
use std::cell::Cell;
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
    if !(s.velocity.x.is_finite() && s.velocity.y.is_finite() && s.velocity.z.is_finite()) {
        return Err(format!("{label}: non-finite velocity {:?}", s.velocity));
    }
    let q = s.facing;
    if !(q.x.is_finite() && q.y.is_finite() && q.z.is_finite() && q.w.is_finite()) {
        return Err(format!("{label}: non-finite facing {q:?}"));
    }
    let len = (f64::from(q.x).powi(2)
        + f64::from(q.y).powi(2)
        + f64::from(q.z).powi(2)
        + f64::from(q.w).powi(2))
    .sqrt();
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

fn seg_min_dist(a: Vec3, b: Vec3, c: Vec3, plane: Option<Plane>) -> f64 {
    let pr = |v: Vec3| match plane {
        Some(Plane::Xy) => [f64::from(v.x), f64::from(v.y), 0.0],
        Some(Plane::Xz) => [f64::from(v.x), 0.0, f64::from(v.z)],
        _ => [f64::from(v.x), f64::from(v.y), f64::from(v.z)],
    };
    let (pa, pb, pc) = (pr(a), pr(b), pr(c));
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

fn forward_for(rot: Quat, plane: Option<Plane>) -> Vec3 {
    let base = match plane {
        Some(Plane::Xy) => Vec3::X,
        _ => Vec3::new(0.0, 0.0, -1.0),
    };
    let v = rot.unit().rotate(base);
    match plane {
        Some(Plane::Xy) => Vec3::new(v.x, v.y, 0.0).normalize_or_zero(),
        Some(Plane::Xz) => Vec3::new(v.x, 0.0, v.z).normalize_or_zero(),
        _ => v.normalize_or_zero(),
    }
}

struct SmallGrid;
impl Grid for SmallGrid {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 32;
}

struct SchoolScene;
impl Game for SchoolScene {
    type Args = Vec<Pose>;
    fn registration() -> Registration {
        spatial::register::<SmallGrid>(Registration::new())
    }
    fn setup(w: &mut World, poses: &Vec<Pose>) {
        for &p in poses {
            w.spawn((Transform(p), Extent { half: Vec3::ZERO }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Vec<Pose>) {}
}

fn run_school(poses: Vec<Pose>, rule: SchoolRule) -> Vec<Steer> {
    let mut sim = Sim::new::<SchoolScene>(poses, 1, Identity::default()).unwrap();
    let ents: Vec<Entity> = sim
        .world()
        .query::<&Transform>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    let mut out = vec![Steer::ZERO; ents.len()];
    sim.edit(|w| {
        let view = spatial::of(w);
        school_each(&view, &ents, &rule, &mut out);
    });
    out
}

// ---------------------------------------------------------------------------
// Lone weighted blend equals the candidate bit for bit
// ---------------------------------------------------------------------------

fn check_lone_weighted_blend(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let weights = [
        f32::from_bits(1),
        f32::MIN_POSITIVE,
        1e-6,
        0.25,
        1.0,
        2.0,
        1e20,
        f32::MAX,
    ];
    let lim_tiny_1 = mutate(Limits::new(1.0, 1e-6, 1).in_plane(Plane::Xy));
    let lim_tiny_60 = mutate(Limits::new(1.0, 1e-4, 60).in_plane(Plane::Xy));
    let lim_xy = mutate(Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy));
    let lim_xz = mutate(Limits::new(5.0, 4.0, 60).in_plane(Plane::Xz));
    let lim_3d = mutate(Limits::new(5.0, 4.0, 60));

    let from_xy = pose(
        Vec3::new(1.0, -2.0, 0.0),
        Quat::from_axis_angle(Vec3::Z, 0.4),
    );
    let from_xz = pose(
        Vec3::new(1.0, 0.0, 2.0),
        Quat::from_axis_angle(Vec3::Y, -0.7),
    );
    let from_3d = pose(
        Vec3::new(1.0, 2.0, 3.0),
        Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), 0.3),
    );

    let school_s = run_school(
        vec![
            Pose::IDENTITY,
            pose(
                Vec3::new(-0.25, 0.2, 0.0),
                Quat::from_axis_angle(Vec3::Z, 0.5),
            ),
        ],
        SchoolRule::new(2.0, 4, lim_xy).with_separation(1.0, 2.0),
    )[0];

    let path = [Vec3::new(2.0, 1.0, 0.0), Vec3::new(4.0, -1.0, 0.0)];
    let sub_a = seek(from_xy, Vec3::new(4.0, 1.0, 0.0), 0.01, lim_xy);
    let sub_b = flee(from_xy, Vec3::new(-1.0, 0.0, 0.0), 10.0, lim_xy);

    let table: Vec<(&str, Pose, Steer, Limits)> = vec![
        // The two required tiny-turn seek inputs.
        (
            "seek tiny 1e-6 @ 1Hz",
            Pose::IDENTITY,
            seek(Pose::IDENTITY, Vec3::new(-1.0, 0.0, 0.0), 0.01, lim_tiny_1),
            lim_tiny_1,
        ),
        (
            "seek tiny 1e-6 @ 1Hz far",
            Pose::IDENTITY,
            seek(
                Pose::IDENTITY,
                Vec3::new(-2_000_000.0, 0.0, 0.0),
                0.01,
                lim_tiny_1,
            ),
            lim_tiny_1,
        ),
        (
            "seek tiny 1e-4 @ 60Hz",
            Pose::IDENTITY,
            seek(Pose::IDENTITY, Vec3::new(-1.0, 0.0, 0.0), 0.01, lim_tiny_60),
            lim_tiny_60,
        ),
        // Every behaviour in the crate across XY, XZ, and 3D.
        (
            "seek xy",
            from_xy,
            seek(from_xy, Vec3::new(-3.0, 4.0, 0.0), 0.05, lim_xy),
            lim_xy,
        ),
        (
            "seek xz",
            from_xz,
            seek(from_xz, Vec3::new(-3.0, 0.0, -5.0), 0.05, lim_xz),
            lim_xz,
        ),
        (
            "seek 3d",
            from_3d,
            seek(from_3d, Vec3::new(-3.0, 4.0, -2.0), 0.05, lim_3d),
            lim_3d,
        ),
        (
            "arrive xy",
            from_xy,
            arrive(from_xy, Vec3::new(2.0, -1.0, 0.0), 3.0, 0.05, lim_xy),
            lim_xy,
        ),
        (
            "arrive 3d",
            from_3d,
            arrive(from_3d, Vec3::new(1.5, 2.5, 2.5), 2.0, 0.05, lim_3d),
            lim_3d,
        ),
        (
            "flee xy",
            from_xy,
            flee(from_xy, Vec3::new(1.5, -1.5, 0.0), 5.0, lim_xy),
            lim_xy,
        ),
        (
            "flee xz",
            from_xz,
            flee(from_xz, Vec3::new(1.5, 0.0, 1.5), 5.0, lim_xz),
            lim_xz,
        ),
        (
            "pursue xy",
            from_xy,
            pursue(
                from_xy,
                Vec3::new(5.0, 2.0, 0.0),
                Vec3::new(0.0, 2.0, 0.0),
                60,
                0.05,
                lim_xy,
            ),
            lim_xy,
        ),
        (
            "evade 3d",
            from_3d,
            evade(
                from_3d,
                Vec3::new(2.0, 2.0, 2.0),
                Vec3::new(-1.0, 0.5, 0.5),
                10.0,
                60,
                lim_3d,
            ),
            lim_3d,
        ),
        (
            "wander xy",
            from_xy,
            wander(
                from_xy,
                |i| 0x1234_5678u64.wrapping_add(u64::from(i)),
                lim_xy,
            ),
            lim_xy,
        ),
        (
            "wander 3d",
            from_3d,
            wander(
                from_3d,
                |i| 0x9876_5432u64.wrapping_add(u64::from(i)),
                lim_3d,
            ),
            lim_3d,
        ),
        (
            "follow xy",
            from_xy,
            follow(from_xy, &path, 0, 0.5, 0.05, lim_xy).0,
            lim_xy,
        ),
        (
            "avoid xy",
            Pose::IDENTITY,
            avoid(Pose::IDENTITY, Vec3::new(2.0, 0.2, 0.0), 1.0, 60, lim_xy),
            lim_xy,
        ),
        ("school_each xy", Pose::IDENTITY, school_s, lim_xy),
        (
            "blend_weighted xy",
            from_xy,
            blend_weighted(from_xy, &[(sub_a, 1.0), (sub_b, 2.0)], lim_xy),
            lim_xy,
        ),
        (
            "blend_priority xy",
            from_xy,
            blend_priority(from_xy, &[sub_a, sub_b], 0.1, lim_xy),
            lim_xy,
        ),
    ];

    for (label, from, cand, lim) in &table {
        check_finite_unit(*cand, label)?;
        let zero_cand = Steer::new(Vec3::ZERO, Quat::IDENTITY);
        for &w in &weights {
            let alone = blend_weighted(*from, &[(*cand, w)], *lim);
            if steer_bits(alone) != steer_bits(*cand) {
                return Err(format!(
                    "{label} (w={w}): lone blend {alone:?} != candidate {cand:?}"
                ));
            }
            let padded = blend_weighted(
                *from,
                &[(zero_cand, 0.0), (*cand, w), (zero_cand, 0.0)],
                *lim,
            );
            if steer_bits(padded) != steer_bits(*cand) {
                return Err(format!(
                    "{label} (w={w}, padded): lone blend {padded:?} != candidate {cand:?}"
                ));
            }
        }
    }

    // Confirm both tiny-turn inputs actually return zero velocity and a non-identity turn.
    let s1 = table[0].2;
    if s1.velocity != Vec3::ZERO || s1.facing == Quat::IDENTITY {
        return Err(format!(
            "expected zero-vel tiny turn for 1e-6@1Hz, got {s1:?}"
        ));
    }
    let s60 = table[2].2;
    if s60.velocity != Vec3::ZERO || s60.facing == Quat::IDENTITY {
        return Err(format!(
            "expected zero-vel tiny turn for 1e-4@60Hz, got {s60:?}"
        ));
    }

    // The mover of the first input (speed 1, turn_rate 1e-6, 1 Hz) blended alone
    // turns round and reaches a target along -X outside its 1e6 turning radius.
    let target = Vec3::new(-2_000_000.0, 0.0, 0.0);
    let mut p = Pose::IDENTITY;
    let mut faced_neg_x = false;
    let mut reached = false;
    for tick in 0..5_000_000u32 {
        let sk = seek(p, target, 1.0, lim_tiny_1);
        let bl = blend_weighted(p, &[(sk, 1.0)], lim_tiny_1);
        if tick == 0 && bl.facing == Pose::IDENTITY.rotation {
            return Err("first tick of lone-blended tiny-turn seek lost its turn".into());
        }
        p = step_pose(p, bl, lim_tiny_1.dt());
        if !faced_neg_x && p.rotation.rotate(Vec3::X).x < -0.5 {
            faced_neg_x = true;
        }
        if (target - p.translation).length() <= 1.0 {
            reached = true;
            break;
        }
    }
    if !faced_neg_x || !reached {
        return Err(format!(
            "tiny-turn lone-blended mover did not turn round and reach target: faced_neg_x={faced_neg_x} reached={reached} pos={:?}",
            p.translation
        ));
    }
    Ok(())
}

#[test]
fn lone_weighted_blend_bitwise_and_reaches_target() {
    check_lone_weighted_blend(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_lone_blend_recomputes_refused() {
    let err = check_lone_weighted_blend(|l| l.seeded(Fault::LoneBlendRecomputes)).unwrap_err();
    assert!(err.contains("lone blend"), "{err}");
}

// ---------------------------------------------------------------------------
// School weights never overflow into a stop
// ---------------------------------------------------------------------------

fn check_school_weights(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let lim = mutate(Limits::new(5.0, 100.0, 1).in_plane(Plane::Xy));
    let admitted = [
        0.0f32,
        f32::from_bits(1),
        f32::MIN_POSITIVE,
        1e-20,
        1e-6,
        0.5,
        1.0,
        1e6,
        1e20,
        1e38,
        f32::MAX,
    ];

    // Separation at max weight: mover at origin facing +X, neighbours at -0.25X and -0.5X,
    //     radius = sep_radius = 1, weights (f32::MAX, 0, 0) -> moves +X.
    let sep_pos_poses = vec![
        Pose::IDENTITY,
        pose(Vec3::new(-0.25, 0.0, 0.0), Quat::IDENTITY),
        pose(Vec3::new(-0.5, 0.0, 0.0), Quat::IDENTITY),
    ];
    let sep_rule = SchoolRule::new(1.0, 2, lim)
        .with_separation(1.0, f32::MAX)
        .with_weights(f32::MAX, 0.0, 0.0);
    let out = run_school(sep_pos_poses.clone(), sep_rule);
    check_finite_unit(out[0], "sep f32::MAX")?;
    if out[0].velocity.x < 4.9 || out[0].velocity.y.abs() > 1e-5 {
        return Err(format!(
            "separation (f32::MAX,0,0) did not move +X: {:?}",
            out[0].velocity
        ));
    }

    // 2b. Mirror for separation: neighbours at +0.25X and +0.5X -> moves -X.
    let sep_neg_poses = vec![
        Pose::IDENTITY,
        pose(Vec3::new(0.25, 0.0, 0.0), Quat::IDENTITY),
        pose(Vec3::new(0.5, 0.0, 0.0), Quat::IDENTITY),
    ];
    let out_m = run_school(sep_neg_poses.clone(), sep_rule);
    check_finite_unit(out_m[0], "sep mirror f32::MAX")?;
    if out_m[0].velocity.x > -4.9 || out_m[0].velocity.y.abs() > 1e-5 {
        return Err(format!(
            "separation mirror (f32::MAX,0,0) did not move -X: {:?}",
            out_m[0].velocity
        ));
    }

    // 2c. Alignment input and mirror (+Y and -Y, and +X and -X) at weight f32::MAX.
    for (label, angle, want) in [
        ("align +X", 0.0f32, Vec3::X),
        ("align -X", core::f32::consts::PI, Vec3::new(-1.0, 0.0, 0.0)),
        ("align +Y", core::f32::consts::FRAC_PI_2, Vec3::Y),
        (
            "align -Y",
            -core::f32::consts::FRAC_PI_2,
            Vec3::new(0.0, -1.0, 0.0),
        ),
    ] {
        let q = Quat::from_axis_angle(Vec3::Z, angle);
        let poses = vec![
            Pose::IDENTITY,
            pose(Vec3::new(0.0, 0.25, 0.0), q),
            pose(Vec3::new(0.0, 0.5, 0.0), q),
        ];
        let rule = SchoolRule::new(1.0, 2, lim)
            .with_separation(0.0, 0.0)
            .with_weights(0.0, f32::MAX, 0.0);
        let s = run_school(poses, rule)[0];
        check_finite_unit(s, label)?;
        if s.velocity.dot(want) < 4.9 {
            return Err(format!(
                "{label}: expected dir {want:?}, got {:?}",
                s.velocity
            ));
        }
    }

    // 2d. Cohesion input and mirror (+X and -X) at weight f32::MAX.
    for (label, xs, want) in [
        ("cohesion +X", [0.25f32, 0.5], Vec3::X),
        ("cohesion -X", [-0.25f32, -0.5], Vec3::new(-1.0, 0.0, 0.0)),
    ] {
        let poses = vec![
            Pose::IDENTITY,
            pose(Vec3::new(xs[0], 0.0, 0.0), Quat::IDENTITY),
            pose(Vec3::new(xs[1], 0.0, 0.0), Quat::IDENTITY),
        ];
        let rule = SchoolRule::new(1.0, 2, lim)
            .with_separation(0.0, 0.0)
            .with_weights(0.0, 0.0, f32::MAX);
        let s = run_school(poses, rule)[0];
        check_finite_unit(s, label)?;
        if s.velocity.dot(want) < 4.9 {
            return Err(format!(
                "{label}: expected dir {want:?}, got {:?}",
                s.velocity
            ));
        }
    }

    // 2e. Every admitted finite weight gives a finite result whose direction is the rule's
    //     for each of separation, alignment, cohesion (plus all three at f32::MAX together).
    let align_pos_poses = vec![
        Pose::IDENTITY,
        pose(Vec3::new(0.0, 0.25, 0.0), Quat::IDENTITY),
        pose(Vec3::new(0.0, 0.5, 0.0), Quat::IDENTITY),
    ];
    let coh_pos_poses = vec![
        Pose::IDENTITY,
        pose(Vec3::new(0.25, 0.0, 0.0), Quat::IDENTITY),
        pose(Vec3::new(0.5, 0.0, 0.0), Quat::IDENTITY),
    ];
    for &w in &admitted {
        for (label, poses, weights) in [
            ("sep +X sweep", &sep_pos_poses, (w, 0.0, 0.0)),
            ("align +X sweep", &align_pos_poses, (0.0, w, 0.0)),
            ("coh +X sweep", &coh_pos_poses, (0.0, 0.0, w)),
        ] {
            let rule = SchoolRule::new(1.0, 2, lim)
                .with_separation(1.0, weights.0)
                .with_weights(weights.0, weights.1, weights.2);
            let s = run_school(poses.clone(), rule)[0];
            check_finite_unit(s, label)?;
            if s.velocity.x < 4.9 || s.velocity.y.abs() > 1e-5 {
                return Err(format!("{label} w={w}: expected +X, got {:?}", s.velocity));
            }
        }
        // Dominating weights against ahead (+X) flip direction to -X for all three rules.
        if w >= 2.0 {
            let rule_s = SchoolRule::new(1.0, 2, lim)
                .with_separation(1.0, w)
                .with_weights(w, 0.0, 0.0);
            let ss = run_school(sep_neg_poses.clone(), rule_s)[0];
            check_finite_unit(ss, "sep -X sweep")?;
            if ss.velocity.x > -4.9 {
                return Err(format!("sep -X w={w}: got {:?}", ss.velocity));
            }
            let q_neg = Quat::from_axis_angle(Vec3::Z, core::f32::consts::PI);
            let align_neg_poses = vec![
                Pose::IDENTITY,
                pose(Vec3::new(0.0, 0.25, 0.0), q_neg),
                pose(Vec3::new(0.0, 0.5, 0.0), q_neg),
            ];
            let rule_a = SchoolRule::new(1.0, 2, lim)
                .with_separation(0.0, 0.0)
                .with_weights(0.0, w, 0.0);
            let sa = run_school(align_neg_poses, rule_a)[0];
            check_finite_unit(sa, "align -X sweep")?;
            if sa.velocity.x > -4.9 {
                return Err(format!("align -X w={w}: got {:?}", sa.velocity));
            }
            let rule_c = SchoolRule::new(1.0, 2, lim)
                .with_separation(0.0, 0.0)
                .with_weights(0.0, 0.0, w);
            let sc = run_school(sep_pos_poses.clone(), rule_c)[0];
            check_finite_unit(sc, "coh -X sweep")?;
            if sc.velocity.x > -4.9 {
                return Err(format!("coh -X w={w}: got {:?}", sc.velocity));
            }
        }
    }
    // All three weights at f32::MAX simultaneously pointing +X.
    let all_max_poses = vec![
        Pose::IDENTITY,
        pose(Vec3::new(-0.25, 0.0, 0.0), Quat::IDENTITY),
        pose(Vec3::new(0.5, 0.0, 0.0), Quat::IDENTITY),
    ];
    let all_max = SchoolRule::new(1.0, 2, lim)
        .with_separation(0.4, f32::MAX)
        .with_weights(f32::MAX, f32::MAX, f32::MAX);
    let sm = run_school(all_max_poses, all_max)[0];
    check_finite_unit(sm, "all three f32::MAX")?;
    if sm.velocity.x < 4.9 {
        return Err(format!(
            "all three f32::MAX stopped or flipped: {:?}",
            sm.velocity
        ));
    }
    Ok(())
}

#[test]
fn school_weights_never_overflow() {
    check_school_weights(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_narrow_school_weights_refused() {
    let err = check_school_weights(|l| l.seeded(Fault::NarrowSchoolWeights)).unwrap_err();
    assert!(err.contains("separation (f32::MAX,0,0)"), "{err}");
}

// ---------------------------------------------------------------------------
// avoid cuts travel only where the step would enter (laws a, b, c)
// ---------------------------------------------------------------------------

fn check_avoid_laws(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    // Headline case: Identity XY pose, obstacle at Y of radius 1, speed 1, turn rate 0, 1 Hz.
    let lim_touch = mutate(Limits::new(1.0, 0.0, 1).in_plane(Plane::Xy));
    let s_touch = avoid(Pose::IDENTITY, Vec3::Y, 1.0, 4, lim_touch);
    check_finite_unit(s_touch, "touching Y")?;
    if (s_touch.velocity.x - 1.0).abs() > 1e-5 || s_touch.velocity.y.abs() > 1e-5 {
        return Err(format!(
            "touching Y with +X travel stopped or cut speed: {:?}",
            s_touch.velocity
        ));
    }

    // Laws (a) and (b) over placements (ahead, grazing, touching), headings, turn rates, spaces.
    for &plane in &[Some(Plane::Xy), Some(Plane::Xz), None] {
        for &turn_rate in &[0.0f32, 0.05, 0.5, 2.0, 10.0] {
            for &speed in &[1.0f32, 2.0, 6.0] {
                let lim = mutate(Limits::new(speed, turn_rate, 1).with_plane(plane));
                let step = speed * lim.dt();
                // Placements relative to Pose::IDENTITY (XY forward=+X, XZ/3D forward=-Z):
                // (label, obs, radius, expect_active_clear_if_straight_clear)
                let cases: Vec<(&str, Vec3, f32)> = match plane {
                    Some(Plane::Xy) => vec![
                        ("ahead clear", Vec3::new(step + 2.0, 0.0, 0.0), 1.0),
                        ("ahead exact contact", Vec3::new(step + 1.0, 0.0, 0.0), 1.0),
                        ("ahead enters", Vec3::new(step * 0.5 + 1.0, 0.0, 0.0), 1.0),
                        ("grazing exact", Vec3::new(step * 0.5, 1.0, 0.0), 1.0),
                        (
                            "grazing clear",
                            Vec3::new(step * 0.5, 1.0 + step * 0.25, 0.0),
                            1.0,
                        ),
                        ("grazing enters", Vec3::new(step * 0.5, 0.9, 0.0), 1.0),
                        ("touching tangent", Vec3::new(0.0, 1.0, 0.0), 1.0),
                        ("touching outward", Vec3::new(-1.0, 0.0, 0.0), 1.0),
                        ("touching inward", Vec3::new(1.0, 0.0, 0.0), 1.0),
                    ],
                    Some(Plane::Xz) | None => vec![
                        ("ahead clear", Vec3::new(0.0, 0.0, -(step + 2.0)), 1.0),
                        (
                            "ahead exact contact",
                            Vec3::new(0.0, 0.0, -(step + 1.0)),
                            1.0,
                        ),
                        (
                            "ahead enters",
                            Vec3::new(0.0, 0.0, -(step * 0.5 + 1.0)),
                            1.0,
                        ),
                        ("grazing exact", Vec3::new(1.0, 0.0, -step * 0.5), 1.0),
                        (
                            "grazing clear",
                            Vec3::new(1.0 + step * 0.25, 0.0, -step * 0.5),
                            1.0,
                        ),
                        ("grazing enters", Vec3::new(0.9, 0.0, -step * 0.5), 1.0),
                        ("touching tangent", Vec3::new(1.0, 0.0, 0.0), 1.0),
                        ("touching outward", Vec3::new(0.0, 0.0, 1.0), 1.0),
                        ("touching inward", Vec3::new(0.0, 0.0, -1.0), 1.0),
                    ],
                    _ => unreachable!(),
                };
                for (label, obs, r) in cases {
                    let s = avoid(Pose::IDENTITY, obs, r, 6, lim);
                    check_finite_unit(s, label)?;
                    // Law (a): swept step never ends or passes inside obstacle started outside/touching.
                    let next = Pose::IDENTITY.translation + s.velocity * lim.dt();
                    let min_d = seg_min_dist(Pose::IDENTITY.translation, next, obs, plane);
                    if min_d < f64::from(r) {
                        return Err(format!(
                            "law(a) {label} plane={plane:?} turn={turn_rate} speed={speed}: min_d={min_d} < {r} vel={:?}",
                            s.velocity
                        ));
                    }
                    // Law (b): if straight sweep stays outside, active avoid keeps lim.max_speed().
                    let fwd = forward_for(Pose::IDENTITY.rotation, plane);
                    let straight_end = Pose::IDENTITY.translation + fwd * step;
                    let straight_min =
                        seg_min_dist(Pose::IDENTITY.translation, straight_end, obs, plane);
                    if straight_min >= f64::from(r) && (s.velocity.length() - speed).abs() > 1e-4 {
                        return Err(format!(
                            "law(b) {label} plane={plane:?} turn={turn_rate} speed={speed}: straight sweep clear (min={straight_min}) but speed {} != {speed}",
                            s.velocity.length()
                        ));
                    }
                }
            }
        }
    }

    // Heading sweep at touching contact (obs at +Y, r=1) and across quarter-turn XY headings.
    let headings = [
        -core::f32::consts::PI,
        -2.0,
        -core::f32::consts::FRAC_PI_2,
        -0.5,
        -0.1,
        0.0,
        0.1,
        0.5,
        core::f32::consts::FRAC_PI_2,
        2.0,
    ];
    for &turn_rate in &[0.0f32, 0.2, 1.0, 5.0] {
        let lim = mutate(Limits::new(2.0, turn_rate, 1).in_plane(Plane::Xy));
        for &ang in &headings {
            let start = pose(Vec3::ZERO, Quat::from_axis_angle(Vec3::Z, ang));
            let s = avoid(start, Vec3::Y, 1.0, 4, lim);
            check_finite_unit(s, "touching heading sweep")?;
            let next = start.translation + s.velocity * lim.dt();
            let min_d = seg_min_dist(start.translation, next, Vec3::Y, Some(Plane::Xy));
            if min_d < 1.0 {
                return Err(format!(
                    "law(a) touching heading={ang} turn={turn_rate}: min_d={min_d} < 1.0"
                ));
            }
            let fwd = forward_for(start.rotation, Some(Plane::Xy));
            let straight_min = seg_min_dist(start.translation, fwd * 2.0, Vec3::Y, Some(Plane::Xy));
            if straight_min >= 1.0 && (s.velocity.length() - 2.0).abs() > 1e-4 {
                return Err(format!(
                    "law(b) touching heading={ang} turn={turn_rate}: straight clear (min={straight_min}) but speed {} != 2.0",
                    s.velocity.length()
                ));
            }
        }
    }

    // Law (c): mover starting inside and facing outward (or tangent/center), or able to turn,
    // makes outward progress every tick and is outside within a stated tick bound.
    let obs = Vec3::ZERO;
    let r = 2.0f32;
    let speed = 1.0f32;
    let hz = 5u32; // dt = 0.2, step = 0.2 -> ceil(r / step) = 10 ticks
    for &plane in &[Some(Plane::Xy), Some(Plane::Xz), None] {
        let starts: Vec<(&str, Vec3, Quat)> = match plane {
            Some(Plane::Xy) => vec![
                ("center", Vec3::ZERO, Quat::IDENTITY),
                ("outward", Vec3::new(0.8, 0.0, 0.0), Quat::IDENTITY),
                (
                    "outward 60deg",
                    Vec3::new(0.8, 0.0, 0.0),
                    Quat::from_axis_angle(Vec3::Z, 1.0),
                ),
                ("tangent", Vec3::new(0.0, -0.8, 0.0), Quat::IDENTITY),
                ("inward 180", Vec3::new(-0.8, 0.0, 0.0), Quat::IDENTITY),
                ("inward 135", Vec3::new(-0.6, -0.6, 0.0), Quat::IDENTITY),
            ],
            Some(Plane::Xz) | None => vec![
                ("center", Vec3::ZERO, Quat::IDENTITY),
                ("outward", Vec3::new(0.0, 0.0, -0.8), Quat::IDENTITY),
                ("tangent", Vec3::new(0.8, 0.0, 0.0), Quat::IDENTITY),
                ("inward 180", Vec3::new(0.0, 0.0, 0.8), Quat::IDENTITY),
            ],
            _ => unreachable!(),
        };
        for (label, pos, rot) in starts {
            for &turn_rate in &[0.0f32, 1.0, 5.0] {
                let lim = mutate(Limits::new(speed, turn_rate, hz).with_plane(plane));
                let step = speed * lim.dt();
                let fwd0 = forward_for(rot, plane);
                let outward_dot0 = pos.dot(fwd0);
                // Strictly inward with turn_rate == 0: must hold still rather than go deeper.
                if outward_dot0 < -1e-6 && turn_rate == 0.0 {
                    let s = avoid(pose(pos, rot), obs, r, 4, lim);
                    if s.velocity != Vec3::ZERO {
                        return Err(format!(
                            "law(c) {label} plane={plane:?} turn=0 moved inward: {:?}",
                            s.velocity
                        ));
                    }
                    continue;
                }
                let turn_ticks = if outward_dot0 < 0.0 {
                    ((core::f32::consts::FRAC_PI_2 / (turn_rate * lim.dt())).ceil() as u32) + 2
                } else {
                    0
                };
                let max_ticks = turn_ticks + ((r / step).ceil() as u32) + 2;
                let mut cur = pose(pos, rot);
                let mut exited = false;
                for tick in 0..max_ticks {
                    let dist0 = (cur.translation - obs).length();
                    if dist0 >= r {
                        exited = true;
                        break;
                    }
                    let f0 = forward_for(cur.rotation, plane);
                    let align0 = if dist0 > 0.0 {
                        (cur.translation - obs).dot(f0) / dist0
                    } else {
                        1.0
                    };
                    let s = avoid(cur, obs, r, 4, lim);
                    check_finite_unit(s, label)?;
                    let next = step_pose(cur, s, lim.dt());
                    let dist1 = (next.translation - obs).length();
                    let f1 = forward_for(next.rotation, plane);
                    let align1 = if dist0 > 0.0 {
                        (cur.translation - obs).dot(f1) / dist0
                    } else {
                        1.0
                    };
                    if dist1 + 1e-6 < dist0 {
                        return Err(format!(
                            "law(c) {label} plane={plane:?} turn={turn_rate} tick={tick}: moved deeper ({dist1} < {dist0})"
                        ));
                    }
                    let made_pos_progress = dist1 > dist0 + 1e-5;
                    let made_turn_progress = align1 > align0 + 1e-5;
                    if !made_pos_progress && !made_turn_progress {
                        return Err(format!(
                            "law(c) {label} plane={plane:?} turn={turn_rate} tick={tick}: no outward progress (dist {dist0}->{dist1}, align {align0}->{align1})"
                        ));
                    }
                    cur = next;
                }
                if !exited && (cur.translation - obs).length() < r {
                    return Err(format!(
                        "law(c) {label} plane={plane:?} turn={turn_rate}: still inside after {max_ticks} ticks (dist={})",
                        (cur.translation - obs).length()
                    ));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn avoid_travel_and_escape_laws() {
    check_avoid_laws(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_avoid_slows_clear_refused() {
    let err = check_avoid_laws(|l| l.seeded(Fault::AvoidSlowsClear)).unwrap_err();
    assert!(
        err.contains("touching Y") || err.contains("law(b)"),
        "{err}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_avoid_uncapped_laws_refused() {
    let err = check_avoid_laws(|l| l.seeded(Fault::AvoidUncapped)).unwrap_err();
    assert!(err.contains("law(a)"), "{err}");
}

// ---------------------------------------------------------------------------
// Every refusal names argument, value, and repair
// ---------------------------------------------------------------------------

fn expect_refusal(label: &str, must_contain: &[&str], f: impl FnOnce()) -> Result<(), String> {
    let msg = panic_msg(f).ok_or_else(|| format!("{label}: expected refusal, but succeeded"))?;
    for &needle in must_contain {
        if !msg.contains(needle) {
            return Err(format!(
                "{label}: refusal {msg:?} did not contain {needle:?}"
            ));
        }
    }
    Ok(())
}

fn check_all_refusals(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let lim_xy = mutate(Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy));
    let bad_q = Quat {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 2.0,
    };
    let bad_pose_rot = pose(Vec3::ZERO, bad_q);
    let bad_pose_pos = pose(Vec3::new(f32::NAN, 0.0, 0.0), Quat::IDENTITY);
    let nan_v = Vec3::new(f32::NAN, 0.0, 0.0);

    // Limits::new refusals
    expect_refusal(
        "Limits::new max_speed",
        &["max_speed", "-1", "pass a finite value >= 0"],
        || {
            let _ = Limits::new(-1.0, 1.0, 60);
        },
    )?;
    expect_refusal(
        "Limits::new turn_rate",
        &["turn_rate", "NaN", "pass a finite value >= 0"],
        || {
            let _ = Limits::new(1.0, f32::NAN, 60);
        },
    )?;
    expect_refusal(
        "Limits::new hz",
        &["hz", "0", "pass a positive tick rate"],
        || {
            let _ = Limits::new(1.0, 1.0, 0);
        },
    )?;

    // Pose translation & rotation refusals
    expect_refusal(
        "seek bad pose translation",
        &["from.translation", "NaN", "replace NaN or infinite"],
        || {
            let _ = seek(bad_pose_pos, Vec3::X, 0.01, lim_xy);
        },
    )?;
    expect_refusal(
        "seek bad pose rotation",
        &["from.rotation", "2.0", "normalize the rotation"],
        || {
            let _ = seek(bad_pose_rot, Vec3::X, 0.01, lim_xy);
        },
    )?;
    expect_refusal(
        "seek bad target",
        &["target", "NaN", "replace NaN or infinite"],
        || {
            let _ = seek(Pose::IDENTITY, nan_v, 0.01, lim_xy);
        },
    )?;
    expect_refusal(
        "seek bad reached",
        &["reached", "-0.5", "pass a finite value >= 0"],
        || {
            let _ = seek(Pose::IDENTITY, Vec3::X, -0.5, lim_xy);
        },
    )?;

    // arrive slow_radius refusals
    expect_refusal(
        "arrive bad slow_radius",
        &[
            "slow_radius",
            "0.5",
            "reached",
            "1",
            "set `slow_radius` above `reached` or to 0.0",
        ],
        || {
            let _ = arrive(Pose::IDENTITY, Vec3::new(5.0, 0.0, 0.0), 0.5, 1.0, lim_xy);
        },
    )?;

    // flee, pursue, evade, avoid, wander scalar/vector refusals
    expect_refusal(
        "flee bad radius",
        &["radius", "-1", "pass a finite value >= 0"],
        || {
            let _ = flee(Pose::IDENTITY, Vec3::X, -1.0, lim_xy);
        },
    )?;
    expect_refusal(
        "pursue bad stop",
        &["stop", "-0.2", "pass a finite value >= 0"],
        || {
            let _ = pursue(Pose::IDENTITY, Vec3::X, Vec3::ZERO, 10, -0.2, lim_xy);
        },
    )?;
    expect_refusal(
        "evade bad r",
        &["r", "-0.3", "pass a finite value >= 0"],
        || {
            let _ = evade(Pose::IDENTITY, Vec3::X, Vec3::ZERO, -0.3, 10, lim_xy);
        },
    )?;
    expect_refusal(
        "avoid bad radius",
        &["radius", "-0.4", "pass a finite value >= 0"],
        || {
            let _ = avoid(Pose::IDENTITY, Vec3::X, -0.4, 4, lim_xy);
        },
    )?;
    expect_refusal(
        "wander bad pose rotation",
        &["from.rotation", "2.0", "normalize the rotation"],
        || {
            let _ = wander(bad_pose_rot, |_| 0, lim_xy);
        },
    )?;

    // follow path & idx refusals
    expect_refusal(
        "follow empty path",
        &["path", "0", "pass at least one waypoint"],
        || {
            let _ = follow(Pose::IDENTITY, &[], 0, 0.5, 0.01, lim_xy);
        },
    )?;
    expect_refusal(
        "follow idx out of range",
        &["idx", "2", "1", "pass an index below `path.len()`"],
        || {
            let _ = follow(Pose::IDENTITY, &[Vec3::X], 2, 0.5, 0.01, lim_xy);
        },
    )?;
    expect_refusal(
        "follow non-finite waypoint",
        &["path[0]", "NaN", "replace NaN or infinite"],
        || {
            let _ = follow(Pose::IDENTITY, &[nan_v], 0, 0.5, 0.01, lim_xy);
        },
    )?;

    // blend_weighted refusals
    expect_refusal(
        "blend_weighted non-finite vel",
        &["steers[0].velocity", "NaN", "replace NaN or infinite"],
        || {
            let _ = blend_weighted(
                Pose::IDENTITY,
                &[(Steer::new(nan_v, Quat::IDENTITY), 1.0)],
                lim_xy,
            );
        },
    )?;
    expect_refusal(
        "blend_weighted non-unit facing",
        &[
            "steers[0].facing",
            "2.0",
            "normalize the candidate's facing",
        ],
        || {
            let _ = blend_weighted(
                Pose::IDENTITY,
                &[(Steer::new(Vec3::ZERO, bad_q), 1.0)],
                lim_xy,
            );
        },
    )?;
    expect_refusal(
        "blend_weighted negative weight",
        &["steers[0].1", "-2", "pass a finite weight >= 0"],
        || {
            let _ = blend_weighted(Pose::IDENTITY, &[(Steer::ZERO, -2.0)], lim_xy);
        },
    )?;

    // blend_priority refusals
    expect_refusal(
        "blend_priority empty",
        &["steers", "0", "pass at least one candidate"],
        || {
            let _ = blend_priority(Pose::IDENTITY, &[], 0.0, lim_xy);
        },
    )?;
    expect_refusal(
        "blend_priority non-finite vel",
        &["steers[0].velocity", "NaN", "replace NaN or infinite"],
        || {
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(nan_v, Quat::IDENTITY)],
                0.0,
                lim_xy,
            );
        },
    )?;
    expect_refusal(
        "blend_priority non-unit facing",
        &[
            "steers[0].facing",
            "2.0",
            "normalize the candidate's facing",
        ],
        || {
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(Vec3::ZERO, bad_q)],
                0.0,
                lim_xy,
            );
        },
    )?;
    expect_refusal(
        "blend_priority overspeed",
        &[
            "steers[0].velocity",
            "100",
            "5",
            "clamp the candidate's velocity to `max_speed`",
        ],
        || {
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(Vec3::new(100.0, 0.0, 0.0), Quat::IDENTITY)],
                0.0,
                lim_xy,
            );
        },
    )?;
    expect_refusal(
        "blend_priority off-plane vel",
        &[
            "steers[0].velocity",
            "0.5",
            "project the candidate's velocity onto the plane of its limits",
        ],
        || {
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(Vec3::new(1.0, 0.0, 0.5), Quat::IDENTITY)],
                0.0,
                lim_xy,
            );
        },
    )?;
    expect_refusal(
        "blend_priority tilted facing",
        &[
            "steers[0].facing",
            "flatten the candidate's facing onto the plane of its limits",
        ],
        || {
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(Vec3::ZERO, Quat::from_axis_angle(Vec3::X, 0.2))],
                0.0,
                lim_xy,
            );
        },
    )?;

    // school_each refusals
    let mut sim = Sim::new::<SchoolScene>(vec![Pose::IDENTITY], 1, Identity::default()).unwrap();
    let e0 = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let rule = SchoolRule::new(2.0, 4, lim_xy);
    let mut res = Ok(());
    sim.edit(|w| {
        let ghost = w.spawn(());
        let view = spatial::of(w);
        res = expect_refusal(
            "school_each out.len mismatch",
            &[
                "out.len()",
                "0",
                "movers.len()",
                "1",
                "resize `out` to match `movers.len()`",
            ],
            || {
                let mut empty: [Steer; 0] = [];
                school_each(&view, &[e0], &rule, &mut empty);
            },
        )
        .and_then(|()| {
            expect_refusal(
                "school_each missing WorldPose",
                &[
                    "movers[0]",
                    "WorldPose",
                    "spawn `Transform` and propagate poses before calling `school_each`",
                ],
                || {
                    let mut out = [Steer::ZERO];
                    school_each(&view, &[ghost], &rule, &mut out);
                },
            )
        })
        .and_then(|()| {
            expect_refusal(
                "school_each bad radius",
                &["rule.radius", "-3", "pass a finite value >= 0"],
                || {
                    let mut out = [Steer::ZERO];
                    school_each(&view, &[e0], &SchoolRule::new(-3.0, 4, lim_xy), &mut out);
                },
            )
        });
    });
    res
}

#[test]
fn every_refusal_states_argument_value_and_repair() {
    check_all_refusals(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_bare_refusal_refused() {
    let err = check_all_refusals(|l| l.seeded(Fault::BareRefusal)).unwrap_err();
    assert!(err.contains("did not contain"), "{err}");
}

// ---------------------------------------------------------------------------
// Wander keeps no mutable state in the crate (test owns the Cell)
// ---------------------------------------------------------------------------

#[test]
fn wander_keeps_no_crate_state_and_test_cell_diverges() {
    // Crate sources must keep no thread-local or interior-mutable state (P12).
    for (name, src) in [
        ("lib.rs", include_str!("../src/lib.rs")),
        ("behaviours.rs", include_str!("../src/behaviours.rs")),
        ("motion.rs", include_str!("../src/motion.rs")),
        ("school.rs", include_str!("../src/school.rs")),
    ] {
        for forbidden in [
            "thread_local!",
            "StatefulWander",
            "Cell<",
            "RefCell<",
            "static mut",
        ] {
            assert!(
                !src.contains(forbidden),
                "crate source {name} retains forbidden state marker `{forbidden}`"
            );
        }
    }

    let lim = Limits::new(4.0, 6.0, 20).in_plane(Plane::Xy);
    // Pure roll yields identical outputs across interleaved calls.
    let run_pure = |roll: &dyn Fn(u32) -> u64| -> Vec<[u32; 7]> {
        let mut p = Pose::IDENTITY;
        let mut out = Vec::with_capacity(20);
        for _ in 0..20 {
            let s = wander(p, roll, lim);
            out.push(steer_bits(s));
            p = step_pose(p, s, lim.dt());
        }
        out
    };
    let a = run_pure(&|i| 0xfeed_face_u64.wrapping_add(u64::from(i)));
    let b = run_pure(&|i| 0xfeed_face_u64.wrapping_add(u64::from(i)));
    assert_eq!(a, b);

    // A test-owned Cell passed to real `wander` diverges between two identical runs.
    let state = Cell::new(0u64);
    let stateful_roll = |i: u32| {
        let s = state.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
        state.set(s);
        let z = (s ^ (s >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        (z ^ (z >> 31)) ^ u64::from(i)
    };
    let s1 = run_pure(&stateful_roll);
    let s2 = run_pure(&stateful_roll);
    assert_ne!(s1, s2, "test-owned stateful roll must diverge across runs");
}

// ---------------------------------------------------------------------------
// Documented blend cap and priority fallback contracts
// ---------------------------------------------------------------------------

#[test]
fn doc_blend_weighted_speed_cap_and_priority_fallback() {
    // Weighted blend bounded by mover's max_speed, not by an individual behaviour's cap:
    // seek capped at 0.25X blended equally with flee at 1X yields exact 0.625X.
    let lim = Limits::new(1.0, 4.0, 1).in_plane(Plane::Xy);
    let sk = seek(Pose::IDENTITY, Vec3::new(0.25, 0.0, 0.0), 0.01, lim);
    let fl = flee(Pose::IDENTITY, Vec3::new(-0.5, 0.0, 0.0), 1.0, lim);
    assert_eq!(sk.velocity, Vec3::new(0.25, 0.0, 0.0));
    assert_eq!(fl.velocity, Vec3::new(1.0, 0.0, 0.0));
    let bl = blend_weighted(Pose::IDENTITY, &[(sk, 1.0), (fl, 1.0)], lim);
    assert_eq!(bl.velocity, Vec3::new(0.625, 0.0, 0.0));

    // Priority blend fallback returns the last candidate bit for bit when none pass thresh.
    let lim_p = Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy);
    let c0 = Steer::new(Vec3::new(0.1, 0.0, 0.0), Quat::IDENTITY);
    let c1 = Steer::new(
        Vec3::new(0.3, 0.0, 0.0),
        Quat::from_axis_angle(Vec3::Z, 0.2),
    );
    let c2 = Steer::new(
        Vec3::new(0.05, 0.0, 0.0),
        Quat::from_axis_angle(Vec3::Z, -0.3),
    );
    let fb_pos = blend_priority(Pose::IDENTITY, &[c0, c1, c2], 0.5, lim_p);
    assert_eq!(steer_bits(fb_pos), steer_bits(c2));

    // At thresh == 0 with all speeds zero and no turn > 2e-6 rad, still returns last candidate.
    let z0 = Steer::new(Vec3::ZERO, Quat::IDENTITY);
    let z1 = Steer::new(Vec3::ZERO, Quat::from_axis_angle(Vec3::Z, 1e-6));
    let z2 = Steer::new(
        Vec3::ZERO,
        Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: -1.0,
        },
    );
    let fb_zero = blend_priority(Pose::IDENTITY, &[z0, z1, z2], 0.0, lim_p);
    assert_eq!(steer_bits(fb_zero), steer_bits(z2));
}
