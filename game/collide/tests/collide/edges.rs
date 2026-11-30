//! Check 1 at the shapes' edges: cases whose answers are known exactly, through
//! the real path (the pure tests, and the world's queries for each degenerate
//! shape): nearly parallel crossing cores, a search that runs out of steps,
//! where a start inside touches, tangencies, and shapes of zero height or
//! thickness. Each checks whether there is a hit, its distance and its normal.
//!
//! Tolerances: `1e-6` where the answer is a head-on contact (the sweep stops
//! within 2^-32 of the scale, then rounds down to an `f32`); `2^-12` where the
//! motion grazes, since there a gap within the sweep's tolerance `tol` is a
//! stretch of the motion as long as `sqrt(2 r tol)`.

use super::reference::{self as r, Ref};
#[cfg(debug_assertions)]
use super::refused;
use super::{registration, Check, Meter};
use exact_game_collide::{
    self as collide, overlaps, place_seeded, ray, sweep, sweep_traced, Cast, Collider, Filter,
    Placed, Probe, Ray, Seed, Shape, Touch, STEPS,
};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;

fn at(translation: Vec3) -> Pose {
    Pose {
        translation,
        ..Pose::IDENTITY
    }
}

fn turned(translation: Vec3, rotation: Quat) -> Pose {
    Pose {
        translation,
        rotation,
        ..Pose::IDENTITY
    }
}

fn placed(shape: Shape, pose: Pose) -> Placed {
    Placed::new(&shape, Vec3::ZERO, &pose).unwrap()
}

fn ball(c: Vec3) -> Placed {
    placed(Shape::Sphere { radius: 0.5 }, at(c))
}

/// A shape placed with seeds, which every test it enters honours.
fn seeded(shape: Shape, pose: Pose, seeds: &[Seed]) -> Placed {
    place_seeded(&shape, Vec3::ZERO, &pose, seeds).unwrap()
}

fn near(a: Vec3, b: Vec3, tol: f32) -> bool {
    (a.x - b.x).abs() <= tol && (a.y - b.y).abs() <= tol && (a.z - b.z).abs() <= tol
}

const HEAD_ON: f32 = 1e-6;
const GRAZE: f32 = 1.0 / 4096.0;

/// A hit at `distance` (at most, and within `tol` of it) with `normal`.
fn expect(found: Option<Touch>, distance: f32, normal: Vec3, tol: f32, what: &str) -> Check {
    let Some(t) = found else {
        return Err(format!("{what}: no hit, not one at {distance}"));
    };
    ensure!(
        t.distance <= distance && distance - t.distance <= tol && near(t.normal, normal, tol),
        "{what}: {t:?}, not a hit at {distance} with the normal {normal:?}"
    );
    Ok(())
}

fn none(found: Option<Touch>, what: &str) -> Check {
    ensure!(found.is_none(), "{what}: {found:?}, not no hit");
    Ok(())
}

