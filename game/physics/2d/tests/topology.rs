mod common;
use common::*;
use exact_game_math::Vec2;
#[test]
fn sealed_chain_and_convex_traverse_seam() {
    for poly in [false, true] {
        let mut sim = scene();
        let e = sim.edit(|w| {
            no_gravity(w);
            let points = |arr: &[[f32; 2]]| arr.iter().map(|&[x, y]| Vec2::new(x, y)).collect();
            let shapes = Shapes2D::seal(
                vec![points(&[
                    [-0.2, -0.2],
                    [0.2, -0.2],
                    [0.2, 0.2],
                    [-0.2, 0.2],
                ])],
                vec![points(&[
                    [-10., 0.],
                    [-5., 0.],
                    [0., 0.],
                    [5., 0.],
                    [10., 0.],
                ])],
            )
            .unwrap();
            w.insert_resource(shapes);
            let chain = body(w, 0., 0., 0, circle(1.));
            w.insert(
                chain,
                ShapeRef {
                    table_kind: 2,
                    ordinal: 0,
                },
            );
            let b = body(
                w,
                -1.,
                0.2,
                2,
                if poly { block(0.2, 0.2) } else { circle(0.2) },
            );
            if poly {
                w.insert(
                    b,
                    ShapeRef {
                        table_kind: 1,
                        ordinal: 0,
                    },
                );
            }
            w.insert(b, Material::default());
            velocity(w, b, 2., 0.);
            b
        });
        for _ in 0..70 {
            sim.step(1);
            let v = *sim.world().get::<Velocity2D>(e).unwrap();
            assert!((v.linear[0] - 2.).abs() < 0.001 && v.linear[1].abs() < 0.001);
        }
    }
}
#[test]
fn seeded_missing_projectile_wake_cascade() {
    for swept in [false, true] {
        let mut sim = scene();
        let (_, boxes) = sim.edit(|w| {
            w.resource_mut::<Limits>().max_impacts = 8192;
            let (floor, boxes) = stack(w, 1, 10, false);
            for &e in &boxes {
                select_sweep(w, e, swept);
            }
            (floor, boxes)
        });
        sim.step(240);
        for &e in &boxes {
            assert_eq!(sim.world().get::<Velocity2D>(e).unwrap().flags, FLAG_ASLEEP);
        }
        sim.edit(|w| {
            let ball = body(w, -1.5, 0.5, 2, circle(0.2));
            velocity(w, ball, 90., 0.);
        });
        sim.step(1);
        let awake = |sim: &Sim| {
            boxes.iter().all(|&e| {
                let v = *sim.world().get::<Velocity2D>(e).unwrap();
                (v.flags, v.quiet_ticks) == (0, 0)
            })
        };
        assert!(awake(&sim));
        sim.edit(|w| {
            for &e in &boxes[1..] {
                set(
                    w,
                    e,
                    Velocity2D {
                        flags: FLAG_ASLEEP,
                        quiet_ticks: 30,
                        ..Default::default()
                    },
                );
            }
        });
        assert!(!awake(&sim));
    }
}
/// Terrain is static (LLP 1188 D1). The typed call refuses a moving chain before it
/// writes, and the step refuses a raw row that moves one by the same name, writes
/// nothing, and leaves an index a loaded world would build.
#[test]
fn a_raw_row_that_moves_terrain_is_refused_by_the_name_the_typed_calls_give() {
    let name = StepError::Invalid("static terrain body");
    for motion in [Motion::Kinematic, Motion::Dynamic] {
        let mut sim = scene();
        let chain = sim.edit(|w| {
            let points = [-10., -5., 0., 5., 10.].map(|x| Vec2::new(x, 0.)).to_vec();
            w.insert_resource(Shapes2D::seal(vec![], vec![points]).unwrap());
            let chain = body(w, 0., 0., 0, circle(1.));
            w.insert(
                chain,
                ShapeRef {
                    table_kind: 2,
                    ordinal: 0,
                },
            );
            body(w, 0.3, 0.3, 2, circle(0.25));
            chain
        });
        sim.step(2);
        let before = sim.save();
        assert_eq!(sim.edit(|w| set_motion(w, chain, motion)), Err(name));
        assert_eq!(sim.save(), before);
        let write = |w: &mut World, kind: u8| {
            let mut row = *w.require::<RigidBody2D>(chain);
            row.motion_kind = kind;
            set(w, chain, row);
        };
        sim.edit(|w| write(w, motion as u8));
        let raw = sim.save();
        assert_eq!(sim.edit(step).map(|_| ()), Err(name));
        assert_eq!(sim.save(), raw);
        sim.edit(|w| write(w, 0));
        let mut twin = Sim::load::<Scene>(&sim.save()).unwrap();
        for _ in 0..10 {
            sim.step(1);
            twin.step(1);
            assert_eq!(sim.save(), twin.save());
        }
    }
}

