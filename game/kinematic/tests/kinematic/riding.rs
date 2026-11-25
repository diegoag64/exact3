//! Ground that carries (LLP 1183.008.010 H4): a character standing on a
//! platform that moves one unit across moves one unit, and one that rises half
//! a unit lifts it half a unit, while one standing beside it on the floor does
//! not move; at rest on ground that stays, a walk writes nothing; and where it
//! stood survives a rollback and a load, so the platform's next move carries it
//! there too.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, registration, text, Check};
use exact_game_collide::{Collider, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{touching, walk, Character, Limits, Riding, Seed};

/// A budget, with ground that carries.
pub struct Riders;
impl Limits for Riders {
    const PAIRS: usize = 64;
    const RIDING: bool = true;
}

pub struct Platform;

fn at(x: f32, y: f32) -> Transform {
    Transform(Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    })
}

/// A floor whose top is at zero, a platform a unit across whose top is at one
/// and a half, a character above the platform and one above the floor beside
/// it.
impl Game for Platform {
    type Args = ();
    fn registration() -> Registration {
        registration::<Riders>()
    }
    fn setup(w: &mut World, _: &()) {
        touching::begin(w);
        let floor = Collider::new(Shape::Box {
            half: Vec3::new(20.0, 0.5, 20.0),
        });
        w.spawn((at(0.0, -0.5), floor));
        let platform = Collider::new(Shape::Box {
            half: Vec3::new(1.0, 0.25, 1.0),
        });
        w.spawn((at(0.0, 1.25), platform));
        w.spawn((at(0.0, 2.6), Character::new(0.5, 2.0)));
        w.spawn((at(5.0, 1.1), Character::new(0.5, 2.0)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

const PLATFORM: Entity = Entity {
    index: 1,
    generation: 0,
};
const ON: Entity = Entity {
    index: 2,
    generation: 0,
};
const BESIDE: Entity = Entity {
    index: 3,
    generation: 0,
};
const FALL: Vec3 = Vec3::new(0.0, -0.1, 0.0);

fn x(w: &World, who: Entity) -> Vec3 {
    w.require::<Transform>(who).0.translation
}

/// Moves the platform by `by`, as a game does before it walks, then walks both
/// characters with a fall; gives how far each moved.
fn ride(w: &mut World, by: Vec3) -> (Vec3, Vec3) {
    let (on, beside) = (x(w, ON), x(w, BESIDE));
    w.require_mut::<Transform>(PLATFORM).0.translation += by;
    walk(w, ON, FALL);
    walk(w, BESIDE, FALL);
    (x(w, ON) - on, x(w, BESIDE) - beside)
}

/// What the platform's move did to each, against what it must do.
fn carried(sim: &mut Sim, by: Vec3, when: &str) -> Check {
    let (on, beside) = sim.edit(|w| ride(w, by));
    ensure!(
        (on - by).length() < 1e-5 && beside == Vec3::ZERO,
        "{when}: the platform moved {by:?}; the one on it was carried {on:?} and the one \
         beside it {beside:?}"
    );
    Ok(())
}

fn platform(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Platform>((), 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    let (stood, rest) = sim.edit(|w| {
        for _ in 0..20 {
            walk(w, ON, FALL);
            walk(w, BESIDE, FALL);
        }
        let stood = w.get::<Riding>(ON).map(|r| (r.ground, *r));
        (stood, ride(w, Vec3::ZERO))
    });
    ensure!(
        stood.is_some_and(|(g, _)| g == PLATFORM) && rest == (Vec3::ZERO, Vec3::ZERO),
        "standing on the platform it rides {stood:?}, and at rest the two moved {rest:?}"
    );
    let checkpoint = sim.checkpoint();
    carried(&mut sim, Vec3::new(1.0, 0.0, 0.0), "across")?;
    carried(&mut sim, Vec3::new(0.0, 0.5, 0.0), "up")?;
    sim.restore(&checkpoint).map_err(text)?;
    carried(&mut sim, Vec3::new(-1.0, 0.0, 0.0), "after a rollback")?;
    let mut loaded = Sim::load::<Platform>(&sim.save()).map_err(text)?;
    inject(&mut loaded, seeds, &[]);
    carried(&mut loaded, Vec3::new(0.0, 0.0, 1.0), "after a load")
}

#[test]
fn a_character_on_a_platform_that_moves_one_unit_moves_one_unit() {
    platform(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_carry_applied_twice_is_refused() {
    refused(platform(&[Seed::CarriedTwice]), "the one on it was carried");
}
