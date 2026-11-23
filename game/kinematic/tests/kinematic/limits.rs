//! Check 6 at its edges: the character is never left inside a collider (it is
//! moved out, or does not move and says what it is inside); it can be held to a
//! plane, a step's legs too; and its slope and step limits hold at their
//! values, with no creep against a steep slope. Its skin is `skin.rs`'s.
//!
//! The character is the one of `walking.rs`: radius 0.5, height 2, skin 0.01,
//! slope limit 45 degrees, step 0.3.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, registration, text, Check, Few};
use exact_game_collide::{self as collide, Cast, Collider, Filter, Shape};
use exact_game_core::math::{self, Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{walk, Character, Seed, Walked};

const SKIN: f32 = 0.01;
const DEG: f32 = core::f32::consts::PI / 180.0;

fn solid(w: &mut World, half: Vec3, at: Vec3, rotation: Quat) {
    let pose = Pose {
        translation: at,
        rotation,
        ..Pose::IDENTITY
    };
    w.spawn((Transform(pose), Collider::new(Shape::Box { half })));
}

fn block(w: &mut World, half: Vec3, at: Vec3) {
    solid(w, half, at, Quat::IDENTITY);
}

/// A slab whose top face starts at `foot` and rises at `angle` radians in `x`.
fn ramp(w: &mut World, foot: Vec3, angle: f32) {
    let (s, c) = math::sin_cos(angle);
    let (along, up) = (Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0));
    let at = foot + along * 10.0 - up;
    solid(
        w,
        Vec3::new(10.0, 1.0, 50.0),
        at,
        Quat::from_axis_angle(Vec3::Z, angle),
    );
}

/// The scenes, each a set of solids and where the character starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Scene {
    /// Two boxes sharing the face at `x = 0`, the character on it.
    #[default]
    SharedFace,
    /// Two boxes overlapping about `x = 0`, the character in both.
    Overlapping,
    /// Two walls and a floor that overlap one another, the character in all
    /// three near their corner.
    Three,
    /// A box of six walls about a space smaller than the character.
    Closed,
    /// A wall whose face is at `x = 3`, and nothing else.
    Wall,
    /// A 2D world: a floor, a step, a ramp, a wall at `x = 39.5` and a block the
    /// character starts in, at varying depths; the character held to the plane
    /// `z = 0.25`.
    Flat,
    /// A floor and a ramp exactly at the slope limit.
    AtLimit,
    /// A floor and a ramp a thousandth of a degree over it.
    OverLimit,
    /// A floor, a step of the step height from `x = 3`, and over the step and
    /// the floor before it a ceiling that leaves the character its skin and half
    /// as much again on the step. (At exactly the skin, the capsule's foot passes
    /// over the step's rounded edge with no room at all, which no position in
    /// `f32` holds.)
    Ceiling,
    /// The same, with the ceiling lower by a tenth.
    LowCeiling,
    /// A floor meeting a 60 degree slope.
    Steep,
    /// A floor and a step of the step height from `x = 3`, the character held
    /// to the plane of normal `y`.
    StepInY,
    /// The same, held to the plane of normal `z`.
    StepInZ,
    /// A floor and a step of 0.2 from `x = 3`, the character held to the plane
    /// of normal [`OBLIQUE`].
    StepOblique,
}

/// A plane's normal that leans from `z` toward `y`: a step's rise held to it is
/// 0.917 of the rise, so a step of 0.2 is climbed.
const OBLIQUE: Vec3 = Vec3::new(0.0, 0.3, 1.0);

pub struct Walls;

