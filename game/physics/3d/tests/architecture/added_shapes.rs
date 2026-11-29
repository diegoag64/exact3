#[path = "../../../hulls/src/hulls.rs"]
#[allow(dead_code)]
mod added_hulls;
use added_hulls::AddedHulls;

use super::common::*;
use exact_game_data::Hasher;

/// A prism standing on its cap: it settles and sleeps, a swept ball strikes
/// its side and wakes it, and it settles again.
pub fn prism() -> u64 {
    prism_armed(|_| {})
}

/// The prism's digest with its world edited once by `arm`.
pub fn prism_armed(arm: fn(&mut World)) -> u64 {
    let hull = ConvexHull3D::prism(0.5, 0.75).unwrap();
    run(hull, Vec3::new(0., 0.76, 0.), Vec3::new(0., 0.4, 0.), arm)
}

/// A hull sealed from five points, one inside, resting on the face through
/// three of them, then struck by a swept ball as the prism is.
pub fn point_hull() -> u64 {
    point_hull_armed(|_| {})
}

/// The point hull's digest with its world edited once by `arm`.
pub fn point_hull_armed(arm: fn(&mut World)) -> u64 {
    let points = [Vec3::ZERO, Vec3::Y, Vec3::X, Vec3::Z, Vec3::splat(0.125)];
    let hull = ConvexHull3D::from_points(points.into()).unwrap();
    let reversed: Vec<_> = points.into_iter().rev().collect();
    assert_eq!(hull, ConvexHull3D::from_points(reversed).unwrap());
    run(hull, Vec3::new(0., 0.01, 0.), Vec3::new(0.3, 0.2, 0.3), arm)
}

/// Digests every tick's state, impacts and the queries' answers through
/// contact, sleep, a swept impact, the wake it causes and a second rest.
/// Panics if the shape never sleeps, the shot never sweeps into it, or the
/// impact does not wake it, so a pin cannot hold without the transitions.
fn run(hull: ConvexHull3D, at: Vec3, aim: Vec3, arm: fn(&mut World)) -> u64 {
    let mut game = scene();
    game.edit(arm);
    let solid = game.edit(|w| {
        floor(w);
        w.insert_resource(Shapes3D::seal(vec![hull], vec![]).unwrap());
        let def = BodyDef::new(
            Motion::Dynamic,
            Pose {
                translation: at,
                ..Pose::IDENTITY
            },
        );
        spawn_body(w, def, &[BodyShape::new(ShapeSource::convex(0))]).unwrap()
    });
    let mut digest = Hasher::new();
    let asleep = |game: &Sim| game.world().get::<Velocity3D>(solid).unwrap().flags == FLAG_ASLEEP;
    let mut tick = 0;
    let sample = |game: &mut Sim, digest: &mut Hasher, tick: &mut u64| {
        game.step(1);
        *tick += 1;
        digest.u64(game.hash());
        let impacts = game.world().resource::<Impacts>().as_slice().len();
        digest.u64(impacts as u64);
        super::trace_query::sample(game, digest);
        impacts
    };
    while !asleep(&game) {
        assert!(tick < 600, "the shape never sleeps");
        sample(&mut game, &mut digest, &mut tick);
    }
    digest.u64(tick);
    game.edit(|w| {
        let mut shot = BodyDef::new(
            Motion::Dynamic,
            Pose {
                translation: aim - Vec3::X * 3.,
                ..Pose::IDENTITY
            },
        );
        shot.linear_velocity = Vec3::X * 180.;
        shot.swept = true;
        spawn_body(w, shot, &[BodyShape::new(Shape::Sphere { radius: 0.05 })]).unwrap();
    });
    let impacts = sample(&mut game, &mut digest, &mut tick);
    assert!(impacts > 0, "the shot does not sweep into the shape");
    assert!(!asleep(&game), "the impact does not wake the shape");
    for _ in 0..120 {
        sample(&mut game, &mut digest, &mut tick);
    }
    digest.finish()
}
