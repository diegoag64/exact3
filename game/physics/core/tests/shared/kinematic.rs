use super::{physics::*, Vector, TURN_TOO_FAST, TURN_ZERO};
use exact_game_core::{Game, Identity, Input, Sim, Transform, World};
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
                max_bodies: 96,
                max_colliders: 96,
                max_entity_slots: 256,
                max_active_pairs: 96,
                max_manifolds: 96,
                max_touching_pairs: 96,
                max_map_row_slots: 96,
                max_constraint_rows: 384,
                max_impacts: 32,
                max_scratch_bytes: 1 << 20,
                ..Limits::default()
            }),
        );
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

#[test]
fn one_prescription_carries_and_reports_a_rider_after_load() {
    let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
    sim.hold_confirmation();
    let (platform, rider) = sim.edit(|w| {
        let platform = spawn_body(
            w,
            BodyDef::new(Motion::Kinematic, at(0., 0.)),
            &[BodyShape::new(Shape::Box {
                half: Vec3::new(1.5, 0.25, 1.),
            })],
        )
        .unwrap();
        let rider = spawn_body(
            w,
            BodyDef::new(Motion::Dynamic, at(0., 0.5)),
            &[BodyShape::new(Shape::Box {
                half: Vec3::splat(0.25),
            })],
        )
        .unwrap();
        (platform, rider)
    });
    sim.step(48);
    sim.edit(|w| {
        let now = w.require::<Transform>(platform).0;
        move_kinematic(w, platform, KinematicMotion::Pose(at(0.0125, 0.))).unwrap();
        assert_eq!(w.require::<Transform>(platform).0, now);
        w.resource_mut::<PhysicsConfig>().slop = -1.;
    });
    let before = sim.save();
    let err = sim.edit(|w| step_with_pushes(w, &[platform]).unwrap_err());
    assert_eq!(err, StepError::Invalid("slop"));
    assert_eq!(sim.save(), before);
    sim.edit(|w| w.resource_mut::<PhysicsConfig>().slop = PhysicsConfig::default().slop);
    let mut load = Sim::load::<Scene>(&sim.save()).unwrap();
    for t in 1..=12 {
        let run = |sim: &mut Sim| {
            sim.edit(|w| {
                if t > 1 {
                    move_kinematic(
                        w,
                        platform,
                        KinematicMotion::Velocity {
                            linear: Vector::X * 0.75,
                            angular: TURN_ZERO,
                        },
                    )
                    .unwrap();
                }
                step_with_pushes(w, &[platform]).unwrap().1
            })
        };
        let pushed = run(&mut sim);
        assert_eq!(pushed, run(&mut load));
        assert_eq!(
            pushed,
            [KinematicPush {
                mover: EntityKey::from_entity(platform),
                body: EntityKey::from_entity(rider),
            }]
        );
        assert_eq!(sim.save(), load.save());
    }
    assert!(sim.world().require::<Transform>(rider).0.translation.x > 0.03);
    let before = sim.save();
    sim.edit(|w| {
        assert_eq!(
            move_kinematic(w, rider, KinematicMotion::Pose(at(2., 0.))),
            Err(StepError::Invalid("kinematic root"))
        );
    });
    assert_eq!(sim.save(), before);
}

#[cfg(debug_assertions)]
#[test]
fn one_pose_command_writes_one_row_at_both_sizes() {
    for size in [8, 64] {
        let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
        let roots = sim.edit(|w| {
            (0..size)
                .map(|i| {
                    spawn_body(
                        w,
                        BodyDef::new(Motion::Kinematic, at(4. * i as f32, 0.)),
                        &[BodyShape::new(Shape::Sphere { radius: 0.5 })],
                    )
                    .unwrap()
                })
                .collect::<Vec<_>>()
        });
        sim.step(1);
        let original = sim.world().require::<Transform>(roots[0]).0;
        sim.reset_counters();
        let start = std::time::Instant::now();
        sim.edit(|w| move_kinematic(w, roots[0], KinematicMotion::Pose(at(1., 0.))).unwrap());
        let count = sim.counters().rows_written();
        assert_eq!(count, 1);
        println!(
            "pose on one of {size} bodies: {count} row, {} ns",
            start.elapsed().as_nanos()
        );
        sim.reset_counters();
        sim.edit(|w| {
            for (i, root) in roots.iter().copied().enumerate() {
                move_kinematic(w, root, KinematicMotion::Pose(at(4. * i as f32, 1.))).unwrap();
            }
        });
        assert!(
            sim.counters().rows_written() > 1,
            "the excess-write seed passed"
        );
        sim.edit(|w| move_kinematic(w, roots[0], KinematicMotion::Pose(original)).unwrap());
        sim.step(1);
        assert_eq!(sim.world().require::<Transform>(roots[0]).0, original);
    }
}

