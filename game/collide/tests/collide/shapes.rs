//! Check 1: every pair of shapes, at 100,000 random placements with rotations,
//! against the reference (`reference.rs`); and the named cases.
//!
//! # Tolerances, and where each comes from
//!
//! `l` is a placement's local scale (the distance between the two centres, how
//! far each core reaches, both radii and the motion's length) and `p` how far
//! the shapes are from the world's origin.
//!
//! - **Overlap** is compared wherever the reference's gap is farther than
//!   `margin = 2^-26 (l + 2^-16 p)` from zero. The reference finds a least
//!   distance by 64 golden-section steps, to about 2^-40 of `l`; the crate's
//!   arithmetic is a few parts in 2^52 of its coordinates, which near `p` are
//!   2^-52 `p`. The margin is a hundred times both.
//! - **A sweep's contact** is where the reference's gap is at least `-margin`
//!   and at most `2^-28 (l + 2^-16 p) + 2^-22 t`: the crate stops within 2^-32
//!   of that scale (`pair.rs`), the reference's distance is within the margin,
//!   and the reported distance is rounded down to an `f32`, which moves the gap
//!   by at most one `f32` step of the distance, 2^-23 `t`.
//! - **A sweep's distance** agrees with the reference's first contact within
//!   `2^-16 (l + p 2^-16)` where the gap closes at more than 1/64 of the speed of
//!   the motion; a contact that grazes is checked by its gap alone, since there a
//!   gap within a tolerance is a long stretch of the motion.
//! - **A sweep's normal** points from the second shape to the first: moving the
//!   first along it by `2^-12 l` does not shrink the gap.
//! - **A start inside** reports distance zero, and moving the first shape along
//!   the normal by the depth leaves the two touching, within the margin and one
//!   `f32` step of the depth; the depth is the reference's shortest way out
//!   (`reference::depth`) within the same; and the point is on the second
//!   shape's surface within the margin and one `f32` step of its coordinates.
//! - **A start touching** reports distance zero with a normal that does not
//!   point into the second shape, or nothing where the motion closes the gap at
//!   less than 1/64 of its speed.
//! - **A graze**, where the reference's least gap along the motion is within the
//!   margin: where the reference touches, the sweep answers; where it does not,
//!   the sweep may answer nothing. An answer is checked as any other contact is,
//!   but for its distance. The grazes met are counted and printed.
//! - **No search runs out of steps** over the placements.

use super::reference::{self as r, first, gap, Core, Ref, V};
#[cfg(debug_assertions)]
use super::refused;
use super::{Check, Rng};
use exact_game_collide::{
    place_seeded, ray, sweep, sweep_traced, Placed, Seed, Shape, Touch, STEPS,
};
use exact_game_core::math::{Pose, Quat, Vec3};

const KINDS: [&str; 3] = ["sphere", "capsule", "box"];

/// Where the placements are made, and how big their shapes are.
#[derive(Clone, Copy)]
struct Scale {
    center: Vec3,
    spread: f32,
    size: f32,
}

const NEAR: Scale = Scale {
    center: Vec3::ZERO,
    spread: 1.5,
    size: 1.0,
};

/// What a run compared.
#[derive(Debug, Default)]
struct Seen {
    overlaps: u64,
    apart: u64,
    near_touching: u64,
    hits: u64,
    misses: u64,
    starts_inside: u64,
    grazing: u64,
    exhausted: u64,
}

fn shifted(x: &Ref, v: V) -> Ref {
    Ref {
        core: x.core.shifted(v),
        r: x.r,
    }
}

fn is_box(x: &Ref) -> bool {
    matches!(x.core, Core::B { .. })
}

/// The reference's gap, from the separating axes between two boxes (which is
/// the distance where it is above zero along a face's or an edge's axis, and
/// at most the distance elsewhere).
fn gap_of(a: &Ref, b: &Ref) -> f64 {
    match is_box(a) && is_box(b) {
        true => r::separation(&a.core, &b.core),
        false => gap(a, b),
    }
}

