//! Checks 6, 7 and 9 for the character: its behaviours by positions at stated
//! ticks against values computed by hand; what a walk costs in a world of
//! 64,000 colliders; and that a sensor, or a collider on a layer it does not
//! touch, does not stop it.
//!
//! The character is a capsule of radius 0.5 and height 2 with the defaults of
//! [`Character::new`]: it walks slopes to 45 degrees, climbs and snaps 0.3,
//! and keeps a skin of 0.01. Standing on a floor whose top is at height zero,
//! its centre is at 1.01. Each tick it is walked by a motion whose vertical
//! part is the game's gravity, -0.1.
//!
//! Tolerances: 1e-4 where the path meets nothing (only `f32` rounding), and 0.02
//! where it meets a surface (where the hand-computed path takes a corner the
//! skin rounds, a stop moves by up to the skin).

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, registration, reset_work, text, work, Check, Few};
use exact_game_collide::{self as collide, Collider, Filter, Probe, Shape};
use exact_game_core::math::{self, Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{walk, Character, Seed, Walked};

/// Where each course's character starts, and what it walks over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Course {
    #[default]
    Flat,
    RampUp,
    Steep,
    SteepAbove,
    Step,
    TallStep,
    StairsDown,
    RampDown,
    Wall,
    Corner,
    ThinWall,
    Crate,
    Passable,
}

pub struct Walk;

fn solid(w: &mut World, half: Vec3, at: Vec3, rotation: Quat) -> Entity {
    let pose = Pose {
        translation: at,
        rotation,
        ..Pose::IDENTITY
    };
    w.spawn((Transform(pose), Collider::new(Shape::Box { half })))
}

fn floor(w: &mut World, top: f32, from: f32, to: f32) {
    let half = Vec3::new((to - from) * 0.5, 2.5, 50.0);
    solid(
        w,
        half,
        Vec3::new((from + to) * 0.5, top - 2.5, 0.0),
        Quat::IDENTITY,
    );
}

/// A slab whose top face starts at `foot` and rises at `angle` radians in `x`
/// for `length`.
fn ramp(w: &mut World, foot: Vec3, angle: f32, length: f32) {
    let (s, c) = math::sin_cos(angle);
    let (along, up) = (Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0));
    let half = Vec3::new(length * 0.5, 1.0, 50.0);
    let at = foot + along * (length * 0.5) - up * 1.0;
    solid(w, half, at, Quat::from_axis_angle(Vec3::Z, angle));
}

const DEG: f32 = core::f32::consts::PI / 180.0;