#[test]
fn seeded_unordered_pairs_violate_publication_order() {
    let mut sim = scene();
    sim.edit(|w| {
        for x in [0., 1., 2.] {
            body(w, x, 0., 2, circle(1.));
        }
    });
    sim.step(1);
    let good: Vec<_> = sim
        .world()
        .resource::<PublishedContacts>()
        .0
        .iter()
        .copied()
        .collect();
    let ordered = |v: &[Contact]| {
        v.iter().all(|c| c.low < c.high)
            && v.windows(2)
                .all(|x| (x[0].low, x[0].high) < (x[1].low, x[1].high))
    };
    assert_eq!(good.len(), 3);
    assert!(ordered(&good));
    let mut bad = good;
    bad.reverse();
    assert!(!ordered(&bad));
}
#[test]
fn cold_quota_one_resumes_and_reconciles_once() {
    let mut sim = scene();
    let sensors = sim.edit(|w| {
        let mut ids = Vec::new();
        for x in [0., 0.4, 0.8, 1.2] {
            let e = body(w, x, 0., 0, circle(1.));
            w.insert(e, Collider::sensor(circle(1.)));
            ids.push(e);
        }
        ids
    });
    sim.step(2);
    assert_eq!(sim.world().resource::<TouchingSet>().0.len(), 6);
    sim.edit(|w| {
        begin_cold_rebuild(w);
        let mut t = w.require::<Transform>(sensors[3]).0;
        t.translation.x = 10.;
        w.insert(sensors[3], Transform(t));
    });
    sim.step(1);
    assert_eq!(sim.world().resource::<RebuildState>().pending, 1);
    assert_eq!(sim.world().resource::<TouchingSet>().0.len(), 1);
    sim.edit(|w| {
        let limit = w.resource::<Limits>().max_touching_pairs;
        w.resource_mut::<Limits>().max_touching_pairs = 0;
        let saved = *w.resource::<RebuildState>();
        assert!(matches!(
            step(w),
            Err(StepError::Capacity {
                field: "max_touching_pairs",
                ..
            })
        ));
        assert_eq!(*w.resource::<RebuildState>(), saved);
        w.resource_mut::<Limits>().max_touching_pairs = limit;
    });
    let mut twin = Sim::load::<Scene>(&sim.save()).unwrap();
    for _ in 0..sensors.len() + 2 {
        if sim.world().resource::<RebuildState>().pending == 0 {
            break;
        }
        assert!(sim.world().resource::<PublishedContacts>().0.is_empty());
        sim.step(1);
        twin.step(1);
        assert_eq!(sim.hash(), twin.hash());
    }
    assert_eq!(sim.world().resource::<RebuildState>().pending, 0);
    assert_eq!(sim.world().resource::<PublishedContacts>().0.len(), 3);
    assert!(sim
        .world()
        .resource::<PublishedContacts>()
        .0
        .iter()
        .all(|e| e.phase == Phase::Ended));
    sim.step(1);
    assert!(sim.world().resource::<PublishedContacts>().0.is_empty());
}