/// Two capsules of `radius` whose cores cross at the origin, the second turned
/// about `z` by about `angle`; and the second lifted off the first's plane by
/// one and a half times the sum of their radii.
///
/// A sweep resolves a gap to 2^-32 of the scale, about 1e-9 here, so a radius
/// of 1e-10 is checked by `overlaps` alone, and one of 1e-6 by a sweep too: a
/// sweep of no length starts inside, as deep as the two radii, across both.
fn crossing(angle: f64, radius: f32, seeds: &[Seed]) -> Check {
    let thin = Shape::Capsule {
        radius,
        half_height: 1.0,
    };
    let a = seeded(thin, Pose::IDENTITY, seeds);
    let q = Quat {
        x: 0.0,
        y: 0.0,
        z: (angle * 0.5) as f32,
        w: 1.0,
    };
    let b = placed(thin, turned(Vec3::ZERO, q));
    ensure!(
        overlaps(&a, &b) && overlaps(&b, &a),
        "capsules of radius {radius:e} crossing at {angle:e} are not found to overlap"
    );
    let lifted = placed(thin, turned(Vec3::new(0.0, 0.0, 3.0 * radius), q));
    ensure!(
        !overlaps(&a, &lifted) && !overlaps(&lifted, &a),
        "capsules of radius {radius:e} apart by {radius:e} at {angle:e} are found to overlap"
    );
    if radius >= 1e-6 {
        let t = sweep(&a, Vec3::ZERO, &b);
        let deep = 2.0 * radius;
        ensure!(
            t.is_some_and(|t| t.distance == 0.0
                && (t.depth - deep).abs() <= deep * 1e-3
                && t.normal.z.abs() >= 0.999_999),
            "capsules of radius {radius:e} crossing at {angle:e}: a sweep of no length \
             answers {t:?}, not inside by {deep:e} across both"
        );
        ensure!(
            sweep(&a, Vec3::ZERO, &lifted).is_none(),
            "capsules of radius {radius:e} apart at {angle:e}: a sweep of no length found one"
        );
    }
    Ok(())
}

