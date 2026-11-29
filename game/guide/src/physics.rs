//! The physics chapter's examples (GUIDE.md, "Physics"): a small planar game, a
//! paddle the player drives into a stack of boxes, compiled and run.

// guide:physics
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_physics_2d::{self as physics, BodyDef, BodyShape, Motion};

/// The game's own record of its bodies: a resource, so saved and hashed with them.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Shelf {
    pub paddle: Entity,
    pub boxes: [Entity; 3],
    pub paddle_x: f32,
    /// Ticks in which a contact between two bodies began.
    pub touches: u32,
    /// The body a ray along the floor found at the last tick.
    pub seen: Option<Entity>,
}

components! { resources: [Shelf] }

/// The capacities of this world: the default is an empty world, which refuses
/// its first body's step.
pub fn limits() -> physics::Limits {
    physics::Limits {
        max_entity_slots: 64,
        max_bodies: 16,
        max_colliders: 16,
        max_active_pairs: 64,
        max_manifolds: 64,
        max_touching_pairs: 64,
        max_constraint_rows: 1024,
        max_impacts: 64,
        max_scratch_bytes: 1 << 20,
        max_map_row_slots: 256,
        ..Default::default()
    }
}

pub fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.),
        ..Pose::IDENTITY
    }
}

pub fn block(x: f32, y: f32) -> BodyShape {
    BodyShape::new(physics::Shape::Box {
        half: Vec3::new(x, y, 0.5),
    })
}

pub struct ShelfGame;

impl Game for ShelfGame {
    type Args = ();

    fn registration() -> Registration {
        physics::register(Registration::new().list(list()))
    }

    fn setup(w: &mut World, _: &()) {
        physics::initialize(w, Some(limits()));
        let floor = BodyDef::new(Motion::Static, at(0., -0.5));
        physics::spawn_body(w, floor, &[block(10., 0.5)]).unwrap();
        let paddle = BodyDef::new(Motion::Kinematic, at(-3., 0.3));
        let paddle = physics::spawn_body(w, paddle, &[block(0.3, 0.3)]).unwrap();
        let boxes = [0., 1., 2.].map(|i| {
            let def = BodyDef::new(Motion::Dynamic, at(0., 0.5 + i));
            physics::spawn_body(w, def, &[block(0.5, 0.5)]).unwrap()
        });
        let shelf = Shelf {
            paddle,
            boxes,
            paddle_x: -3.,
            touches: 0,
            seen: None,
        };
        w.insert_resource(shelf);
    }

    fn tick(w: &mut World, input: &Input, _: &()) {
        shelf_tick(w, input);
    }
}
// guide:physics:end

// guide:physics-tick
pub fn shelf_tick(w: &mut World, input: &Input) {
    let mut shelf = *w.resource::<Shelf>();
    let player = input.player(Player(0));
    // A kinematic body moves to the pose it is given, pushing what is in its way.
    if player.held("push") {
        shelf.paddle_x += 0.02;
        let pose = physics::KinematicMotion::Pose(at(shelf.paddle_x, 0.3));
        physics::move_kinematic(w, shelf.paddle, pose).unwrap();
    }
    // A dynamic body is moved by forces and impulses; a nonzero one wakes it.
    if player.pressed("hop") {
        physics::apply_impulse(w, shelf.boxes[2], Vec2::new(0., 4.), None).unwrap();
    }
    physics::step(w).unwrap();
    // Contacts began and ended at this step, between colliders.
    let contacts = w.resource::<physics::PublishedContacts>();
    let began = contacts.0.iter().any(|c| c.phase == physics::Phase::Began);
    shelf.touches += u32::from(began);
    // Queries read the step's result and write nothing.
    let filter = physics::QueryFilter {
        except: Some(physics::EntityKey::from_entity(shelf.paddle)),
        ..physics::QueryFilter::ALL
    };
    let origin = Vec3::new(-6., 0.2, 0.);
    let hit = physics::ray_first(w, origin, Vec3::X, 12., filter).unwrap();
    shelf.seen = hit.map(|hit| hit.body.to_entity());
    if *w.resource::<Shelf>() != shelf {
        *w.resource_mut::<Shelf>() = shelf;
    }
}

/// Whether every box sleeps: a body that has stayed under the sleep speeds for
/// the configured quiet ticks stops being stepped until something wakes it.
pub fn asleep(w: &Read) -> bool {
    let shelf = *w.resource::<Shelf>();
    shelf.boxes.iter().all(|&e| {
        let v = w.get::<physics::Velocity2D>(e).unwrap();
        v.flags & physics::FLAG_ASLEEP != 0
    })
}
// guide:physics-tick:end

// guide:physics-check
pub fn press(sim: &mut Sim, action: &str) {
    let at = sim.tick();
    let kind = InputKind::Pressed(action.into());
    let player = Player(0);
    sim.input(InputEvent { at, player, kind }).unwrap();
}

/// The stack settles and sleeps; the paddle wakes it; a save taken while it
/// moves loads and continues to the same hash; a fork runs the same.
pub fn check_the_shelf() {
    let mut sim = Sim::new::<ShelfGame>((), 1, Identity::default()).unwrap();
    sim.step(90);
    assert!(asleep(&sim.world()), "the stack comes to rest");
    press(&mut sim, "push");
    sim.step(150);
    assert!(!asleep(&sim.world()), "the paddle wakes the stack");
    let mut loaded = Sim::load::<ShelfGame>(&sim.save()).unwrap();
    // A fork copies no physics bytes when no edit is owed.
    let budget = ForkBudget {
        ticks: 120,
        bytes: 0,
    };
    let mut fork = sim.fork(budget).unwrap();
    for other in [&mut loaded, &mut fork] {
        other.step(120);
    }
    sim.step(120);
    assert_eq!(loaded.hash(), sim.hash());
    assert_eq!(fork.hash(), sim.hash());
    let shelf = *sim.world().resource::<Shelf>();
    assert!(shelf.touches > 0 && shelf.seen.is_some(), "{shelf:?}");
}
// guide:physics-check:end

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_physics_examples_run() {
        check_the_shelf();
    }

    /// Seed: the shelf under the default capacities, an empty world, refuses its
    /// first step and names the capacity that ran out.
    #[test]
    fn seeded_default_limits_refuse_the_first_step() {
        let mut sim = Sim::new::<ShelfGame>((), 1, Identity::default()).unwrap();
        sim.edit(|w| w.insert_resource(physics::Limits::default()));
        let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sim.step(1)));
        let message = refused.unwrap_err();
        let message = message.downcast_ref::<String>().unwrap();
        let ran_out = r#"Capacity { field: "max_entity_slots", required: 1, limit: 0 }"#;
        assert!(message.ends_with(ran_out), "{message}");
    }
}

#[doc = include_str!("../SPATIAL.md")]
pub mod spatial {}