impl Game for Walk {
    type Args = Course;
    fn registration() -> Registration {
        registration::<Few>()
    }
    fn setup(w: &mut World, course: &Course) {
        let start = match course {
            Course::Flat | Course::Wall | Course::Corner | Course::ThinWall => {
                floor(w, 0.0, -50.0, 50.0);
                match course {
                    Course::Wall => {
                        solid(
                            w,
                            Vec3::new(0.5, 3.0, 50.0),
                            Vec3::new(2.5, 3.0, 0.0),
                            Quat::IDENTITY,
                        );
                    }
                    Course::Corner => {
                        solid(
                            w,
                            Vec3::new(0.5, 3.0, 50.0),
                            Vec3::new(2.5, 3.0, 0.0),
                            Quat::IDENTITY,
                        );
                        solid(
                            w,
                            Vec3::new(50.0, 3.0, 0.5),
                            Vec3::new(0.0, 3.0, 2.5),
                            Quat::IDENTITY,
                        );
                    }
                    Course::ThinWall => {
                        solid(
                            w,
                            Vec3::new(0.05, 3.0, 50.0),
                            Vec3::new(3.0, 3.0, 0.0),
                            Quat::IDENTITY,
                        );
                    }
                    _ => {}
                }
                Vec3::new(0.0, 1.01, 0.0)
            }
            Course::RampUp | Course::Steep | Course::SteepAbove => {
                floor(w, 0.0, -50.0, 50.0);
                let angle = if *course == Course::RampUp {
                    30.0
                } else {
                    60.0
                };
                ramp(w, Vec3::new(5.0, 0.0, 0.0), angle * DEG, 20.0);
                match course {
                    Course::SteepAbove => Vec3::new(8.0, 3.0 * math::tan(60.0 * DEG) + 2.0, 0.0),
                    _ => Vec3::new(0.0, 1.01, 0.0),
                }
            }
            Course::Step | Course::TallStep => {
                floor(w, 0.0, -50.0, 50.0);
                let top = if *course == Course::Step { 0.3 } else { 0.35 };
                solid(
                    w,
                    Vec3::new(5.0, top * 0.5, 50.0),
                    Vec3::new(8.0, top * 0.5, 0.0),
                    Quat::IDENTITY,
                );
                Vec3::new(0.0, 1.01, 0.0)
            }
            Course::StairsDown => {
                floor(w, 0.0, -10.0, 0.8);
                for i in 1..8 {
                    let x = i as f32 * 0.8;
                    let to = if i == 7 { 20.0 } else { x + 0.8 };
                    floor(w, -0.2 * i as f32, x, to);
                }
                Vec3::new(-1.0, 1.01, 0.0)
            }
            Course::RampDown => {
                floor(w, 0.0, -10.0, 5.0);
                ramp(w, Vec3::new(5.0, 0.0, 0.0), -30.0 * DEG, 10.0);
                floor(w, -5.0, 5.0 + 10.0 * math::cos(30.0 * DEG), 40.0);
                Vec3::new(2.0, 1.01, 0.0)
            }
            Course::Crate => {
                floor(w, 0.0, -50.0, 50.0);
                solid(w, Vec3::ONE, Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY);
                Vec3::new(0.3, 1.01, 0.0)
            }
            Course::Passable => {
                floor(w, 0.0, -50.0, 50.0);
                let wall = Shape::Box {
                    half: Vec3::new(0.5, 2.0, 5.0),
                };
                let at = |x: f32| {
                    Transform(Pose {
                        translation: Vec3::new(x, 2.0, 0.0),
                        ..Pose::IDENTITY
                    })
                };
                w.spawn((at(3.0), Collider::sensor(wall)));
                w.spawn((at(6.0), Collider::new(wall).on(2)));
                Vec3::new(0.0, 1.01, 0.0)
            }
        };
        let mut c = Character::new(0.5, 2.0);
        c.touches = 1;
        w.spawn((
            Transform(Pose {
                translation: start,
                ..Pose::IDENTITY
            }),
            c,
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &Course) {}
}

/// The character: the last entity a course spawns.
fn character(w: &World) -> Entity {
    w.query::<&Character>()
        .iter()
        .map(|r| r.0)
        .last()
        .expect("a character")
}

/// A course walked `ticks` times by `motion`: the position after each walk,
/// and what each walk said.
struct Run {
    at: Vec<Vec3>,
    walked: Vec<Walked>,
    /// Whether each walk wrote the character's transform.
    wrote: Vec<bool>,
}

fn run(
    course: Course,
    motion: Vec3,
    ticks: usize,
    seeds: &[Seed],
    hit: &[collide::Seed],
) -> Result<Run, String> {
    let mut sim = Sim::new::<Walk>(course, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, hit);
    let mut out = Run {
        at: Vec::new(),
        walked: Vec::new(),
        wrote: Vec::new(),
    };
    for _ in 0..ticks {
        let before = sim.world().revision();
        let (walked, at) = sim.edit(|w| {
            let e = character(w);
            let walked = walk(w, e, motion);
            (walked, w.require::<Transform>(e).0.translation)
        });
        let e = sim.edit(|w| character(w));
        out.wrote
            .push(sim.world().changed::<Transform>(before).any(|x| x == e));
        out.at.push(at);
        out.walked.push(walked);
    }
    Ok(out)
}

fn near(a: Vec3, b: Vec3, tol: f32) -> bool {
    (a - b).length() <= tol
}

const FALL: f32 = -0.1;

#[test]
fn walks_a_flat_floor_at_its_speed() {
    let r = run(Course::Flat, Vec3::new(0.1, FALL, 0.0), 50, &[], &[]).unwrap();
    for (t, at) in r.at.iter().enumerate() {
        let want = Vec3::new(0.1 * (t + 1) as f32, 1.01, 0.0);
        assert!(
            near(*at, want, 1e-4),
            "at tick {t} it is at {at:?}, not {want:?}"
        );
        assert!(r.walked[t].grounded, "at tick {t} it is not on the floor");
    }
}

/// Where a walk at 0.1 a tick is after `t` ticks up a 30-degree ramp from 5: its
/// centre runs level at 1.01, then along the ramp's slope, from where the
/// lower cap touches the ramp at its skin's distance from the floor.
fn up_the_ramp(t: usize) -> Vec3 {
    let (s, c) = math::sin_cos(30.0 * DEG);
    // The lower cap's centre is 0.51 above the floor and 0.51 from the ramp's
    // plane where the two offsets meet.
    let turn = 5.0 - (0.51 - 0.51 * c) / s;
    let path = 0.1 * t as f32;
    match path <= turn {
        true => Vec3::new(path, 1.01, 0.0),
        false => Vec3::new(turn + (path - turn) * c, 1.01 + (path - turn) * s, 0.0),
    }
}

#[test]
fn climbs_a_ramp_under_its_limit_at_its_speed() {
    let r = run(Course::RampUp, Vec3::new(0.1, FALL, 0.0), 120, &[], &[]).unwrap();
    for t in [20, 60, 90, 120] {
        let (at, want) = (r.at[t - 1], up_the_ramp(t));
        assert!(
            near(at, want, 0.02),
            "at tick {t} it is at {at:?}, not {want:?}"
        );
    }
    for t in 60..120 {
        let step = (r.at[t] - r.at[t - 1]).length();
        assert!(
            (step - 0.1).abs() < 2e-3,
            "at tick {t} it moved {step} up the ramp, not 0.1"
        );
        assert!(r.walked[t].grounded, "at tick {t} it is not on the ramp");
    }
}

#[test]
fn is_stopped_by_a_ramp_over_its_limit() {
    let r = run(Course::Steep, Vec3::new(0.1, FALL, 0.0), 100, &[], &[]).unwrap();
    // Its lower cap meets the 60-degree plane through (5, 0) when its centre,
    // 0.51 up, is 0.51 from the plane.
    let (s, c) = math::sin_cos(60.0 * DEG);
    let stop = 5.0 - (0.51 - 0.51 * c) / s;
    let last = r.at[99];
    assert!(
        (last.x - stop).abs() < 0.02,
        "it stopped at {last:?}, not at x {stop}"
    );
    let highest = r.at.iter().map(|a| a.y).fold(f32::MIN, f32::max);
    assert!(highest < 1.02, "it climbed the steep ramp to {highest}");
}

#[test]
fn slides_down_a_ramp_over_its_limit() {
    let r = run(Course::SteepAbove, Vec3::new(0.0, FALL, 0.0), 120, &[], &[]).unwrap();
    // On a 60-degree plane, the fall of 0.1 a tick slides 0.1 sin 60 along it.
    let (s, c) = math::sin_cos(60.0 * DEG);
    let want = Vec3::new(-0.1 * s * c, -0.1 * s * s, 0.0);
    let sliding: Vec<usize> = (1..120)
        .filter(|&t| r.walked[t].hit.is_some() && r.at[t].y > 1.2 && r.at[t - 1].y > 1.2)
        .collect();
    assert!(
        sliding.len() > 10,
        "it slid on only {} ticks",
        sliding.len()
    );
    for &t in &sliding[2..] {
        let step = r.at[t] - r.at[t - 1];
        assert!(
            near(step, want, 3e-3),
            "at tick {t} it moved {step:?}, not {want:?}"
        );
    }
    let last = r.at[119];
    assert!(
        last.x < 5.0 && (last.y - 1.01).abs() < 0.02,
        "it ended at {last:?}, not on the floor below"
    );
}

fn steps(seeds: &[Seed]) -> Check {
    // A walk of 5 in all, at 0.05 a tick. Each tick's move is 0.05 long, so its
    // level part is at least 0.05 less its rise: over the walk it gets at least
    // 5 less the step's 0.3 along, and ends on the step's top.
    let r = run(Course::Step, Vec3::new(0.05, FALL, 0.0), 100, seeds, &[]).map_err(text)?;
    let last = r.at[99];
    ensure!(
        (4.7..=5.0).contains(&last.x) && (last.y - 1.31).abs() < 0.02,
        "a step of 0.3 left it at {last:?}, not on the step between x 4.7 and 5"
    );
    let r = run(
        Course::TallStep,
        Vec3::new(0.05, FALL, 0.0),
        100,
        seeds,
        &[],
    )
    .map_err(text)?;
    // Its lower cap, 0.51 up, meets the top edge of the riser at (3, 0.35).
    let stop = 3.0 - (0.25f32 - 0.16 * 0.16).sqrt();
    let last = r.at[99];
    ensure!(
        (last.x - stop).abs() < 0.02 && (last.y - 1.01).abs() < 0.02,
        "a step of 0.35 left it at {last:?}, not stopped at x {stop}"
    );
    Ok(())
}

#[test]
fn climbs_a_step_of_its_height_and_not_a_taller_one() {
    steps(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_walk_that_climbs_any_step_is_refused() {
    refused(steps(&[Seed::AnyStep]), "a step of 0.35");
}

#[test]
fn walks_down_stairs_and_a_ramp_without_leaving_the_ground() {
    let r = run(
        Course::StairsDown,
        Vec3::new(0.05, FALL, 0.0),
        160,
        &[],
        &[],
    )
    .unwrap();
    for (t, w) in r.walked.iter().enumerate() {
        assert!(
            w.grounded,
            "on the stairs at tick {t} it left the ground at {:?}",
            r.at[t]
        );
    }
    // A walk of 8 from -1, down 1.4 in all: as up a step, its level part is
    // at least the path less the height it descends.
    let last = r.at[159];
    assert!(
        (5.6..=7.0).contains(&last.x) && (last.y - (1.01 - 1.4)).abs() < 0.02,
        "it ended at {last:?}, not at the stairs' foot between x 5.6 and 7"
    );
    let r = run(Course::RampDown, Vec3::new(0.05, FALL, 0.0), 300, &[], &[]).unwrap();
    for (t, w) in r.walked.iter().enumerate() {
        assert!(
            w.grounded,
            "on the ramp at tick {t} it left the ground at {:?}",
            r.at[t]
        );
    }
    for t in 80..200 {
        let step = (r.at[t] - r.at[t - 1]).length();
        assert!(
            (step - 0.05).abs() < 2e-3,
            "at tick {t} it moved {step} down the ramp"
        );
    }
    // Level from 2 to 5, ten along the ramp, and the rest level again.
    let x = 5.0 + 10.0 * math::cos(30.0 * DEG) + (300.0 - 60.0 - 200.0) * 0.05;
    let last = r.at[299];
    assert!(
        near(last, Vec3::new(x, 1.01 - 5.0, 0.0), 0.05),
        "it ended at {last:?}, not at x {x}"
    );
}

fn slides(seeds: &[Seed]) -> Check {
    let r = run(Course::Wall, Vec3::new(0.1, FALL, 0.1), 60, seeds, &[]).map_err(text)?;
    for t in [30, 45, 60] {
        let (at, want) = (r.at[t - 1], Vec3::new(1.5, 1.01, 0.1 * t as f32));
        ensure!(
            near(at, want, 0.02),
            "against the wall at tick {t} it is at {at:?}, not sliding along it at {want:?}"
        );
    }
    Ok(())
}

#[test]
fn slides_along_a_wall_at_the_motions_tangential_part() {
    slides(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_walk_without_the_slide_is_refused() {
    refused(slides(&[Seed::NoSlide]), "not sliding along it");
}

#[test]
fn is_stopped_in_a_corner() {
    let r = run(Course::Corner, Vec3::new(0.1, FALL, 0.1), 60, &[], &[]).unwrap();
    for t in [30, 60] {
        let at = r.at[t - 1];
        assert!(
            near(at, Vec3::new(1.5, 1.01, 1.5), 0.02),
            "in the corner at tick {t} it is at {at:?}"
        );
    }
}

#[test]
fn passes_no_wall_at_ten_times_its_radius_a_tick() {
    let r = run(Course::ThinWall, Vec3::new(5.0, FALL, 0.0), 10, &[], &[]).unwrap();
    for (t, at) in r.at.iter().enumerate() {
        assert!(
            at.x < 2.45 + 0.01,
            "at tick {t} it is at {at:?}, through the wall at 3"
        );
    }
    assert!(
        (r.at[9].x - 2.44).abs() < 0.02,
        "it stopped at {:?}",
        r.at[9]
    );
}

#[test]
fn is_moved_out_when_spawned_inside_a_box() {
    let r = run(Course::Crate, Vec3::new(0.0, FALL, 0.0), 3, &[], &[]).unwrap();
    let at = r.at[0];
    // Out of the crate along +x, the shortest way: from 0.3 to past 1 by its
    // radius and its skin.
    assert!(
        near(at, Vec3::new(1.51, 1.01, 0.0), 5e-3),
        "it was moved to {at:?}"
    );
    let mut sim = Sim::new::<Walk>(Course::Crate, 1, Identity::default()).unwrap();
    let inside = sim.edit(|w| {
        let e = character(w);
        walk(w, e, Vec3::ZERO);
        let at = w.require::<Transform>(e).0.translation;
        let probe = Probe {
            shape: Shape::Capsule {
                radius: 0.5,
                half_height: 0.5,
            },
            pose: Pose {
                translation: at,
                ..Pose::IDENTITY
            },
            filter: Filter::ALL.except(e),
        };
        collide::of(w).overlap(&probe)
    });
    assert!(inside.is_empty(), "it is still inside {inside:?}");
}

fn rests(seeds: &[Seed]) -> Check {
    for (course, motion) in [
        (Course::Wall, Vec3::new(0.1, FALL, 0.0)),
        (Course::Corner, Vec3::new(0.1, FALL, 0.1)),
    ] {
        let r = run(course, motion, 600, seeds, &[]).map_err(text)?;
        for t in 30..600 {
            ensure!(
                r.at[t].x.to_bits() == r.at[29].x.to_bits()
                    && r.at[t].y.to_bits() == r.at[29].y.to_bits()
                    && r.at[t].z.to_bits() == r.at[29].z.to_bits()
                    && !r.wrote[t],
                "pressed into the {course:?} it is at {:?} at tick {t} and wrote {}, after \
                 resting at {:?}",
                r.at[t],
                r.wrote[t],
                r.at[29]
            );
        }
    }
    Ok(())
}

#[test]
fn rests_bit_for_bit_pressed_into_a_wall_and_a_corner() {
    rests(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_walk_that_never_rests_is_refused() {
    refused(rests(&[Seed::NeverRests]), "after resting");
}

fn passes(hit: &[collide::Seed]) -> Check {
    let r = run(Course::Passable, Vec3::new(0.1, FALL, 0.0), 100, &[], hit).map_err(text)?;
    let last = r.at[99];
    ensure!(
        near(last, Vec3::new(10.0, 1.01, 0.0), 1e-3),
        "it ended at {last:?}: stopped by the sensor at 3 or the box on the second layer at 6"
    );
    Ok(())
}

#[test]
fn a_sensor_and_a_collider_on_another_layer_do_not_stop_it() {
    passes(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sensors_that_stop_it_are_refused() {
    refused(passes(&[collide::Seed::SensorsBlock]), "stopped by");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_other_layers_that_stop_it_are_refused() {
    refused(passes(&[collide::Seed::LayersIgnored]), "stopped by");
}

/// A floor of `tiles` unit boxes, and a character walking across its middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Tiled {
    pub tiles: u32,
}

pub struct Tiles;

impl Game for Tiles {
    type Args = Tiled;
    fn registration() -> Registration {
        registration::<Few>()
    }
    fn setup(w: &mut World, t: &Tiled) {
        let side = (t.tiles as f64).sqrt().round() as u32;
        for i in 0..t.tiles {
            let at = Vec3::new(
                (i % side) as f32 - side as f32 * 0.5,
                -0.5,
                (i / side) as f32 - side as f32 * 0.5,
            );
            solid(w, Vec3::splat(0.5), at, Quat::IDENTITY);
        }
        w.spawn((
            Transform(Pose {
                translation: Vec3::new(0.2, 1.01, 0.3),
                ..Pose::IDENTITY
            }),
            Character::new(0.5, 2.0),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &Tiled) {}
}

/// The most colliders one walk tests, stated before the run: the few sweeps of
/// a walk each meet the dozen tiles under the capsule.
const WALK_BOUND: u64 = 400;

fn costs(hit: &[collide::Seed]) -> Check {
    if !cfg!(debug_assertions) {
        return Ok(());
    }
    for tiles in [1_000, 64_000] {
        let mut sim = Sim::new::<Tiles>(Tiled { tiles }, 1, Identity::default()).map_err(text)?;
        inject(&mut sim, &[], hit);
        let mut most = 0;
        for _ in 0..20 {
            sim.edit(|w| {
                let _ = collide::of(w);
                reset_work(w);
                let e = character(w);
                walk(w, e, Vec3::new(0.05, FALL, 0.02));
                most = most.max(work(w).1.tested);
            });
        }
        eprintln!("{tiles} colliders: a walk tested at most {most}");
        ensure!(
            most <= WALK_BOUND,
            "a walk among {tiles} colliders tested {most}, past {WALK_BOUND}"
        );
    }
    Ok(())
}

#[test]
fn a_walk_costs_what_is_near_it() {
    costs(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_walk_that_scans_is_refused() {
    refused(costs(&[collide::Seed::QueryScansAll]), "past");
}
