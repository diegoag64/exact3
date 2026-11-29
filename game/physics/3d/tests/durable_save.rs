#[path = "../../hulls/src/hulls.rs"]
#[allow(dead_code)]
mod added_hulls;
mod common;
#[path = "../../core/tests/shared/durable_save.rs"]
mod shared;

use added_hulls::AddedHulls;
use common::*;
use shared::*;

/// Stored scene and hull boundaries from the earlier build.
const CURRENT: Option<&str> = None;
const SCENE: &str = include_str!("main-durable/scene.txt");
const HULLS: &str = include_str!("main-durable/hulls.txt");

/// The seeded reader: every body's two dampings exchanged.
fn exchange_dampings(w: &mut World) {
    let mut bodies = Vec::new();
    w.query::<&RigidBody3D>()
        .for_each_entity(|e, _| bodies.push(e));
    for e in bodies {
        let mut row = *w.require::<RigidBody3D>(e);
        std::mem::swap(&mut row.linear_damping, &mut row.angular_damping);
        set(w, e, row);
    }
}

/// A prism and a point hull, as the hull constructors seal them.
fn added() -> Vec<ConvexHull3D> {
    let cloud = vec![
        Vec3::ZERO,
        Vec3::new(0.6, 0., 0.),
        Vec3::new(0., 0.5, 0.),
        Vec3::new(0., 0., 0.4),
        Vec3::splat(0.1),
    ];
    vec![
        ConvexHull3D::prism(0.3, 0.4).unwrap(),
        ConvexHull3D::from_points(cloud).unwrap(),
    ]
}

/// A prism and a point hull fall onto the floor and into each other, with a
/// kinematic block's move pending at the boundary.
fn hulls_boundary(hulls: Vec<ConvexHull3D>) -> Sim {
    let mut sim = scene();
    let mover = sim.edit(|w| {
        floor(w);
        w.insert_resource(Shapes3D::seal(hulls, vec![]).unwrap());
        distinct(w, -0.3, 0.6, BodyShape::new(ShapeSource::convex(0)), 0.);
        let hull = distinct(w, 0.2, 1.6, BodyShape::new(ShapeSource::convex(1)), 0.05);
        velocity(w, hull, -0.5, -2.);
        body(w, 2., 0.2, MotionKind::KINEMATIC, block(0.4, 0.2))
    });
    sim.step(12);
    sim.edit(|w| {
        let mut pose = w.require::<Transform>(mover).0;
        pose.translation.x += 0.25;
        move_kinematic(w, mover, KinematicMotion::Pose(pose)).unwrap();
    });
    sim
}

/// The added hulls' saved bytes, for a build without their constructors.
#[test]
#[ignore = "prints the added hulls' saved bytes"]
fn print_added_hulls() {
    for hull in added() {
        let hex: String = exact_game_data::encode(&hull)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        println!("hull {hex}");
    }
}

#[test]
#[ignore = "prints the fixture from the build that runs it"]
fn record_hulls() {
    record(hulls_boundary(added()));
}

/// The constructors reproduce the stored hull bytes. Live and reloaded hulls
/// follow the same free-rotation trace.
#[test]
fn the_earlier_builds_hull_save_continues_each_tick() {
    let mut fixture = parse(HULLS);
    fixture.ticks = parse(include_str!("main-durable/free-hulls.ticks")).ticks;
    assert_eq!(
        first_divergence(&fixture, hulls_boundary(added()), None),
        None
    );
    let found = first_divergence(&fixture, hulls_boundary(added()), Some(exchange_dampings));
    println!("exchanged dampings diverge at {found:?}");
    assert!(matches!(found, Some((_, "loaded"))), "{found:?}");
}

#[test]
fn the_saved_scene_continues_with_each_pinned_tick() {
    shared::check_scene(None);
}