#[test]
fn the_first_velocity_sweeps_from_the_accepted_pose() {
    let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
    let (wall, ball) = sim.edit(|w| {
        let mut wall = BodyDef::new(Motion::Kinematic, at(0., 0.));
        wall.swept = true;
        wall.linear_velocity = Vector::X * 240.;
        let wall = spawn_body(
            w,
            wall,
            &[BodyShape::new(Shape::Box {
                half: Vec3::new(0.03, 0.5, 0.5),
            })],
        )
        .unwrap();
        let mut ball = BodyDef::new(Motion::Dynamic, at(2., 0.));
        ball.gravity_scale = 0.;
        let ball = spawn_body(w, ball, &[BodyShape::new(Shape::Sphere { radius: 0.07 })]).unwrap();
        (wall, ball)
    });
    let mut load = Sim::load::<Scene>(&sim.save()).unwrap();
    let run = |sim: &mut Sim| sim.edit(|w| step_with_pushes(w, &[wall]).unwrap().1);
    let pushed = run(&mut sim);
    assert_eq!(pushed, run(&mut load));
    assert_eq!(
        pushed,
        [KinematicPush {
            mover: EntityKey::from_entity(wall),
            body: EntityKey::from_entity(ball),
        }]
    );
    assert!(!sim.world().resource::<Impacts>().as_slice().is_empty());
    assert_eq!(sim.save(), load.save());
    let point = sim.world().require::<Transform>(ball).0.translation;
    let filter = QueryFilter {
        except: Some(EntityKey::from_entity(wall)),
        ..QueryFilter::ALL
    };
    let read =
        |sim: &mut Sim| sim.edit(|w| query(w, Query::OverlapPoint(point), filter, 1).unwrap());
    let after = sim.save();
    let mut rebuilt = Sim::load::<Scene>(&after).unwrap();
    let answers = read(&mut sim);
    assert_eq!(answers[0].body.to_entity(), ball);
    assert_eq!(answers, read(&mut rebuilt));
    assert_eq!(sim.save(), after);
}

/// A watched swept wall that strikes a ball outside the slop pushes it with
/// no contact row; a step that publishes no impacts still reports the push.
#[test]
fn a_swept_push_is_reported_when_no_impact_is_published() {
    let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
    let (wall, ball) = sim.edit(|w| {
        w.resource_mut::<Limits>().max_impacts = 0;
        let mut wall = BodyDef::new(Motion::Kinematic, at(0., 0.));
        wall.swept = true;
        wall.linear_velocity = Vector::X * 240.;
        let wall = spawn_body(
            w,
            wall,
            &[BodyShape::new(Shape::Box {
                half: Vec3::new(0.03, 0.5, 0.5),
            })],
        )
        .unwrap();
        let mut ball = BodyDef::new(Motion::Dynamic, at(2., 0.));
        ball.gravity_scale = 0.;
        let ball = spawn_body(w, ball, &[BodyShape::new(Shape::Sphere { radius: 0.07 })]).unwrap();
        (wall, ball)
    });
    let pushed = sim.edit(|w| step_with_pushes(w, &[wall]).unwrap().1);
    assert!(sim.world().resource::<Impacts>().as_slice().is_empty());
    assert!(tool_report(&mut sim).impacts_over_capacity > 0);
    assert_eq!(
        pushed,
        [KinematicPush {
            mover: EntityKey::from_entity(wall),
            body: EntityKey::from_entity(ball),
        }]
    );
}

#[test]
fn angular_velocity_refuses_an_ambiguous_turn_without_consuming_the_pending_move() {
    let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
    let root = sim.edit(|w| {
        let root = spawn_body(
            w,
            BodyDef::new(Motion::Kinematic, at(0., 0.)),
            &[BodyShape::new(Shape::Sphere { radius: 0.5 })],
        )
        .unwrap();
        move_kinematic(w, root, KinematicMotion::Pose(at(1., 0.))).unwrap();
        root
    });
    let before = sim.save();
    sim.edit(|w| {
        let error = move_kinematic(
            w,
            root,
            KinematicMotion::Velocity {
                linear: Vector::ZERO,
                angular: TURN_TOO_FAST,
            },
        );
        assert_eq!(
            error,
            Err(StepError::Invalid(
                "kinematic velocity turns at least half a turn"
            ))
        );
    });
    assert_eq!(sim.save(), before);
    sim.step(1);
    assert_eq!(sim.world().require::<Transform>(root).0, at(1., 0.));
}

/// A push that brings a gravity-free body to the mover's speed in the first
/// substep needs no impulse in the later ones; the report still names it.
#[test]
fn a_push_completed_in_the_first_substep_is_reported() {
    let mut sim = Sim::new::<Scene>((), 9, Identity::default()).unwrap();
    let (mover, ball) = sim.edit(|w| {
        let mut gravity = *w.resource::<PhysicsConfig>();
        gravity.substeps = 4;
        w.insert_resource(gravity);
        let half = Vec3::new(0.5, 2., 0.5);
        let mover = spawn_body(
            w,
            BodyDef::new(Motion::Kinematic, at(0., 0.)),
            &[BodyShape::new(Shape::Box { half })],
        )
        .unwrap();
        let mut def = BodyDef::new(Motion::Dynamic, at(1.0, 0.));
        def.gravity_scale = 0.;
        let ball = spawn_body(w, def, &[BodyShape::new(Shape::Sphere { radius: 0.5 })]).unwrap();
        (mover, ball)
    });
    sim.step(1);
    let mut reported = 0;
    let mut moved_without_report = 0;
    for _ in 0..6 {
        sim.edit(|w| {
            let next = KinematicMotion::Pose(at(
                w.get::<Transform>(mover).unwrap().0.translation.x + 0.05,
                0.,
            ));
            move_kinematic(w, mover, next).unwrap();
            let before = w.get::<Transform>(ball).unwrap().0.translation.x;
            let (_, pushes) = step_with_pushes(w, &[mover]).unwrap();
            let after = w.get::<Transform>(ball).unwrap().0.translation.x;
            let named = pushes.iter().any(|p| p.body.to_entity() == ball);
            reported += usize::from(named);
            // A tick that first carries the ball names it.
            if after > before + 0.02 && !named && reported == 0 {
                moved_without_report += 1;
            }
        });
    }
    assert!(reported > 0, "the pushed ball is reported");
    assert_eq!(moved_without_report, 0, "a carried ball went unreported");
}
