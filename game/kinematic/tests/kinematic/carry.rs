//! Bodies and ground that carries together (LLP 1183.008.010 H4, H5): a body
//! whose contact volume is taken away still blocks, and a run loaded there
//! continues as the run that went on; a character on another's head is carried
//! as that one's pose turns; a carry a wall stops part way leaves nothing
//! pending; a carry stays in its character's plane; and at rest a walk writes
//! neither the pose nor where it stands, counted by their marks.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, registration, text, Check, Meter};
use exact_game_collide::{Collider, Shape};
use exact_game_core::engine;
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{touching, walk, Body, Character, Limits, Riding, Seed};

/// A budget, with bodies and ground that carries.
pub struct Both;
impl Limits for Both {
    const PAIRS: usize = 64;
    const BODIES: bool = true;
    const RIDING: bool = true;
}

const WORLD: u32 = 1;
const WALKERS: u32 = 2;
const VOLUMES: u32 = 4;

fn at(x: f32, y: f32) -> Transform {
    Transform(Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    })
}

fn walker() -> Character {
    let mut c = Character::new(0.5, 2.0);
    c.touches = WORLD | WALKERS;
    c
}

/// What a scene holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Scene {
    /// A floor; a character with a body and a small contact volume of its own,
    /// and one with a body three to its left.
    #[default]
    Volume,
    /// A character with a body in the air, and one above it.
    Head,
    /// A floor, a platform a unit across whose top is at one and a half, a
    /// character on it, and a wall on the floor whose face is at 0.9.
    Wall,
    /// The same with no wall, the character held to the plane `z = 0`.
    Plane,
}