fn compare(
    kinds: (u64, u64),
    n: u32,
    scale: Scale,
    seeds: &[Seed],
    seed: u64,
) -> Result<Seen, String> {
    let mut rng = Rng(seed ^ (kinds.0 * 3 + kinds.1).wrapping_mul(0x5851_f42d));
    let mut seen = Seen::default();
    for i in 0..n {
        let (ka, kb) = if rng.chance(0.5) {
            kinds
        } else {
            (kinds.1, kinds.0)
        };
        let (sa, sb) = (rng.shape(ka, scale.size), rng.shape(kb, scale.size));
        let mut offset = || match rng.chance(0.3) {
            true => rng.v(-0.5, 0.5) * scale.size,
            false => Vec3::ZERO,
        };
        let (oa, ob) = (offset(), offset());
        let pa = rng.pose(scale.center, scale.spread, ka == 2);
        let pb = rng.pose(scale.center, scale.spread, kb == 2);
        let motion = match rng.chance(0.5) {
            true => {
                (pb.translation - pa.translation) * rng.f(0.0, 2.0) + rng.v(-0.3, 0.3) * scale.size
            }
            false => rng.v(-1.0, 1.0) * (scale.spread * 3.0),
        };
        let case = format!(
            "placement {i}: a {} {sa:?} at {oa:?} by {pa:?}, a {} {sb:?} at {ob:?} by {pb:?}, \
             moved by {motion:?}",
            KINDS[ka as usize], KINDS[kb as usize]
        );
        let ia = place_seeded(&sa, oa, &pa, seeds).map_err(|e| format!("{case}: {e}"))?;
        let ib = place_seeded(&sb, ob, &pb, seeds).map_err(|e| format!("{case}: {e}"))?;
        let (ra, rb) = (r::place(&sa, oa, &pa), r::place(&sb, ob, &pb));
        one(&ia, &ib, &ra, &rb, motion, &mut seen).map_err(|why| format!("{case}: {why}"))?;
    }
    Ok(seen)
}

