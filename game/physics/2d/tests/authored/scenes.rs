//! Small planar scenes a first game was built from: a pinned seesaw a moving
//! kinematic lifter tips, and a swept disc that strikes a sealed convex
//! polygon and crosses a ray gate on its way back. Each keeps its seed.
use super::physics::*;
use exact_game_core::{Entity, Game, Identity, Input, Sim, Transform, World};
use exact_game_math::{Pose, Vec2, Vec3};

struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(Limits::sized(16, 64, 4)));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.),
        ..Pose::IDENTITY
    }
}

fn block(x: f32, y: f32) -> BodyShape {
    BodyShape::new(Shape::Box {
        half: Vec3::new(x, y, 0.5),
    })
}

fn pose(sim: &Sim, e: Entity) -> Pose {
    sim.world().require::<Transform>(e).0
}

/// A plank pinned at its centre to a pivot that touches nothing, and a lifter
/// under its left arm rising for 30 ticks: the plank's centre and the pivot's
/// distance, and the plank's turn about z.
fn seesaw(pinned: bool) -> (f32, f32) {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let (plank, lifter) = sim.edit(|w| {
        let mut ghost = BodyShape::new(Shape::Sphere { radius: 0.1 });
        ghost.layers = 0;
        ghost.touches = 0;
        let pivot = spawn_body(w, BodyDef::new(Motion::Static, at(0., 1.)), &[ghost]).unwrap();
        let plank = spawn_body(
            w,
            BodyDef::new(Motion::Dynamic, at(0., 1.)),
            &[block(2., 0.1)],
        );
        let plank = plank.unwrap();
        if pinned {
            spawn_joint(w, JointDef::pin(pivot, plank)).unwrap();
        }
        let def = BodyDef::new(Motion::Kinematic, at(-1.5, 0.5));
        let lifter = spawn_body(w, def, &[block(0.3, 0.3)]).unwrap();
        (plank, lifter)
    });
    for tick in 1..=30 {
        sim.edit(|w| {
            let to = at(-1.5, 0.5 + 0.02 * tick as f32);
            move_kinematic(w, lifter, Prescription::Pose(to)).unwrap();
        });
        sim.step(1);
    }
    let p = pose(&sim, plank);
    let drift = (p.translation - Vec3::new(0., 1., 0.)).length();
    (drift, 2. * p.rotation.z.atan2(p.rotation.w))
}

#[test]
fn a_kinematic_lifter_tips_a_pinned_seesaw_about_its_pivot() {
    let (drift, turn) = seesaw(true);
    println!("pinned plank: centre {drift} from the pivot, turned {turn}");
    assert!(drift < 0.01, "the pinned centre moved {drift}");
    assert!(
        turn < -0.1,
        "the lifted left arm turns the plank clockwise: {turn}"
    );
}

/// Seed: without the pin the plank leaves the pivot.
#[test]
fn a_seesaw_without_its_pin_is_refused() {
    let (drift, turn) = seesaw(false);
    println!("unpinned plank: centre {drift} from the pivot, turned {turn}");
    assert!(drift >= 0.01, "{drift}");
}

/// A disc thrown at 300 units/s at a sealed triangle, gravity off, and a
/// vertical ray across its path between its start and the triangle, which the
/// slow rebound crosses over several ticks: whether an impact named the
/// triangle, whether the disc ended on its near side, and whether the gate saw
/// the disc after the strike.
fn wedge(swept: bool) -> (bool, bool, bool) {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let (triangle, disc) = sim.edit(|w| {
        w.insert_resource(Gravity2D {
            acceleration: [0., 0.],
        });
        let corners = vec![Vec2::new(0., -1.), Vec2::new(0.3, -1.), Vec2::new(0., 1.)];
        w.insert_resource(Shapes2D::seal(vec![corners], vec![]).unwrap());
        let shape = BodyShape::new(ShapeSource::convex(0));
        let triangle = spawn_body(w, BodyDef::new(Motion::Static, at(4., 0.)), &[shape]).unwrap();
        let mut def = BodyDef::new(Motion::Dynamic, at(0., 0.));
        def.swept = swept;
        def.linear_velocity = Vec2::new(300., 0.);
        def.material.restitution = 0.05;
        let disc = spawn_body(w, def, &[BodyShape::new(Shape::Sphere { radius: 0.3 })]);
        (triangle, disc.unwrap())
    });
    let (mut struck, mut seen) = (false, false);
    for _ in 0..60 {
        sim.step(1);
        sim.edit(|w| {
            struck |= w.resource::<Impacts>().iter().any(|i| {
                [i.low, i.high]
                    .iter()
                    .any(|k| body_of(w, k.to_entity()) == Some(triangle))
            });
            let gate = ray_first(w, Vec3::new(2., -1., 0.), Vec3::Y, 2., QueryFilter::ALL);
            let hit = gate.unwrap().map(|h| h.body.to_entity());
            seen |= struck && hit == Some(disc);
        });
    }
    let near = pose(&sim, disc).translation.x < 4.;
    (struck, near, seen)
}

#[test]
fn a_swept_disc_strikes_a_sealed_polygon_and_crosses_a_ray_gate_back() {
    assert_eq!(wedge(true), (true, true, true));
}

/// Seed: the same disc unswept is held by a speculative contact and reports no
/// strike, so neither the impact nor the gate after it is seen.
#[test]
fn an_unswept_disc_through_a_sealed_polygon_is_refused() {
    let (struck, near, seen) = wedge(false);
    println!("unswept disc: struck {struck}, near side {near}, seen {seen}");
    assert!(!struck && !seen, "{near}");
}
