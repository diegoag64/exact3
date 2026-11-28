use exact_game_physics_3d as physics;
#[path = "../../core/tests/shared/authoring.rs"]
mod authoring;

type Vector = exact_game_math::Vec3;
type Velocity = physics::Velocity3D;
type Mass = physics::MassProps3D;
const TURN: Vector = Vector::Z;
const NO_TURN: Vector = Vector::ZERO;
const UNIT_BALL_MASS: f32 = std::f32::consts::PI / 6.;

fn inverse_inertia(mass: Mass) -> f32 {
    mass.inv_inertia[0]
}

const BALL_INERTIA_FACTOR: f32 = 0.1;

fn spin(v: Velocity) -> f32 {
    v.angular[2]
}

type RigidBody = physics::RigidBody3D;

fn spin_rate(rate: f32) -> exact_game_math::Vec3 {
    exact_game_math::Vec3::new(rate, 0., 0.)
}

/// Density mass for a tiny sphere: unit-density inertia would underflow
/// before the density applied, though both inverses are representable.
#[test]
fn density_mass_of_a_tiny_dense_sphere_is_representable() {
    use exact_game_core::{Game, Identity, Input, Sim, World};
    use physics::*;
    struct Tiny;
    impl Game for Tiny {
        type Args = ();
        fn registration() -> Registration {
            register(Registration::new())
        }
        fn setup(w: &mut World, _: &()) {
            initialize(w, None);
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let mut sim = Sim::new::<Tiny>((), 0, Identity::default()).unwrap();
    sim.edit(|w| {
        let mut def = BodyDef::new(Motion::Dynamic, exact_game_math::Pose::IDENTITY);
        def.mass = BodyMass::Density(1e20);
        let shape = BodyShape::new(Shape::Sphere { radius: 1e-10 });
        let root = spawn_body(w, def, &[shape]).expect("representable mass properties");
        let mass = *w.get::<MassProps3D>(root).unwrap();
        let expected_mass = 1e20 * 4. / 3. * std::f64::consts::PI * 1e-30;
        let expected_inertia = 0.4 * expected_mass * 1e-20;
        let close = |a: f32, b: f64| ((f64::from(a) - b) / b).abs() < 1e-5;
        assert!(close(mass.inv_mass, 1. / expected_mass), "{mass:?}");
        assert!(
            close(mass.inv_inertia[0], 1. / expected_inertia),
            "{mass:?}"
        );
        // An ordinary sphere keeps the bits it had.
        let unit = spawn_body(
            w,
            BodyDef::new(Motion::Dynamic, exact_game_math::Pose::IDENTITY),
            &[BodyShape::new(Shape::Sphere { radius: 0.5 })],
        )
        .unwrap();
        let unit = *w.get::<MassProps3D>(unit).unwrap();
        let volume = 4. / 3. * std::f32::consts::PI * 0.125;
        assert_eq!(unit.inv_mass, volume.recip());
    });
}