/// Compares one placement: its overlap, and its sweep along `motion`.
fn one(ia: &Placed, ib: &Placed, ra: &Ref, rb: &Ref, motion: Vec3, seen: &mut Seen) -> Check {
    let ((ca, ea), (cb, eb)) = (ra.core.reach(), rb.core.reach());
    let (v, length) = (r::wide(motion), r::len(r::wide(motion)));
    let l = r::most(r::sub(ca, cb)) + ea + eb + ra.r + rb.r + length;
    let p = r::most(ca).max(r::most(cb));
    let scale = l + p / 65_536.0;
    let margin = scale / 67_108_864.0;
    let g0 = gap_of(ra, rb);
    let overlap = exact_game_collide::overlaps(ia, ib);
    if g0.abs() <= margin {
        seen.near_touching += 1;
    } else {
        ensure!(
            overlap == (g0 < 0.0),
            "the crate says they overlap: {overlap}; the reference's gap is {g0:e}"
        );
        match overlap {
            true => seen.overlaps += 1,
            false => seen.apart += 1,
        }
    }
    let (found, out) = sweep_traced(ia, motion, ib, STEPS);
    seen.exhausted += u64::from(out);
    // The normal at a stop points from the second shape to the first: moving the
    // first along it does not shrink the gap.
    let outward = |t: &Touch, at: &Ref, g: f64| {
        let nudge = shifted(at, r::mul(r::wide(t.normal), l / 4096.0));
        ensure!(
            gap_of(&nudge, rb) >= g - margin,
            "the normal {:?} at {} points into the second shape",
            t.normal,
            t.distance
        );
        Ok(())
    };
    if g0 < -margin {
        seen.starts_inside += 1;
        let Some(t) = found else {
            return Err("they start inside each other and the sweep found nothing".to_string());
        };
        ensure!(
            t.distance == 0.0,
            "a sweep that starts inside reported {t:?}"
        );
        let out = shifted(ra, r::mul(r::wide(t.normal), f64::from(t.depth)));
        let after = gap_of(&out, rb);
        let slack = margin + f64::from(t.depth) / 1_048_576.0;
        ensure!(
            after.abs() <= slack || is_box(ra) && is_box(rb) && after >= -slack,
            "moved out along {:?} by {}, the gap is {after:e}, not zero",
            t.normal,
            t.depth
        );
        let least = r::depth(ra, rb);
        ensure!(
            (f64::from(t.depth) - least).abs() <= slack,
            "a start inside reports a way out of {} along {:?}, and the reference's shortest \
             is {least}",
            t.depth,
            t.normal
        );
        let point = r::wide(t.point);
        let off = r::signed(point, rb);
        ensure!(
            off.abs() <= margin + r::most(point) / 8_388_608.0,
            "a start inside reports the point {:?}, {off:e} from the second shape's surface",
            t.point
        );
        return Ok(());
    }
    if g0 <= margin {
        match found {
            Some(t) => {
                ensure!(
                    t.distance == 0.0,
                    "they start touching, and the sweep found {t:?}"
                );
                outward(&t, ra, g0)?;
            }
            None if length > 0.0 => {
                let step = length.min(l / 1024.0);
                let dir = r::mul(v, 1.0 / length);
                let g = gap_of(&shifted(ra, r::mul(dir, step)), rb);
                ensure!(
                    g >= -(margin + step / 64.0),
                    "they start touching, the motion closes the gap to {g:e} in {step:e}, \
                     and the sweep found nothing"
                );
            }
            None => {}
        }
        return Ok(());
    }
    if length == 0.0 {
        ensure!(found.is_none(), "a sweep of no length found {found:?}");
        return Ok(());
    }
    let dir = r::mul(v, 1.0 / length);
    let contact = match is_box(ra) && is_box(rb) {
        true => {
            let wide = r::boxes_first(&ra.core, dir, length, &rb.core, margin);
            let exact = r::boxes_first(&ra.core, dir, length, &rb.core, 0.0);
            let narrow = r::boxes_first(&ra.core, dir, length, &rb.core, -margin);
            match (wide, narrow) {
                (None, _) => r::Contact {
                    at: None,
                    least: 1.0,
                },
                (Some(_), Some(_)) => r::Contact {
                    at: exact,
                    least: -1.0,
                },
                (Some(_), None) => r::Contact {
                    at: None,
                    least: 0.0,
                },
            }
        }
        false => first(ra, dir, length, rb),
    };
    // Where the sweep stopped: the gap there, near zero and not below it.
    let stop = |t: &Touch| {
        let d = f64::from(t.distance);
        let there = shifted(ra, r::mul(dir, d));
        let g = gap_of(&there, rb);
        let upper = scale / 268_435_456.0 + d / 4_194_304.0;
        ensure!(
            g >= -margin && g <= upper + margin,
            "the sweep stops at {d} where the reference's gap is {g:e}, outside [-{margin:e}, \
             {upper:e}]; the reference's contact is at {:?}",
            contact.at
        );
        outward(t, &there, g)
    };
    if contact.least.abs() <= margin {
        seen.grazing += 1;
        return match (found, contact.at) {
            (Some(t), _) => stop(&t),
            (None, Some(at)) => Err(format!(
                "at a graze the reference touches at {at} (its least gap is {:e}), and the \
                 sweep found nothing",
                contact.least
            )),
            (None, None) => Ok(()),
        };
    }
    let Some(at) = contact.at else {
        seen.misses += 1;
        ensure!(
            found.is_none(),
            "the reference finds no contact (its least gap is {:e}) and the sweep found {found:?}",
            contact.least
        );
        return Ok(());
    };
    seen.hits += 1;
    let Some(t) = found else {
        return Err(format!(
            "the reference finds a contact at {at} and the sweep found none"
        ));
    };
    stop(&t)?;
    let d = f64::from(t.distance);
    let step = (l / 1024.0).min(at);
    let closing = match step > 0.0 {
        true => {
            (gap_of(&shifted(ra, r::mul(dir, at - step)), rb)
                - gap_of(&shifted(ra, r::mul(dir, at)), rb))
                / step
        }
        false => 1.0,
    };
    if closing > 1.0 / 64.0 {
        let tol = scale / 65_536.0;
        ensure!(
            (d - at).abs() <= tol,
            "the sweep stops at {d}, the reference at {at}: past {tol:e} apart"
        );
    }
    Ok(())
}

fn every_pair(n: u32, scale: Scale, seeds: &[Seed]) -> Check {
    let (mut placements, mut grazes, mut exhausted) = (0, 0, 0);
    for a in 0..3 {
        for b in a..3 {
            let seen = compare((a, b), n, scale, seeds, 0x00c0_111d)?;
            placements += u64::from(n);
            grazes += seen.grazing;
            exhausted += seen.exhausted;
            let compared = seen.overlaps + seen.apart;
            eprintln!("{} and {}: {seen:?}", KINDS[a as usize], KINDS[b as usize]);
            ensure!(
                seen.exhausted == 0,
                "{} and {}: {} searches ran out of steps",
                KINDS[a as usize],
                KINDS[b as usize],
                seen.exhausted
            );
            ensure!(
                seen.near_touching * 100 < u64::from(n) && seen.overlaps * 10 > compared,
                "{} and {}: {seen:?} compares too little",
                KINDS[a as usize],
                KINDS[b as usize]
            );
        }
    }
    println!(
        "{placements} placements: {grazes} grazes met, each answer there checked; {exhausted} \
         searches out of steps"
    );
    Ok(())
}

#[test]
fn every_pair_agrees_with_the_reference() {
    every_pair(100_000, NEAR, &[]).unwrap();
}