#[test]
fn reversed_disjoint_islands_have_identical_continuations() {
    let run = |reverse| {
        let mut sim = scene();
        let mut bodies = sim.edit(|w| {
            floor(w);
            let mut out = Vec::new();
            for i in 0..2 {
                let x = if (i == 0) == reverse { 5. } else { 0. };
                let a = body(w, x, 0.5, 2, block(0.5, 0.5));
                let b = body(w, x, 1.5, 2, block(0.5, 0.5));
                out.push((a, b));
            }
            out
        });
        if reverse {
            bodies.reverse();
        }
        let mut trace = Vec::new();
        for _ in 0..60 {
            sim.step(1);
            for &(a, b) in &bodies {
                let key = ManifoldKey {
                    low: EntityKey::from_entity(a),
                    high: EntityKey::from_entity(b),
                    ..Default::default()
                };
                trace.push((
                    *sim.world().get::<Transform>(b).unwrap(),
                    *sim.world().get::<Velocity2D>(a).unwrap(),
                    *sim.world()
                        .resource::<ManifoldImpulses2D>()
                        .0
                        .get(&key)
                        .unwrap(),
                ));
            }
        }
        trace
    };
    assert_eq!(run(false), run(true));
}

#[test]
fn capsule_with_offset_centre_preserves_com_under_spin() {
    let mut sim = scene();
    let e = sim.edit(|w| {
        no_gravity(w);
        let e = body(
            w,
            0.,
            0.,
            2,
            Shape::Capsule {
                radius: 0.2,
                half_height: 0.5,
            },
        );
        set(
            w,
            e,
            MassProps2D {
                local_centre: [0.3, 0.],
                inv_mass: 1.,
                inv_inertia: 1.,
            },
        );
        set(
            w,
            e,
            Velocity2D {
                angular: 2.,
                ..Default::default()
            },
        );
        e
    });
    sim.step(60);
    let centre = sim
        .world()
        .get::<Transform>(e)
        .unwrap()
        .0
        .transform(Vec3::new(0.3, 0., 0.));
    assert!((centre - Vec3::new(0.3, 0., 0.)).length() < 1e-5);
}

#[test]
fn held_kinematic_target_allows_sleep_until_support_moves() {
    let mut sim = scene();
    let (support, passenger) = sim.edit(|w| {
        let support = body(w, 0., -0.5, MotionKind::KINEMATIC, block(5., 0.5));
        let passenger = body(w, 0., 0.5, MotionKind::DYNAMIC, block(0.5, 0.5));
        (support, passenger)
    });
    for tick in 0..120 {
        sim.edit(|w| {
            let pose = w.require::<Transform>(support).0;
            w.insert(support, KinematicTarget { active: 1, pose });
        });
        sim.step(1);
        if tick >= 60 {
            assert_eq!(
                sim.world().get::<Velocity2D>(passenger).unwrap().flags,
                FLAG_ASLEEP,
                "held target at tick {tick}"
            );
            assert_eq!(
                sim.world().get::<KinematicTarget>(support).unwrap().active,
                0,
                "the accepted step consumes the hold"
            );
        }
    }
    for tick in 0..60 {
        sim.edit(|w| w.insert(support, KinematicTarget::default()));
        sim.step(1);
        assert_eq!(
            sim.world().get::<Velocity2D>(passenger).unwrap().flags,
            FLAG_ASLEEP,
            "inactive target at tick {tick}"
        );
    }
    sim.edit(|w| {
        let mut pose = w.require::<Transform>(support).0;
        pose.translation.x += 0.25;
        w.insert(support, KinematicTarget { active: 1, pose });
    });
    sim.step(1);
    assert_eq!(sim.world().get::<Velocity2D>(passenger).unwrap().flags, 0);
}
