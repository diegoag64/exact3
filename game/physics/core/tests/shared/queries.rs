use super::{install_shapes, physics::*};
use exact_game_core::{Entity, ForkBudget, Game, Identity, Input, Sim, Transform, World};
use exact_game_math::{Pose, Vec3};

struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(
            w,
            Some(Limits {
                max_bodies: 128,
                max_colliders: 128,
                max_entity_slots: 256,
                max_active_pairs: 128,
                max_manifolds: 128,
                max_touching_pairs: 128,
                max_map_row_slots: 128,
                max_constraint_rows: 256,
                max_scratch_bytes: 1 << 20,
                ..Limits::default()
            }),
        );
        install_shapes(w);
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

const SHAPES: [ShapeSource; 5] = [
    ShapeSource::Primitive(Shape::Sphere { radius: 0.5 }),
    ShapeSource::Primitive(Shape::Capsule {
        radius: 0.5,
        half_height: 0.5,
    }),
    ShapeSource::Primitive(Shape::Box {
        half: Vec3::new(0.5, 0.5, 0.5),
    }),
    ShapeSource::Sealed(ShapeRef {
        table_kind: 1,
        ordinal: 0,
    }),
    ShapeSource::Sealed(ShapeRef {
        table_kind: 2,
        ordinal: 0,
    }),
];

fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.),
        ..Pose::IDENTITY
    }
}

fn body(w: &mut World, shape: ShapeSource, at: Pose, layer: u32, sensor: bool) -> Entity {
    let mut part = BodyShape::new(shape);
    part.layers = layer;
    part.sensor = sensor;
    spawn_body(w, BodyDef::new(Motion::Static, at), &[part]).unwrap()
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.00001, "{a} differs from {b}");
}

#[test]
fn every_shape_pair_reaches_the_known_axis_contact() {
    let mut worlds = 0;
    for seed in 0..8 {
        for (target, shape) in SHAPES.into_iter().enumerate() {
            let mut sim = Sim::new::<Scene>((), seed, Identity::default()).unwrap();
            let x = 2. + (seed as f32) * 0.125;
            let left = if target == 4 { x } else { x - 0.5 };
            let root = sim.edit(|w| {
                body(w, SHAPES[2], at(x, 4.), 1, false);
                body(w, shape, at(x, 0.), 2, false)
            });
            sim.step(1);
            sim.edit(|w| {
                let filter = QueryFilter {
                    layers: 2,
                    ..QueryFilter::ALL
                };
                let ray = Query::Ray {
                    origin: Vec3::ZERO,
                    direction: Vec3::X,
                    max_distance: 10.,
                };
                let hit = query(w, ray, filter, 2).unwrap();
                assert_eq!(hit.len(), 1);
                assert_eq!(hit[0].body.to_entity(), root);
                close(hit[0].distance, left);
                close(hit[0].point.x, left);
                close(hit[0].normal.x, -1.);
                for shape in SHAPES.into_iter().take(4) {
                    let cast = Query::Sweep {
                        shape,
                        pose: at(0., 0.),
                        delta: Vec3::X * 6.,
                    };
                    let hit = &query(w, cast, filter, 1).unwrap()[0];
                    close(hit.distance, left - 0.5);
                    close(hit.fraction, (left - 0.5) / 6.);
                    close(hit.point.x, left);
                    let overlap = Query::OverlapShape {
                        shape,
                        pose: at(x - 0.25, 0.),
                    };
                    assert_eq!(query(w, overlap, filter, 1).unwrap().len(), 1);
                }
                let point = Vec3::X * x;
                assert_eq!(
                    query(w, Query::OverlapPoint(point), filter, 1)
                        .unwrap()
                        .len(),
                    1
                );
                assert_eq!(
                    query(
                        w,
                        Query::OverlapRegion {
                            min: point - Vec3::splat(0.125),
                            max: point + Vec3::splat(0.125),
                        },
                        filter,
                        1
                    )
                    .unwrap()
                    .len(),
                    1
                );
                let near = Query::Nearest {
                    point: Vec3::ZERO,
                    max_distance: 10.,
                };
                let hit = &query(w, near, filter, 1).unwrap()[0];
                close(hit.distance, left);
                close(hit.point.x, left);
            });
            worlds += 1;
        }
    }
    println!(
        "{worlds} generated worlds and {} ordered convex sweeps",
        worlds * 4
    );
}

