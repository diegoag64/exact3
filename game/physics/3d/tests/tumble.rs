//! Angular momentum from the independent principal moments of a uniform cuboid.
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_physics_3d::{self as p, BodyDef, BodyShape, Motion, Shape, Velocity3D};

const HALF: Vec3 = Vec3::new(0.1, 0.3, 0.5);

struct Tumble;
impl Game for Tumble {
    type Args = Quat;
    fn registration() -> Registration {
        p::register(Registration::new().hz(60))
    }
    fn setup(w: &mut World, local: &Quat) {
        p::initialize(w, Some(p::Limits::sized(1, 1, 0)));
        let mut body = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        body.gravity_scale = 0.;
        body.angular_damping = 0.;
        body.angular_velocity = Vec3::new(2., 3., 7.);
        let mut part = BodyShape::new(Shape::Box { half: HALF });
        part.pose.rotation = *local;
        p::spawn_body(w, body, &[part]).unwrap();
    }
    fn tick(w: &mut World, _: &Input, _: &Quat) {
        p::step(w).unwrap();
    }
}

fn angular_momentum_per_mass(sim: &Sim, local: Quat) -> Vec3 {
    let w = sim.world();
    let mut bodies = w.query::<&Velocity3D>();
    let (root, velocity) = bodies.iter().next().unwrap();
    let rotation = w.require::<Transform>(root).0.rotation * local;
    let [x, y, z] = velocity.angular;
    let spin = rotation.inverse().rotate(Vec3::new(x, y, z));
    // The diagonal central inertia per unit mass of a uniform box.
    rotation.rotate(Vec3::new(
        (HALF.y * HALF.y + HALF.z * HALF.z) * spin.x,
        (HALF.x * HALF.x + HALF.z * HALF.z) * spin.y,
        (HALF.x * HALF.x + HALF.y * HALF.y) * spin.z,
    )) / 3.
}

#[test]
fn a_tumbling_crate_preserves_angular_momentum_in_free_flight() {
    let mut sim = Sim::new::<Tumble>(Quat::IDENTITY, 1, Identity::default()).unwrap();
    let initial = angular_momentum_per_mass(&sim, Quat::IDENTITY);
    sim.step(1);
    let after = angular_momentum_per_mass(&sim, Quat::IDENTITY);
    let relative = (after - initial).length() / initial.length();
    assert!(
        relative < 2e-6,
        "torque-free change {relative:.4}: {initial:?} -> {after:?}"
    );
}

#[path = "architecture/free.rs"]
mod family;

#[test]
fn every_free_body_conserves_momentum_and_energy_on_its_first_tick() {
    family::read_family(1, |_| {}).unwrap();
}

#[test]
fn torque_free_family() {
    println!("{:#018x}", family::read_family(1000, |_| {}).unwrap());
}

#[test]
fn a_tilted_collider_takes_its_impulse_torque_and_damping_in_world_space() {
    let local = Quat::from_axis_angle(Vec3::new(1., 2., -1.).normalize_or_zero(), 0.68);
    let mut sim = Sim::new::<Tumble>(local, 1, Identity::default()).unwrap();
    let torque = Vec3::new(-2., 1., 3.);
    let impulse = Vec3::new(0.7, -1., 0.2);
    let arm = Vec3::new(0.3, 0.1, -0.25);
    let mass = 8. * HALF.x * HALF.y * HALF.z;
    let mut expected = angular_momentum_per_mass(&sim, local) * mass + arm.cross(impulse);
    sim.edit(|w| {
        let root = w.query::<&Velocity3D>().iter().next().unwrap().0;
        p::apply_impulse(w, root, impulse, Some(arm)).unwrap();
        p::apply_torque(w, root, torque).unwrap();
        p::set_damping(w, root, 0., 1.5).unwrap();
    });
    let h = 1. / 240.;
    for _ in 0..4 {
        expected = (expected + torque * h) / (1. + 1.5 * h);
    }
    sim.step(1);
    let observed = angular_momentum_per_mass(&sim, local) * mass;
    assert!((observed - expected).length() < 3e-6 * expected.length());
    let mut loaded = Sim::load::<Tumble>(&sim.save()).unwrap();
    for _ in 0..40 {
        sim.step(1);
        loaded.step(1);
        assert_eq!(sim.hash(), loaded.hash());
    }
}

#[test]
fn an_unresolved_large_turn_preserves_the_free_invariants() {
    let mut sim = Sim::new::<Tumble>(Quat::IDENTITY, 1, Identity::default()).unwrap();
    let initial_spin = Vec3::new(2e4, 3e4, 7e4);
    let root = sim.edit(|w| {
        let root = w.query::<&Velocity3D>().iter().next().unwrap().0;
        p::set(
            w,
            root,
            Velocity3D {
                angular: [initial_spin.x, initial_spin.y, initial_spin.z],
                ..Default::default()
            },
        );
        root
    });
    let l = angular_momentum_per_mass(&sim, Quat::IDENTITY);
    sim.step(1);
    let after = angular_momentum_per_mass(&sim, Quat::IDENTITY);
    let [x, y, z] = sim.world().require::<Velocity3D>(root).angular;
    assert!((after - l).length() < 3e-6 * l.length());
    assert!((Vec3::new(x, y, z).dot(after) / initial_spin.dot(l) - 1.).abs() < 3e-6);
}

mod common;

#[test]
fn soft_locks_hold_the_declared_spin_at_general_poses() {
    let (held, total) = family::soft_lock_flights(30, 0., |_| {});
    assert_eq!(held, total);
}

#[test]
fn seeded_lifting_the_soft_lock_changes_the_flight() {
    assert_eq!(family::soft_lock_flights(30, 0.01, |_| {}).0, 0);
}

#[test]
fn a_plate_spinning_about_a_principal_axis_fits_its_contact_capacity() {
    let mut sim = common::scene();
    sim.edit(|w| {
        w.insert_resource(p::Limits::sized(2, 0, 0));
        let mut plate = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        plate.gravity_scale = 0.;
        plate.angular_velocity = Vec3::X * 7.;
        let part = BodyShape::new(Shape::Box {
            half: Vec3::new(0.025, 0.7, 1.),
        });
        p::spawn_body(w, plate, &[part]).unwrap();
        let wall = BodyDef::new(
            Motion::Static,
            Pose {
                translation: Vec3::X * 0.255,
                ..Pose::IDENTITY
            },
        );
        let part = BodyShape::new(Shape::Sphere { radius: 0.04 });
        p::spawn_body(w, wall, &[part]).unwrap();
        assert_eq!(p::step(w).map(|r| r.manifolds), Ok(0));
    });
}