impl Game for Walls {
    type Args = Scene;
    fn registration() -> Registration {
        registration::<Few>()
    }
    fn setup(w: &mut World, scene: &Scene) {
        let big = Vec3::new(1.0, 10.0, 10.0);
        let mut c = Character::new(0.5, 2.0);
        let start = match scene {
            Scene::SharedFace => {
                block(w, big, Vec3::new(-1.0, 0.0, 0.0));
                block(w, big, Vec3::new(1.0, 0.0, 0.0));
                Vec3::ZERO
            }
            Scene::Overlapping => {
                let half = Vec3::new(1.125, 10.0, 10.0);
                block(w, half, Vec3::new(-0.875, 0.0, 0.0));
                block(w, half, Vec3::new(0.875, 0.0, 0.0));
                Vec3::ZERO
            }
            Scene::Three => {
                block(w, Vec3::new(1.5, 3.0, 3.0), Vec3::new(1.7, 0.0, 0.0));
                block(w, Vec3::new(3.0, 3.0, 1.5), Vec3::new(0.0, 0.0, 1.7));
                block(w, Vec3::new(3.0, 1.6, 3.0), Vec3::new(0.0, -2.4, 0.0));
                Vec3::ZERO
            }
            Scene::Closed => {
                for (half, at) in [
                    (Vec3::new(0.5, 1.3, 1.3), Vec3::new(0.8, 0.0, 0.0)),
                    (Vec3::new(0.5, 1.3, 1.3), Vec3::new(-0.8, 0.0, 0.0)),
                    (Vec3::new(1.3, 0.5, 1.3), Vec3::new(0.0, 1.3, 0.0)),
                    (Vec3::new(1.3, 0.5, 1.3), Vec3::new(0.0, -1.3, 0.0)),
                    (Vec3::new(1.3, 1.3, 0.5), Vec3::new(0.0, 0.0, 0.8)),
                    (Vec3::new(1.3, 1.3, 0.5), Vec3::new(0.0, 0.0, -0.8)),
                ] {
                    block(w, half, at);
                }
                Vec3::ZERO
            }
            Scene::Wall => {
                block(w, Vec3::new(0.5, 3.0, 40.0), Vec3::new(3.5, 0.0, 0.0));
                Vec3::ZERO
            }
            Scene::Flat => {
                block(w, Vec3::new(40.0, 2.5, 2.0), Vec3::new(10.0, -2.5, -0.4));
                block(w, Vec3::new(2.0, 0.15, 2.0), Vec3::new(5.0, 0.15, 0.6));
                ramp(w, Vec3::new(12.0, 0.0, 0.1), 20.0 * DEG);
                block(w, Vec3::new(0.5, 20.0, 2.0), Vec3::new(40.0, 0.0, 0.6));
                block(w, Vec3::new(0.4, 0.4, 2.0), Vec3::new(-0.6, 0.4, 0.1));
                c = c.in_plane(Vec3::Z);
                Vec3::new(0.0, 1.01, 0.25)
            }
            Scene::AtLimit | Scene::OverLimit | Scene::Steep => {
                block(w, Vec3::new(50.0, 2.5, 50.0), Vec3::new(0.0, -2.5, 0.0));
                let angle = match scene {
                    Scene::AtLimit => 45.0 * DEG,
                    Scene::OverLimit => 45.001 * DEG,
                    _ => 60.0 * DEG,
                };
                ramp(w, Vec3::new(5.0, 0.0, 0.0), angle);
                Vec3::new(0.0, 1.01, 0.0)
            }
            Scene::StepInY | Scene::StepInZ | Scene::StepOblique => {
                block(w, Vec3::new(50.0, 2.5, 50.0), Vec3::new(0.0, -2.5, 0.0));
                let top = if *scene == Scene::StepOblique {
                    0.2
                } else {
                    0.3
                };
                block(
                    w,
                    Vec3::new(5.0, top * 0.5, 50.0),
                    Vec3::new(8.0, top * 0.5, 0.0),
                );
                c = c.in_plane(match scene {
                    Scene::StepInY => Vec3::Y,
                    Scene::StepInZ => Vec3::Z,
                    _ => OBLIQUE,
                });
                Vec3::new(0.0, 1.01, 0.0)
            }
            Scene::Ceiling | Scene::LowCeiling => {
                block(w, Vec3::new(50.0, 2.5, 50.0), Vec3::new(0.0, -2.5, 0.0));
                block(w, Vec3::new(5.0, 0.15, 50.0), Vec3::new(8.0, 0.15, 0.0));
                // On the step the character's top is at 0.3 + 0.01 + 2.
                let low = if *scene == Scene::Ceiling { 0.0 } else { 0.1 };
                let bottom = 2.31 + SKIN * 1.5 - low;
                block(
                    w,
                    Vec3::new(6.0, 1.0, 50.0),
                    Vec3::new(7.0, bottom + 1.0, 0.0),
                );
                Vec3::new(0.0, 1.01, 0.0)
            }
        };
        w.spawn((
            Transform(Pose {
                translation: start,
                ..Pose::IDENTITY
            }),
            c,
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &Scene) {}
}

fn character(w: &World) -> Entity {
    w.query::<&Character>()
        .iter()
        .map(|r| r.0)
        .last()
        .expect("a character")
}

/// The position before the walks and after each, what each said, and whether
/// each wrote the transform.
struct Run {
    at: Vec<Vec3>,
    walked: Vec<Walked>,
    wrote: Vec<bool>,
}

fn run(scene: Scene, motion: Vec3, ticks: usize, seeds: &[Seed]) -> Result<Run, String> {
    run_from(scene, None, motion, ticks, seeds)
}

/// [`run`], the character moved to `from` first, if given.
fn run_from(
    scene: Scene,
    from: Option<Vec3>,
    motion: Vec3,
    ticks: usize,
    seeds: &[Seed],
) -> Result<Run, String> {
    let mut sim = Sim::new::<Walls>(scene, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    let first = sim.edit(|w| {
        let e = character(w);
        if let Some(at) = from {
            w.require_mut::<Transform>(e).0.translation = at;
        }
        w.require::<Transform>(e).0.translation
    });
    let mut out = Run {
        at: vec![first],
        walked: Vec::new(),
        wrote: Vec::new(),
    };
    for _ in 0..ticks {
        let before = sim.world().revision();
        let (walked, at, e) = sim.edit(|w| {
            let e = character(w);
            let walked = walk(w, e, motion);
            (walked, w.require::<Transform>(e).0.translation, e)
        });
        out.wrote
            .push(sim.world().changed::<Transform>(before).any(|x| x == e));
        out.at.push(at);
        out.walked.push(walked);
    }
    Ok(out)
}

/// The colliders a capsule of the character's at `at` is inside.
fn inside_at(scene: Scene, at: Vec3) -> Result<Vec<Entity>, String> {
    let mut sim = Sim::new::<Walls>(scene, 1, Identity::default()).map_err(text)?;
    Ok(sim.edit(|w| {
        let e = character(w);
        let cast = Cast {
            shape: Shape::Capsule {
                radius: 0.5,
                half_height: 0.5,
            },
            pose: Pose {
                translation: at,
                ..Pose::IDENTITY
            },
            motion: Vec3::ZERO,
            filter: Filter::ALL.except(e),
        };
        w.propagate();
        let hits = collide::of(w).sweep_all(&cast);
        hits.iter()
            .filter(|h| h.depth > 0.0)
            .map(|h| h.entity)
            .collect()
    }))
}

/// Never left inside: each walk ends out of every collider, or where it began
/// with the transform unwritten and the collider it is inside named.
fn never_inside(scene: Scene, seeds: &[Seed]) -> Result<Run, String> {
    let r = run(scene, Vec3::ZERO, 3, seeds)?;
    for t in 0..3 {
        let (from, to) = (r.at[t], r.at[t + 1]);
        let inside = inside_at(scene, to)?;
        let named = r.walked[t].inside;
        match named {
            Some(_) => {
                ensure!(
                    to == from && !r.wrote[t],
                    "in {scene:?} at tick {t} the walk said it is inside {named:?} and moved \
                     from {from:?} to {to:?}"
                );
            }
            None => {
                ensure!(
                    inside.is_empty(),
                    "in {scene:?} at tick {t} the walk left it inside {inside:?} at {to:?}, \
                     and said it is inside nothing"
                );
            }
        }
    }
    Ok(r)
}

fn left_inside(seeds: &[Seed]) -> Check {
    never_inside(Scene::SharedFace, seeds)?;
    never_inside(Scene::Overlapping, seeds)?;
    let three = never_inside(Scene::Three, seeds)?;
    ensure!(
        three.walked[0].inside.is_none() && three.at[1] != three.at[0],
        "in three overlapping boxes it was not moved out: {:?}",
        three.walked[0]
    );
    let closed = never_inside(Scene::Closed, seeds)?;
    ensure!(
        closed.walked[0].inside.is_some(),
        "in a closed box smaller than itself it was not said to be inside: {:?}",
        closed.walked[0]
    );
    Ok(())
}

#[test]
fn it_is_moved_out_together_or_says_what_it_is_inside() {
    left_inside(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_way_out_by_the_deepest_and_a_skin_is_refused() {
    refused(left_inside(&[Seed::DeepestAndSkin]), "left it inside");
}

fn plane(seeds: &[Seed]) -> Check {
    let r = run(Scene::Flat, Vec3::new(0.07, -0.1, 0.03), 400, seeds)?;
    let z = r.at[0].z.to_bits();
    for (t, at) in r.at.iter().enumerate() {
        ensure!(
            at.z.to_bits() == z,
            "held to the plane z = 0.25, at tick {t} it is at {at:?}"
        );
    }
    let last = r.at[400];
    ensure!(
        last.x > 25.0 && last.x < 39.0 && r.walked[0].inside.is_none(),
        "in the 2D world it ended at {last:?}, not up the ramp short of the wall"
    );
    Ok(())
}

#[test]
fn held_to_a_plane_it_never_leaves_it_by_a_bit() {
    plane(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_walk_that_ignores_its_plane_is_refused() {
    refused(plane(&[Seed::PlaneIgnored]), "held to the plane");
}

/// A step met in a plane: of normal `y`, it is not climbed and `y` never
/// changes by a bit; of normal `z`, it is climbed and `z` never changes by a
/// bit; of an oblique normal, a step its rise held to the plane reaches is
/// climbed, and the character's offset along the normal stays within rounding.
fn step_in(scene: Scene, seeds: &[Seed]) -> Check {
    let r = run(scene, Vec3::new(0.05, -0.1, 0.0), 100, seeds)?;
    let (first, last) = (r.at[0], r.at[100]);
    match scene {
        Scene::StepInY => {
            for (t, at) in r.at.iter().enumerate() {
                ensure!(
                    at.y.to_bits() == first.y.to_bits(),
                    "held to the plane y = 1.01, at tick {t} it is at {at:?}"
                );
            }
            ensure!(
                last.x < 3.0,
                "held to the plane y = 1.01, it ended at {last:?}, past the riser at 3"
            );
        }
        Scene::StepInZ => {
            for (t, at) in r.at.iter().enumerate() {
                ensure!(
                    at.z.to_bits() == first.z.to_bits(),
                    "held to the plane z = 0, at tick {t} it is at {at:?}"
                );
            }
            ensure!(
                last.x > 3.5 && (last.y - 1.31).abs() < 1e-3,
                "held to the plane z = 0, it ended at {last:?}, not on the step"
            );
        }
        _ => {
            let n = OBLIQUE.normalize_or_zero();
            for (t, at) in r.at.iter().enumerate() {
                let off = n.dot(*at - first);
                ensure!(
                    off.abs() <= 1e-5,
                    "held to an oblique plane, at tick {t} it is at {at:?}, {off} off the plane"
                );
            }
            ensure!(
                last.x > 3.5 && (last.y - 1.21).abs() < 1e-3,
                "held to an oblique plane, it ended at {last:?}, not on the step"
            );
        }
    }
    Ok(())
}

fn planar_steps(seeds: &[Seed]) -> Check {
    step_in(Scene::StepInY, seeds)?;
    step_in(Scene::StepInZ, seeds)?;
    step_in(Scene::StepOblique, seeds)
}

#[test]
fn a_step_held_to_a_plane_stays_in_it() {
    planar_steps(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_step_whose_legs_leave_the_plane_is_refused() {
    refused(
        planar_steps(&[Seed::StepUnprojected]),
        "held to the plane y",
    );
    refused(
        step_in(Scene::StepOblique, &[Seed::StepUnprojected]),
        "off the plane",
    );
}

fn slopes(seeds: &[Seed]) -> Check {
    let up = run(Scene::AtLimit, Vec3::new(0.1, -0.1, 0.0), 150, seeds)?;
    let top = up.at[150];
    ensure!(
        top.y > 5.0 && up.walked[149].grounded,
        "a ramp exactly at the slope limit left it at {top:?}, not up it"
    );
    let over = run(Scene::OverLimit, Vec3::new(0.1, -0.1, 0.0), 150, seeds)?;
    let highest = over.at.iter().map(|a| a.y).fold(f32::MIN, f32::max);
    ensure!(
        highest < 1.02,
        "a ramp a thousandth of a degree over the slope limit was climbed to {highest}"
    );
    Ok(())
}

#[test]
fn a_ramp_at_the_slope_limit_is_walked_and_one_a_thousandth_of_a_degree_over_is_not() {
    slopes(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_slope_limit_compared_loosely_is_refused() {
    refused(slopes(&[Seed::SlopeLoose]), "a thousandth of a degree over");
}

fn ceilings(seeds: &[Seed]) -> Check {
    let r = run(Scene::Ceiling, Vec3::new(0.05, -0.1, 0.0), 100, seeds)?;
    let last = r.at[100];
    ensure!(
        last.x > 3.5 && (last.y - 1.31).abs() < 1e-3,
        "a step of the step height under a ceiling that leaves room left it at {last:?}, not \
         on the step"
    );
    ensure!(
        inside_at(Scene::Ceiling, last)?.is_empty(),
        "under the ceiling it is inside something at {last:?}"
    );
    let r = run(Scene::LowCeiling, Vec3::new(0.05, -0.1, 0.0), 100, seeds)?;
    let last = r.at[100];
    ensure!(
        last.x < 3.0 && (last.y - 1.01).abs() < 1e-3,
        "a step under a ceiling a tenth too low left it at {last:?}, not stopped at the riser"
    );
    Ok(())
}

#[test]
fn a_step_of_the_step_height_is_climbed_under_a_ceiling_that_leaves_room() {
    ceilings(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_step_that_ignores_the_ceiling_is_refused() {
    refused(ceilings(&[Seed::CeilingIgnored]), "under a ceiling");
}

/// Against a floor meeting a 60 degree slope for 600 ticks, its position's bits
/// stop changing by tick 60 and its transform is not written after.
fn steep(seeds: &[Seed]) -> Check {
    let r = run(Scene::Steep, Vec3::new(0.1, -0.1, 0.0), 600, seeds)?;
    let rest = r.at[60];
    for t in 60..600 {
        let at = r.at[t + 1];
        let same = at.x.to_bits() == rest.x.to_bits()
            && at.y.to_bits() == rest.y.to_bits()
            && at.z.to_bits() == rest.z.to_bits();
        ensure!(
            same && !r.wrote[t],
            "pressed into a steep slope it is at {at:?} after tick {t} and wrote {}, after \
             resting at {rest:?}",
            r.wrote[t]
        );
    }
    Ok(())
}

#[test]
fn pressed_into_a_steep_slope_it_does_not_creep() {
    steep(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_walk_that_creeps_up_a_steep_slope_is_refused() {
    refused(steep(&[Seed::NeverRests]), "after resting");
}