#[test]
fn grazing_inside_parallel_zero_length_and_result_order() {
    let mut sim = Sim::new::<Scene>((), 17, Identity::default()).unwrap();
    sim.edit(|w| {
        let a = body(w, SHAPES[0], at(3., 0.), 2, false);
        let b = body(w, SHAPES[0], at(3., 0.), 2, false);
        let sensor = body(w, SHAPES[0], at(1., 0.), 2, true);
        let ray = |y, max_distance| Query::Ray {
            origin: Vec3::new(0., y, 0.),
            direction: Vec3::X,
            max_distance,
        };
        let solids = QueryFilter {
            layers: 2,
            include_sensors: false,
            ..QueryFilter::ALL
        };
        let hits = query(w, ray(0.5, 3.), solids, 3).unwrap();
        assert_eq!(
            hits.iter().map(|h| h.body.to_entity()).collect::<Vec<_>>(),
            [a, b]
        );
        close(hits[0].distance, 3.);
        assert!(query(w, ray(0.5, 2.99), solids, 3).unwrap().is_empty());
        assert!(query(w, ray(0.5001, 10.), solids, 3).unwrap().is_empty());
        assert_eq!(
            query(w, ray(0., 10.), QueryFilter::ALL, 1).unwrap()[0]
                .body
                .to_entity(),
            sensor
        );
        assert_eq!(
            query(w, ray(0., 10.), solids, 1).unwrap()[0]
                .body
                .to_entity(),
            a
        );
        assert!(query(w, ray(0., 10.), solids, 0).unwrap().is_empty());
        for request in [
            Query::Ray {
                origin: Vec3::X * 3.,
                direction: Vec3::ZERO,
                max_distance: 0.,
            },
            Query::Sweep {
                shape: SHAPES[1],
                pose: at(3., 0.),
                delta: Vec3::ZERO,
            },
            Query::OverlapRegion {
                min: Vec3::X * 3.,
                max: Vec3::X * 3.,
            },
        ] {
            let hit = &query(w, request, solids, 1).unwrap()[0];
            assert_eq!(hit.distance, 0.);
        }
    });
}

#[test]
fn queries_see_edits_and_match_live_fork_restore_and_load_mid_cursor() {
    let mut sim = Sim::new::<Scene>((), 19, Identity::default()).unwrap();
    sim.hold_confirmation();
    let (root, query_request) = sim.edit(|w| {
        let root = body(w, SHAPES[2], at(3., 0.), 1, false);
        body(w, SHAPES[0], at(3., 0.), 2, true);
        let query_request = Query::Ray {
            origin: Vec3::ZERO,
            direction: Vec3::X,
            max_distance: 12.,
        };
        (root, query_request)
    });
    sim.step(1);
    let checkpoint = sim.checkpoint();
    let before = sim.save();
    let filter = QueryFilter {
        layers: 1,
        ..QueryFilter::ALL
    };
    let read = |sim: &mut Sim| sim.edit(|w| query(w, query_request, filter, 4).unwrap());
    close(read(&mut sim)[0].distance, 2.5);
    assert_eq!(sim.save(), before);
    sim.edit(|w| {
        begin_cold_rebuild(w);
        w.insert(root, Transform(at(7., 0.)));
    });
    let saved = sim.save();
    let mut fork = sim
        .fork(ForkBudget {
            ticks: 12,
            bytes: 1 << 20,
        })
        .unwrap();
    let mut loaded = Sim::load::<Scene>(&saved).unwrap();
    close(read(&mut sim)[0].distance, 6.5);
    assert_eq!(sim.save(), saved);
    for _ in 0..3 {
        let hits = read(&mut sim);
        assert_eq!(hits, read(&mut fork));
        assert_eq!(hits, read(&mut loaded));
        for path in [&mut sim, &mut fork, &mut loaded] {
            path.step(1);
        }
        assert_eq!(sim.save(), fork.save());
        assert_eq!(sim.save(), loaded.save());
    }
    sim.restore(&checkpoint).unwrap();
    assert_eq!(sim.save(), before);
    close(read(&mut sim)[0].distance, 2.5);
    assert_eq!(sim.save(), before);
}