#[test]
fn shapes_far_from_the_origin_agree() {
    let far = Scale {
        center: Vec3::new(1.0e6, -1.0e6, 1.0e6),
        ..NEAR
    };
    every_pair(10_000, far, &[]).unwrap();
}

#[test]
fn tiny_shapes_agree() {
    let tiny = Scale {
        center: Vec3::ZERO,
        spread: 1.5e-4,
        size: 1.0e-4,
    };
    every_pair(10_000, tiny, &[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_capsule_tested_as_its_bounding_sphere_is_refused() {
    refused(
        compare((1, 2), 2_000, NEAR, &[Seed::CapsuleAsSphere], 1),
        "the reference",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_way_out_sought_along_faces_alone_is_refused() {
    refused(
        compare((2, 2), 2_000, NEAR, &[Seed::FaceAxesOnly], 1),
        "the reference's shortest",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_start_inside_that_reports_an_inner_point_is_refused() {
    refused(
        compare((0, 2), 2_000, NEAR, &[Seed::WitnessInside], 1),
        "from the second shape's surface",
    );
}

fn at(translation: Vec3, rotation: Quat) -> Pose {
    Pose {
        translation,
        rotation,
        scale: Vec3::ONE,
    }
}

fn placed(shape: Shape, pose: Pose) -> Placed {
    Placed::new(&shape, Vec3::ZERO, &pose).unwrap()
}

fn close(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

fn close3(a: Vec3, b: Vec3, tol: f32) -> bool {
    close(a.x, b.x, tol) && close(a.y, b.y, tol) && close(a.z, b.z, tol)
}

#[test]
fn parallel_capsules() {
    let q = Quat::from_axis_angle(Vec3::new(0.6, 0.0, 0.8), 0.7);
    let across = q.rotate(Vec3::X);
    let along = q.rotate(Vec3::Y);
    let capsule = Shape::Capsule {
        radius: 0.5,
        half_height: 1.0,
    };
    let a = placed(capsule, at(Vec3::new(3.0, 1.0, -2.0), q));
    for (apart, touching) in [(0.999, true), (1.001, false), (0.5, true), (1.5, false)] {
        let to = Vec3::new(3.0, 1.0, -2.0) + across * apart + along * 0.7;
        let b = placed(capsule, at(to, q));
        assert_eq!(
            exact_game_collide::overlaps(&a, &b),
            touching,
            "{apart} apart"
        );
        assert_eq!(
            exact_game_collide::overlaps(&b, &a),
            touching,
            "{apart} apart"
        );
    }
    let b = placed(
        capsule,
        at(Vec3::new(3.0, 1.0, -2.0) + across * 3.0 + along * 0.7, q),
    );
    let t = sweep(&a, across * 5.0, &b).expect("a contact");
    assert!(close(t.distance, 2.0, 1e-5), "{t:?}");
    assert!(close3(t.normal, -across, 1e-5), "{t:?}");
}

#[test]
fn a_sphere_at_a_boxs_corner_and_edge() {
    let q = Quat::from_axis_angle(Vec3::new(0.0, 0.6, 0.8), 1.1);
    let cube = placed(Shape::Box { half: Vec3::ONE }, at(Vec3::ZERO, q));
    let ball = |c: Vec3| placed(Shape::Sphere { radius: 0.5 }, at(c, Quat::IDENTITY));
    for (corner, out) in [
        (Vec3::ONE, Vec3::ONE.normalize_or_zero()),
        (
            Vec3::new(1.0, 1.0, 0.3),
            Vec3::new(1.0, 1.0, 0.0).normalize_or_zero(),
        ),
    ] {
        let (corner, out) = (q.rotate(corner), q.rotate(out));
        for (k, touching) in [(0.499, true), (0.501, false)] {
            let b = ball(corner + out * k);
            assert_eq!(exact_game_collide::overlaps(&b, &cube), touching, "{k} out");
        }
        let b = ball(corner + out * 2.0);
        let t = sweep(&b, out * -3.0, &cube).expect("a contact");
        assert!(close(t.distance, 1.5, 1e-5), "{t:?}");
        assert!(close3(t.normal, out, 1e-5), "{t:?}");
        assert!(close3(t.point, corner, 1e-5), "{t:?}");
    }
}

#[test]
fn a_sweep_that_starts_touching() {
    let cube = placed(Shape::Box { half: Vec3::ONE }, Pose::IDENTITY);
    let b = placed(
        Shape::Sphere { radius: 0.5 },
        at(Vec3::new(1.5, 0.2, 0.0), Quat::IDENTITY),
    );
    let t = sweep(&b, Vec3::new(-1.0, 0.0, 0.0), &cube).expect("closing on it");
    assert_eq!((t.distance, t.depth), (0.0, 0.0));
    assert!(close3(t.normal, Vec3::X, 1e-6), "{t:?}");
    assert_eq!(
        sweep(&b, Vec3::new(1.0, 0.0, 0.0), &cube),
        None,
        "moving away"
    );
    assert_eq!(
        sweep(&b, Vec3::new(0.0, 0.3, 0.2), &cube),
        None,
        "moving along it"
    );
}

#[test]
fn a_sweep_that_starts_inside() {
    let cube = placed(Shape::Box { half: Vec3::ONE }, Pose::IDENTITY);
    let b = placed(
        Shape::Sphere { radius: 0.5 },
        at(Vec3::new(0.7, 0.1, 0.0), Quat::IDENTITY),
    );
    for motion in [
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(-3.0, 1.0, 0.0),
        Vec3::ZERO,
    ] {
        let t = sweep(&b, motion, &cube).expect("inside");
        assert_eq!(t.distance, 0.0);
        assert!(close(t.depth, 0.8, 1e-6), "{t:?}");
        assert!(close3(t.normal, Vec3::X, 1e-6), "{t:?}");
    }
    let capsule = Shape::Capsule {
        radius: 0.25,
        half_height: 0.5,
    };
    let c = placed(capsule, at(Vec3::new(0.0, 0.9, 0.0), Quat::IDENTITY));
    let t = sweep(&c, Vec3::ZERO, &cube).expect("inside");
    assert!(
        close(t.depth, 0.85, 1e-6) && close3(t.normal, Vec3::Y, 1e-6),
        "{t:?}"
    );
}

#[test]
fn a_zero_length_sweep() {
    let cube = placed(Shape::Box { half: Vec3::ONE }, Pose::IDENTITY);
    let apart = placed(
        Shape::Sphere { radius: 0.5 },
        at(Vec3::new(3.0, 0.0, 0.0), Quat::IDENTITY),
    );
    assert_eq!(sweep(&apart, Vec3::ZERO, &cube), None);
    let touching = placed(
        Shape::Sphere { radius: 0.5 },
        at(Vec3::new(1.5, 0.0, 0.0), Quat::IDENTITY),
    );
    assert_eq!(sweep(&touching, Vec3::ZERO, &cube), None);
}

#[test]
fn rays_enter_where_the_reference_says() {
    let q = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), 0.4);
    let cube = placed(
        Shape::Box { half: Vec3::ONE },
        at(Vec3::new(5.0, 0.0, 0.0), q),
    );
    let face = q.rotate(Vec3::X);
    let origin = Vec3::new(5.0, 0.0, 0.0) + face * 4.0;
    let t = ray(origin, -face * 7.0, 10.0, &cube).expect("the face");
    assert!(
        close(t.distance, 3.0, 1e-5) && close3(t.normal, face, 1e-5),
        "{t:?}"
    );
    let inside = ray(Vec3::new(5.0, 0.0, 0.0), Vec3::X, 10.0, &cube).expect("inside");
    assert_eq!((inside.distance, inside.normal), (0.0, Vec3::ZERO));
    assert_eq!(ray(origin, face, 10.0, &cube), None, "pointing away");
    assert_eq!(ray(origin, -face, 2.5, &cube), None, "short of it");
}

#[test]
fn a_stretched_sphere_or_capsule_is_refused_by_name_and_a_box_is_not() {
    use exact_game_collide::Unplaced;
    let pose = Pose {
        scale: Vec3::new(1.0, 2.0, 1.0),
        ..Pose::IDENTITY
    };
    for shape in [
        Shape::Sphere { radius: 1.0 },
        Shape::Capsule {
            radius: 1.0,
            half_height: 1.0,
        },
    ] {
        let why = Placed::new(&shape, Vec3::ZERO, &pose).unwrap_err();
        assert!(matches!(why, Unplaced::Stretched { .. }), "{why:?}");
        assert!(why.to_string().contains("or use a box"), "{why}");
    }
    let cube = Placed::new(&Shape::Box { half: Vec3::ONE }, Vec3::ZERO, &pose).unwrap();
    let ball = placed(
        Shape::Sphere { radius: 0.5 },
        at(Vec3::new(0.0, 2.4, 0.0), Quat::IDENTITY),
    );
    assert!(
        exact_game_collide::overlaps(&cube, &ball),
        "a box stretched to 2 high"
    );
}
