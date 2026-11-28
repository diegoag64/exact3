//! The same exercised collider query links into each incremental byte control.
use exact_game_collide::{self as collide, Collider, Filter, Ray, Shape};
use exact_game_core::{Game, Identity, Input, Registration, Sim, Transform, World};
use exact_game_math::{Pose, Vec3};

struct Grid;
impl exact_game_spatial::Grid for Grid {
    const CELL: f32 = 2.;
    const COARSE: u32 = 64;
}

struct Range;
impl Game for Range {
    type Args = ();

    fn registration() -> Registration {
        collide::register::<Grid>(Registration::new())
    }

    fn setup(w: &mut World, _: &()) {
        w.spawn((
            Transform(Pose {
                translation: Vec3::new(5., 0., 0.),
                ..Pose::IDENTITY
            }),
            Collider::new(Shape::Sphere { radius: 1. }),
        ));
    }

    fn tick(w: &mut World, _: &Input, _: &()) {
        w.propagate();
        let ray = Ray {
            origin: Vec3::ZERO,
            direction: Vec3::X,
            max: 10.,
            filter: Filter::ALL,
        };
        assert!(
            collide::of(w).raycast(&ray).is_some(),
            "the ray must meet the sphere"
        );
    }
}

#[no_mangle]
pub extern "C" fn collision_query(ticks: u32) -> u64 {
    let Ok(mut sim) = Sim::new::<Range>((), 0, Identity::default()) else {
        panic!("collision fixture could not register");
    };
    sim.step(ticks.into());
    sim.hash()
}