pub struct Scenes;
impl Game for Scenes {
    type Args = Scene;
    fn registration() -> Registration {
        registration::<Both>()
    }
    fn setup(w: &mut World, scene: &Scene) {
        touching::begin(w);
        let body = Body { on: WALKERS };
        let floor = Collider::new(Shape::Box {
            half: Vec3::new(20.0, 0.5, 20.0),
        })
        .on(WORLD);
        match scene {
            Scene::Volume => {
                w.spawn((at(0.0, -0.5), floor));
                let ball = Collider::new(Shape::Sphere { radius: 0.1 }).on(VOLUMES);
                w.spawn((at(1.5, 1.01), walker(), body, ball));
                w.spawn((at(-1.5, 1.01), walker(), body));
            }
            Scene::Head => {
                w.spawn((at(0.0, 0.0), walker(), body));
                w.spawn((at(0.0, 2.5), walker(), body));
            }
            Scene::Wall | Scene::Plane => {
                w.spawn((at(0.0, -0.5), floor));
                let platform = Collider::new(Shape::Box {
                    half: Vec3::new(1.0, 0.25, 1.0),
                })
                .on(WORLD);
                w.spawn((at(0.0, 1.25), platform));
                let rider = match scene {
                    Scene::Plane => walker().in_plane(Vec3::Z),
                    _ => walker(),
                };
                w.spawn((at(0.0, 2.6), rider));
                if *scene == Scene::Wall {
                    let wall = Collider::new(Shape::Box {
                        half: Vec3::new(0.5, 3.0, 3.0),
                    })
                    .on(WORLD);
                    w.spawn((at(1.4, 3.0), wall));
                }
            }
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Scene) {}
}

fn e(index: u32) -> Entity {
    Entity {
        index,
        generation: 0,
    }
}

fn x(w: &World, who: Entity) -> Vec3 {
    w.require::<Transform>(who).0.translation
}

fn started(scene: Scene, seeds: &[Seed]) -> Result<Sim, String> {
    let mut sim = Sim::new::<Scenes>(scene, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    Ok(sim)
}

const FALL: Vec3 = Vec3::new(0.0, -0.1, 0.0);

/// The second walks right a tenth a tick, forty times: where it ends.
fn toward(w: &mut World) -> Vec3 {
    for _ in 0..40 {
        walk(w, e(2), Vec3::new(0.1, -0.1, 0.0));
    }
    x(w, e(2))
}

/// The second walks once, the first's contact volume is taken away and the
/// second walks again; a save
/// then is loaded. In both, the second walks into the first and stops apart by
/// their two radii, at the same place.
fn volume_gone(seeds: &[Seed]) -> Check {
    let mut sim = started(Scene::Volume, seeds)?;
    sim.edit(|w| {
        walk(w, e(2), FALL);
        w.remove::<Collider>(e(1));
        walk(w, e(2), FALL);
    });
    let mut loaded = Sim::load::<Scenes>(&sim.save()).map_err(text)?;
    inject(&mut loaded, seeds, &[]);
    let went = sim.edit(toward);
    let load = loaded.edit(toward);
    let apart = 1.5 - went.x;
    ensure!(
        went == load && (1.0 - 1e-3..=1.1).contains(&apart),
        "with its volume taken away the first stopped the second {apart} from it, at {went:?}; \
         loaded there, at {load:?}"
    );
    Ok(())
}

#[test]
fn a_body_whose_volume_is_taken_away_still_blocks_and_a_load_agrees() {
    volume_gone(&[]).unwrap();
}

/// The second falls onto the first's head; the first is rolled a right angle
/// about `z`, and the second, walked with no motion, is carried to its place
/// in the first's frame.
fn rolled(seeds: &[Seed]) -> Check {
    let mut sim = started(Scene::Head, seeds)?;
    sim.edit(|w| {
        for _ in 0..30 {
            walk(w, e(1), FALL);
        }
        let riding = w.get::<Riding>(e(1)).map(|r| *r);
        let Some(r) = riding.filter(|r| r.ground == e(0)) else {
            return Err(format!("on the other's head it rides {riding:?}"));
        };
        let turn = Quat::from_axis_angle(Vec3::Z, core::f32::consts::FRAC_PI_2);
        w.require_mut::<Transform>(e(0)).0.rotation = turn;
        walk(w, e(1), Vec3::ZERO);
        let Riding { local, .. } = r;
        let place = Pose {
            rotation: turn,
            ..Pose::IDENTITY
        }
        .transform(local);
        let off = (x(w, e(1)) - place).length();
        ensure!(
            off < 1e-4,
            "the one beneath turned; the one on its head is {off} from its place, at {:?}",
            x(w, e(1))
        );
        Ok(())
    })
}

#[test]
fn a_character_on_a_turning_character_is_carried_past_its_body() {
    rolled(&[]).unwrap();
}

/// Moves the platform by `by`, then walks the rider with a fall; how far it
/// moved.
fn ride(w: &mut World, by: Vec3) -> Vec3 {
    let was = x(w, e(2));
    w.require_mut::<Transform>(e(1)).0.translation += by;
    walk(w, e(2), FALL);
    x(w, e(2)) - was
}

fn settle(w: &mut World) {
    for _ in 0..20 {
        walk(w, e(2), FALL);
    }
}

/// The platform moves a unit toward the wall, which stops the rider part way;
/// the wall goes, and the platform, still, carries the rider no further than
/// the rounding of its place in the platform's frame, and then not at all.
fn blocked(seeds: &[Seed]) -> Check {
    let mut sim = started(Scene::Wall, seeds)?;
    sim.edit(|w| {
        settle(w);
        let stopped = ride(w, Vec3::new(1.0, 0.0, 0.0));
        ensure!(
            (0.3..0.5).contains(&stopped.x),
            "the wall let the rider be carried {stopped:?}"
        );
        w.despawn(e(3));
        let after = [ride(w, Vec3::ZERO), ride(w, Vec3::ZERO)];
        ensure!(
            after[0].length() < 1e-5 && after[1] == Vec3::ZERO,
            "with the wall gone and the platform still, the rider moved {after:?}"
        );
        Ok(())
    })
}

#[test]
fn a_carry_a_wall_stops_leaves_nothing_pending() {
    blocked(&[]).unwrap();
}

/// The platform moves half a unit along the plane's normal, then a unit
/// across: the rider held to the plane keeps its `z` bit for bit, and is
/// carried across.
fn planar(seeds: &[Seed]) -> Check {
    let mut sim = started(Scene::Plane, seeds)?;
    sim.edit(|w| {
        settle(w);
        let off = ride(w, Vec3::new(0.0, 0.0, 0.5));
        let across = ride(w, Vec3::new(1.0, 0.0, 0.0));
        ensure!(
            off == Vec3::ZERO && x(w, e(2)).z == 0.0 && (across.x - 1.0).abs() < 1e-5,
            "held to its plane, the rider moved {off:?} with the platform off it and {across:?} \
             with it across"
        );
        Ok(())
    })
}

#[test]
fn a_carry_stays_in_its_characters_plane() {
    planar(&[]).unwrap();
}

/// The rows of `C` the rider's walks marked while `f` ran.
fn marked<C: exact_game_core::Stored, T>(w: &mut World, f: impl FnOnce(&mut World) -> T) -> usize {
    let key = w.capability::<Meter>().0;
    let since = engine::marks(w, &key).revision();
    f(w);
    let marks = engine::marks(w, &key);
    marks.changed::<C>(since).filter(|who| *who == e(2)).count()
}

/// At rest on a still platform, a walk marks neither the rider's pose nor
/// where it stands; carried by a platform that moves, it marks the pose once
/// and where it stands not at all.
fn writes(seeds: &[Seed]) -> Check {
    let mut sim = started(Scene::Plane, seeds)?;
    sim.edit(|w| {
        settle(w);
        let still = [
            marked::<Transform, _>(w, |w| ride(w, Vec3::ZERO)),
            marked::<Riding, _>(w, |w| ride(w, Vec3::ZERO)),
        ];
        let moving = [
            marked::<Transform, _>(w, |w| ride(w, Vec3::new(0.1, 0.0, 0.0))),
            marked::<Riding, _>(w, |w| ride(w, Vec3::new(0.1, 0.0, 0.0))),
        ];
        ensure!(
            still == [0, 0] && moving == [1, 0],
            "the rider's pose and where it stands were marked {still:?} at rest and {moving:?} \
             carried"
        );
        Ok(())
    })
}

#[test]
fn at_rest_a_walk_marks_nothing_and_carried_it_marks_its_pose_alone() {
    writes(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_volume_gone_unseen_is_refused() {
    refused(volume_gone(&[Seed::VolumeGoneUnseen]), "loaded there");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_carry_that_meets_its_grounds_body_is_refused() {
    refused(rolled(&[Seed::GroundBodyMet]), "from its place");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_blocked_carry_that_keeps_its_place_is_refused() {
    refused(blocked(&[Seed::BlockedCarryKept]), "the platform still");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_carry_off_the_plane_is_refused() {
    refused(planar(&[Seed::CarryOffPlane]), "held to its plane");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_unchanged_place_rewritten_is_refused() {
    refused(writes(&[Seed::AnchorRewritten]), "were marked");
}