#[test]
fn capsules_crossing_nearly_parallel_overlap() {
    crossing(1e-8, 1e-10, &[]).unwrap();
    let mut angle = 1e-12;
    while angle <= 1.0001e-3 {
        crossing(angle, 1e-10, &[]).unwrap();
        crossing(angle, 1e-6, &[]).unwrap();
        angle *= 1.778_279_4;
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_segment_distance_from_the_determinant_is_refused() {
    refused(
        crossing(1e-8, 1e-10, &[Seed::LineDeterminant]),
        "are not found to overlap",
    );
}

/// A ball rolling at a box's top face from the side, level with it: it first
/// touches the edge at distance 2, at a graze, which takes the search about
/// seventeen steps. Given three, it runs out, and its answer says so: the
/// distance is known clear, not exact.
fn exhausted(seeds: &[Seed]) -> Check {
    let cube = placed(Shape::Box { half: Vec3::ONE }, Pose::IDENTITY);
    let mover = seeded(
        Shape::Sphere { radius: 0.5 },
        at(Vec3::new(-3.0, 1.5, 0.0)),
        seeds,
    );
    let motion = Vec3::new(6.0, 0.0, 0.0);
    let (found, out) = sweep_traced(&mover, motion, &cube, 3);
    let Some(t) = found else {
        return Err("given three steps it answered nothing".to_string());
    };
    ensure!(
        out,
        "the search did not run out of its three steps: {found:?}"
    );
    let there = r::place(
        &Shape::Sphere { radius: 0.5 },
        Vec3::ZERO,
        &at(Vec3::new(-3.0 + t.distance, 1.5, 0.0)),
    );
    let cube_ref = r::place(&Shape::Box { half: Vec3::ONE }, Vec3::ZERO, &Pose::IDENTITY);
    let gap = r::gap(&there, &cube_ref);
    ensure!(
        t.distance <= 2.0 && gap >= 0.0,
        "out of steps it answered {t:?}, where the gap is {gap:e}: not a distance known clear"
    );
    ensure!(
        !t.exact,
        "out of steps, the pure test says its distance {} is exact",
        t.distance
    );
    let (whole, out) = sweep_traced(&mover, motion, &cube, 64);
    ensure!(!out, "the search ran out of 64 steps");
    ensure!(
        whole.is_some_and(|t| t.exact),
        "with 64 steps the answer is not said to be exact: {whole:?}"
    );
    expect(whole, 2.0, Vec3::Y, GRAZE, "with 64 steps")
}

#[test]
fn a_search_that_runs_out_of_steps_answers_the_distance_known_clear() {
    exhausted(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_search_out_of_steps_that_answers_nothing_is_refused() {
    refused(exhausted(&[Seed::ExhaustedMisses]), "answered nothing");
    refused(exhausted(&[Seed::ExhaustedMisses]), "three steps");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_search_out_of_steps_that_says_it_is_exact_is_refused() {
    refused(exhausted(&[Seed::ClearAsExact]), "says its distance");
}

/// A box of half extent one at the origin.
struct Cube;

impl Game for Cube {
    type Args = ();
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, _: &()) {
        let cube = Collider::new(Shape::Box { half: Vec3::ONE });
        w.spawn((Transform(Pose::IDENTITY), cube));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The graze of [`exhausted`] through a world's `sweep`, its search given three
/// steps and then its whole budget: the first answer is the pure test's, and is
/// said to be known clear; the second is said to be exact.
fn exhausted_in_a_world(seeds: &[collide::Seed]) -> Check {
    let mut sim = Sim::new::<Cube>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    let mover = Shape::Sphere { radius: 0.5 };
    let from = at(Vec3::new(-3.0, 1.5, 0.0));
    let motion = Vec3::new(6.0, 0.0, 0.0);
    let pure = sweep_traced(&placed(mover, from), motion, &cube(), 3).0;
    sim.edit(|w| {
        #[cfg(debug_assertions)]
        seeds.iter().for_each(|s| collide::inject(w, *s));
        #[cfg(not(debug_assertions))]
        let _ = seeds;
        let key = w.capability::<Meter>().0;
        w.propagate();
        let cast = Cast {
            shape: mover,
            pose: from,
            motion,
            filter: Filter::ALL,
        };
        collide::search_steps(w, &key, 3);
        let short = collide::of(w).sweep(&cast);
        collide::search_steps(w, &key, STEPS);
        let whole = collide::of(w).sweep(&cast);
        ensure!(
            short.map(|h| h.distance) == pure.map(|t| t.distance),
            "given three steps the world's sweep answers {short:?}, and the pure test {pure:?}"
        );
        ensure!(
            short.is_some_and(|h| !h.exact),
            "given three steps the world's sweep says its distance is exact: {short:?}"
        );
        ensure!(
            whole.is_some_and(|h| h.exact),
            "given its whole budget the world's sweep does not say its distance is exact: \
             {whole:?}"
        );
        Ok(())
    })
}

fn cube() -> Placed {
    placed(Shape::Box { half: Vec3::ONE }, Pose::IDENTITY)
}

#[test]
fn a_worlds_sweep_says_when_its_distance_is_only_known_clear() {
    exhausted_in_a_world(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_worlds_sweep_that_drops_what_its_search_knew_is_refused() {
    refused(
        exhausted_in_a_world(&[Seed::ClearAsExact]),
        "says its distance is exact",
    );
}

/// A placed shape's reference twin.
fn twin(shape: Shape, pose: Pose) -> Ref {
    r::place(&shape, Vec3::ZERO, &pose)
}

/// Starts inside: the point reported is on the second shape's surface, where
/// the first touches it once moved out along the normal by the depth.
fn witnesses(seeds: &[Seed]) -> Check {
    let cube = Shape::Box { half: Vec3::ONE };
    let cases = [
        (
            Shape::Sphere { radius: 0.5 },
            Vec3::new(0.7, 0.1, 0.0),
            Vec3::new(1.0, 0.1, 0.0),
        ),
        (
            Shape::Capsule {
                radius: 0.25,
                half_height: 0.5,
            },
            Vec3::new(0.0, 0.9, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ),
        (
            Shape::Sphere { radius: 0.5 },
            Vec3::new(0.2, 0.1, 0.05),
            Vec3::new(1.0, 0.1, 0.05),
        ),
    ];
    for (shape, c, want) in cases {
        let a = seeded(shape, at(c), seeds);
        let t = sweep(&a, Vec3::ZERO, &placed(cube, Pose::IDENTITY)).ok_or("inside, and no hit")?;
        let off = r::signed(r::wide(t.point), &twin(cube, Pose::IDENTITY)).abs();
        ensure!(
            near(t.point, want, HEAD_ON) && off <= 1e-6,
            "a {shape:?} at {c:?} inside the box reports the point {:?}, {off:e} from the \
             box's surface, not {want:?}",
            t.point
        );
    }
    // A small box inside a large one: the point is on the large one's face.
    let small = seeded(
        Shape::Box {
            half: Vec3::splat(0.5),
        },
        at(Vec3::new(0.8, 0.0, 0.0)),
        seeds,
    );
    let t = sweep(&small, Vec3::ZERO, &placed(cube, Pose::IDENTITY))
        .ok_or("a box inside a box, and no hit")?;
    ensure!(
        (t.point.x - 1.0).abs() <= HEAD_ON
            && t.point.y.abs() <= 0.5 + HEAD_ON
            && t.point.z.abs() <= 0.5 + HEAD_ON
            && near(t.normal, Vec3::X, HEAD_ON)
            && (t.depth - 0.7).abs() <= HEAD_ON,
        "a box inside a box reports {t:?}, not a point of the face at x 1 and depth 0.7"
    );
    Ok(())
}

#[test]
fn a_start_inside_reports_a_point_on_the_second_shapes_surface() {
    witnesses(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_start_inside_that_reports_an_inner_point_is_refused() {
    refused(
        witnesses(&[Seed::WitnessInside]),
        "inside the box reports the point",
    );
}

/// Exact tangencies, through the pure tests.
fn tangencies(seeds: &[Seed]) -> Check {
    let s = |a: &Placed, m: Vec3, b: &Placed| sweep(a, m, b);
    let ball = |c: Vec3| seeded(Shape::Sphere { radius: 0.5 }, at(c), seeds);
    let cube = placed(Shape::Box { half: Vec3::ONE }, Pose::IDENTITY);
    // A ball rolling along the box's top face, and on past its edge: it touches
    // all the way and never closes.
    none(
        s(
            &ball(Vec3::new(0.0, 1.5, 0.0)),
            Vec3::new(3.0, 0.0, 0.0),
            &cube,
        ),
        "rolling on the face",
    )?;
    none(
        s(
            &ball(Vec3::new(0.5, 1.5, 0.0)),
            Vec3::new(2.0, 0.0, 0.2),
            &cube,
        ),
        "rolling off the edge",
    )?;
    ensure!(
        overlaps(&ball(Vec3::new(0.3, 1.5, 0.0)), &cube),
        "a ball on the face does not touch it"
    );
    // Rolling at the face from the side, level with it: the edge at 2.
    let side = ball(Vec3::new(-3.0, 1.5, 0.0));
    let t = s(&side, Vec3::new(6.0, 0.0, 0.0), &cube);
    expect(t, 2.0, Vec3::Y, GRAZE, "level with the top face")?;
    ensure!(
        t.is_some_and(|t| near(t.point, Vec3::new(-1.0, 1.0, 0.0), HEAD_ON)),
        "level with the top face, the point is {t:?}, not the edge"
    );
    none(
        s(
            &ball(Vec3::new(-3.0, 1.501, 0.0)),
            Vec3::new(6.0, 0.0, 0.0),
            &cube,
        ),
        "a thousandth above the face",
    )?;
    let k = (0.25f32 - 0.499 * 0.499).sqrt();
    expect(
        s(
            &ball(Vec3::new(-3.0, 1.499, 0.0)),
            Vec3::new(6.0, 0.0, 0.0),
            &cube,
        ),
        2.0 - k,
        Vec3::new(-k / 0.5, 0.499 / 0.5, 0.0),
        1e-5,
        "a thousandth below the face",
    )?;
    // Two capsules side by side, touching along their length.
    let capsule = Shape::Capsule {
        radius: 0.5,
        half_height: 1.0,
    };
    let left = seeded(capsule, Pose::IDENTITY, seeds);
    let beside = placed(capsule, at(Vec3::new(1.0, 0.0, 0.0)));
    ensure!(
        overlaps(&left, &beside),
        "capsules side by side do not touch"
    );
    expect(
        s(&left, Vec3::X, &beside),
        0.0,
        -Vec3::X,
        HEAD_ON,
        "side by side, closing",
    )?;
    none(s(&left, Vec3::Y, &beside), "side by side, along")?;
    none(s(&left, -Vec3::X, &beside), "side by side, apart")?;
    let raised = placed(capsule, at(Vec3::new(1.0, 1.5, 0.0)));
    ensure!(
        overlaps(&left, &raised),
        "capsules side by side, one raised, do not touch"
    );
    let apart = placed(capsule, at(Vec3::new(2.0, 0.0, 0.0)));
    let t = s(&left, Vec3::new(3.0, 0.0, 0.0), &apart);
    expect(t, 1.0, -Vec3::X, HEAD_ON, "side by side, one apart")?;
    ensure!(
        t.is_some_and(|t| (t.point.x - 1.5).abs() <= HEAD_ON && t.point.y.abs() <= 1.0),
        "side by side, the point is {t:?}, not on the second's side"
    );
    // A ball touching a capsule's cap.
    let upright = placed(capsule, Pose::IDENTITY);
    ensure!(
        overlaps(&ball(Vec3::new(0.0, 2.0, 0.0)), &upright),
        "a ball on the cap does not touch it"
    );
    expect(
        s(&ball(Vec3::new(0.0, 2.0, 0.0)), -Vec3::Y, &upright),
        0.0,
        Vec3::Y,
        HEAD_ON,
        "on the cap, closing",
    )?;
    none(
        s(&ball(Vec3::new(0.0, 2.0, 0.0)), Vec3::X, &upright),
        "on the cap, leaving",
    )?;
    let t = s(
        &ball(Vec3::new(0.0, 4.0, 0.0)),
        Vec3::new(0.0, -3.0, 0.0),
        &upright,
    );
    expect(t, 2.0, Vec3::Y, HEAD_ON, "onto the cap")?;
    ensure!(
        t.is_some_and(|t| near(t.point, Vec3::new(0.0, 1.5, 0.0), HEAD_ON)),
        "onto the cap, the point is {t:?}"
    );
    expect(
        s(
            &ball(Vec3::new(-3.0, 2.0, 0.0)),
            Vec3::new(6.0, 0.0, 0.0),
            &upright,
        ),
        3.0,
        Vec3::Y,
        GRAZE,
        "across the cap",
    )
}

#[test]
fn exact_tangencies_answer_what_they_are() {
    tangencies(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_graze_that_answers_nothing_is_refused() {
    refused(tangencies(&[Seed::TangentMisses]), "no hit");
}

/// A start, a direction, and where it touches with what normal, if it does.
type Case = (Vec3, Vec3, Option<(f32, Vec3)>);

/// Each degenerate shape, with what a ball sweeps and a ray finds at it.
struct Flat {
    name: &'static str,
    shape: Shape,
    /// A ball's start and motion, and where it hits with what normal.
    sweeps: Vec<Case>,
    /// A ray's origin and direction, and where it enters with what normal.
    rays: Vec<Case>,
}

fn flats() -> Vec<Flat> {
    let down = Vec3::new(0.0, -3.0, 0.0);
    vec![
        Flat {
            name: "a capsule of zero height",
            shape: Shape::Capsule {
                radius: 0.5,
                half_height: 0.0,
            },
            sweeps: vec![
                (
                    Vec3::new(-3.0, 0.0, 0.0),
                    Vec3::new(5.0, 0.0, 0.0),
                    Some((2.0, -Vec3::X)),
                ),
                (
                    Vec3::new(-3.0, 0.6, 0.0),
                    Vec3::new(5.0, 0.0, 0.0),
                    Some((2.2, Vec3::new(-0.8, 0.6, 0.0))),
                ),
                (Vec3::new(-3.0, 1.01, 0.0), Vec3::new(5.0, 0.0, 0.0), None),
            ],
            rays: vec![
                (Vec3::new(0.0, 3.0, 0.0), -Vec3::Y, Some((2.5, Vec3::Y))),
                (Vec3::new(0.6, 3.0, 0.0), -Vec3::Y, None),
            ],
        },
        Flat {
            name: "a box of zero thickness on one axis",
            shape: Shape::Box {
                half: Vec3::new(1.0, 0.0, 1.0),
            },
            sweeps: vec![
                (Vec3::new(0.2, 2.0, 0.3), down, Some((1.5, Vec3::Y))),
                (Vec3::new(0.2, -2.0, 0.3), -down, Some((1.5, -Vec3::Y))),
                (
                    Vec3::new(-3.0, 0.0, 0.0),
                    Vec3::new(6.0, 0.0, 0.0),
                    Some((1.5, -Vec3::X)),
                ),
                (
                    Vec3::new(-3.0, 0.3, 0.0),
                    Vec3::new(6.0, 0.0, 0.0),
                    Some((1.6, Vec3::new(-0.8, 0.6, 0.0))),
                ),
            ],
            rays: vec![
                (Vec3::new(0.2, 2.0, 0.3), -Vec3::Y, Some((2.0, Vec3::Y))),
                (Vec3::new(-3.0, 0.0, 0.5), Vec3::X, Some((2.0, -Vec3::X))),
                (Vec3::new(-3.0, 0.001, 0.0), Vec3::X, None),
            ],
        },
        Flat {
            name: "a box of zero thickness on two axes",
            shape: Shape::Box {
                half: Vec3::new(1.0, 0.0, 0.0),
            },
            sweeps: vec![
                (Vec3::new(0.5, 2.0, 0.0), down, Some((1.5, Vec3::Y))),
                (
                    Vec3::new(-3.0, 0.0, 0.0),
                    Vec3::new(6.0, 0.0, 0.0),
                    Some((1.5, -Vec3::X)),
                ),
                (Vec3::new(0.5, 2.0, 0.51), down, None),
            ],
            rays: vec![
                (Vec3::new(0.5, 2.0, 0.0), -Vec3::Y, Some((2.0, Vec3::Y))),
                (Vec3::new(0.5, 2.0, 0.001), -Vec3::Y, None),
            ],
        },
        Flat {
            name: "a box of zero thickness on three axes",
            shape: Shape::Box { half: Vec3::ZERO },
            sweeps: vec![
                (Vec3::new(0.0, 3.0, 0.0), down, Some((2.5, Vec3::Y))),
                (
                    Vec3::new(0.3, 3.0, 0.0),
                    down,
                    Some((2.6, Vec3::new(0.6, 0.8, 0.0))),
                ),
                (Vec3::new(0.3, 3.0, 0.41), down, None),
            ],
            rays: vec![
                (Vec3::new(0.0, 2.0, 0.0), -Vec3::Y, Some((2.0, Vec3::Y))),
                (Vec3::new(0.001, 2.0, 0.0), -Vec3::Y, None),
            ],
        },
    ]
}

fn degenerate(seeds: &[Seed]) -> Check {
    for flat in flats() {
        let shape = placed(flat.shape, Pose::IDENTITY);
        for (c, m, want) in &flat.sweeps {
            let mover = seeded(Shape::Sphere { radius: 0.5 }, at(*c), seeds);
            let found = sweep(&mover, *m, &shape);
            let what = format!("{}: a ball from {c:?} along {m:?}", flat.name);
            match want {
                Some((d, n)) => expect(found, *d, *n, HEAD_ON, &what)?,
                None => none(found, &what)?,
            }
        }
        for (o, d, want) in &flat.rays {
            let found = ray(*o, *d, 10.0, &seeded(flat.shape, Pose::IDENTITY, seeds));
            let what = format!("{}: a ray from {o:?} along {d:?}", flat.name);
            match want {
                Some((t, n)) => expect(found, *t, *n, HEAD_ON, &what)?,
                None => none(found, &what)?,
            }
        }
    }
    Ok(())
}

#[test]
fn shapes_of_zero_height_or_thickness_answer_what_they_are() {
    degenerate(&[]).unwrap();
}

/// A world of one degenerate shape: a query through the index answers what the
/// pure test does.
struct Lone;

impl Game for Lone {
    type Args = u32;
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, which: &u32) {
        let flat = &flats()[*which as usize];
        w.spawn((Transform(Pose::IDENTITY), Collider::new(flat.shape)));
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

#[test]
fn a_degenerate_shape_in_a_world_answers_as_the_pure_test() {
    for (i, flat) in flats().iter().enumerate() {
        let mut sim = Sim::new::<Lone>(i as u32, 1, Identity::default()).unwrap();
        let shape = placed(flat.shape, Pose::IDENTITY);
        sim.edit(|w| {
            w.propagate();
            let view = collide::of(w);
            for (c, m, _) in &flat.sweeps {
                let cast = Cast {
                    shape: Shape::Sphere { radius: 0.5 },
                    pose: at(*c),
                    motion: *m,
                    filter: Filter::ALL,
                };
                let found = view.sweep(&cast).map(|h| (h.distance, h.normal));
                let pure = sweep(&ball(*c), *m, &shape).map(|t| (t.distance, t.normal));
                assert_eq!(found, pure, "{}: a sweep from {c:?} along {m:?}", flat.name);
            }
            for (c, m, want) in &flat.sweeps {
                // Just past where it touches, or where it starts.
                let (centre, inside) = match want {
                    Some((d, _)) => (*c + m.normalize_or_zero() * (*d + 1e-3), true),
                    None => (*c, false),
                };
                let probe = Probe {
                    shape: Shape::Sphere { radius: 0.5 },
                    pose: at(centre),
                    filter: Filter::ALL,
                };
                let found = !view.overlap(&probe).is_empty();
                let pure = overlaps(&ball(centre), &shape);
                assert!(
                    found == inside && pure == inside,
                    "{}: a ball at {centre:?} overlaps it: the world says {found}, the pure \
                     test {pure}, not {inside}",
                    flat.name
                );
            }
            for (o, d, _) in &flat.rays {
                let q = Ray {
                    origin: *o,
                    direction: *d,
                    max: 10.0,
                    filter: Filter::ALL,
                };
                let found = view.raycast(&q).map(|h| (h.distance, h.normal));
                let pure = ray(*o, *d, 10.0, &shape).map(|t| (t.distance, t.normal));
                assert_eq!(found, pure, "{}: a ray from {o:?} along {d:?}", flat.name);
            }
        });
    }
}

#[test]
fn sweep_and_sweep_traced_refuse_non_finite_motion() {
    let origin = placed(Shape::Sphere { radius: 1.0 }, Pose::IDENTITY);
    let separated = placed(Shape::Sphere { radius: 1.0 }, at(Vec3::new(10.0, 0.0, 0.0)));
    let motions = [
        Vec3::splat(f32::NAN),
        Vec3::new(f32::NAN, 1.0, 0.0),
        Vec3::new(f32::INFINITY, 0.0, 0.0),
        Vec3::new(0.0, f32::NEG_INFINITY, 0.0),
    ];
    for target in [&origin, &separated] {
        for motion in motions {
            let unwinds = std::panic::AssertUnwindSafe(|| sweep(&origin, motion, target));
            let err =
                std::panic::catch_unwind(unwinds).expect_err("sweep accepted non-finite motion");
            let msg = err
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| err.downcast_ref::<&str>().copied())
                .unwrap_or("");
            assert!(msg.contains("finite coordinates"), "{msg}");
            assert!(
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sweep_traced(
                    &origin, motion, target, STEPS
                )))
                .is_err(),
                "sweep_traced accepted non-finite motion {motion:?}"
            );
        }
    }
}
