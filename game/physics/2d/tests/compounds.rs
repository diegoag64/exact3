mod common;
use common::*;
use exact_game_core::ForkBudget;

fn make_compound(w: &mut World, omit_child: bool) -> (Entity, [Entity; 2]) {
    no_gravity(w);
    let root = w.spawn(Transform(Pose::IDENTITY));
    set(
        w,
        root,
        RigidBody2D {
            motion_kind: MotionKind::DYNAMIC,
            ..Default::default()
        },
    );
    let parts = [(-1., 0.5), (1., 1.)].map(|(x, half)| {
        w.spawn((
            Transform(Pose {
                translation: Vec3::X * x,
                ..Pose::IDENTITY
            }),
            Collider::new(block(half, 0.5)),
        ))
    });
    w.set_parent(parts[0], Some(root)).unwrap();
    if !omit_child {
        w.set_parent(parts[1], Some(root)).unwrap();
    }
    (root, parts)
}

fn accelerate(w: &mut World, root: Entity, torque: f32) {
    set(
        w,
        root,
        Forces2D {
            force: [3., 0.],
            torque,
        },
    );
}

fn pushed(w: exact_game_core::Read<'_>, root: Entity, ticks: f32) -> bool {
    let row = w.require::<Velocity2D>(root);
    let delta = ticks * w.resource::<PhysicsConfig>().dt;
    (row.linear[0] - delta).abs() < 1e-6 && (row.angular - delta).abs() < 1e-6
}

fn compound_mass(omit_child: bool) -> Result<bool, StepError> {
    let mut sim = scene();
    sim.hold_confirmation();
    let (root, [_, edited]) = sim.edit(|w| {
        let (root, parts) = make_compound(w, omit_child);
        // Unit-density children have mass 3, centre x = 1/3 and polar inertia 11/3.
        accelerate(w, root, 11. / 3.);
        (root, parts)
    });
    sim.edit(step)?;
    if !pushed(sim.world(), root, 1.) {
        return Ok(false);
    }
    let saved = sim.checkpoint();
    sim.edit(|w| {
        let mut pose = w.require::<Transform>(edited).0;
        pose.translation.x = 2.;
        w.insert(edited, Transform(pose));
        // The same mass, now at x = 1 with central inertia 7.
        accelerate(w, root, 7.);
    });
    let mut fork = sim
        .fork(ForkBudget {
            bytes: 1 << 16,
            ticks: 1,
        })
        .unwrap();
    let mut loaded = Sim::load::<Scene>(&sim.save()).unwrap();
    sim.step(1);
    if !pushed(sim.world(), root, 2.) {
        return Ok(false);
    }
    for other in [&mut fork, &mut loaded] {
        other.step(1);
        assert_eq!(other.save(), sim.save());
    }
    sim.restore(&saved).unwrap();
    assert!(pushed(sim.world(), root, 1.));
    sim.edit(|w| assert!(rebuilt_equals(w)));
    Ok(true)
}

#[test]
fn compound_mass_and_child_edit_continue_through_save_fork_and_restore() {
    assert_eq!(compound_mass(false), Ok(true));
}

#[test]
fn seeded_omitted_child_changes_mass_and_inertia() {
    assert_eq!(compound_mass(true), Ok(false));
}

#[test]
fn compound_sweep_reports_child_keys_and_never_hits_a_sibling() {
    let mut sim = scene();
    let (root, children, wall) = sim.edit(|w| {
        no_gravity(w);
        let root = w.spawn(Transform(Pose::IDENTITY));
        set(
            w,
            root,
            RigidBody2D {
                motion_kind: MotionKind::DYNAMIC,
                ccd_mode: CcdMode::SWEPT,
                ..Default::default()
            },
        );
        set(
            w,
            root,
            MassProps2D {
                inv_mass: 1.,
                ..Default::default()
            },
        );
        velocity(w, root, 120., 0.);
        let children = [0., 0.16].map(|y| {
            let e = w.spawn((
                Transform(Pose {
                    translation: Vec3::new(0.6, y, 0.),
                    ..Pose::IDENTITY
                }),
                Collider::new(circle(0.2)),
            ));
            w.set_parent(e, Some(root)).unwrap();
            e
        });
        let wall = body(w, 2.2, 0., MotionKind::STATIC, block(0.01, 1.));
        (root, children, wall)
    });
    sim.step(1);
    let w = sim.world();
    let impacts = w.resource::<Impacts>();
    assert!(!impacts.as_slice().is_empty());
    assert!(impacts.as_slice().iter().all(|impact| {
        [impact.low.to_entity(), impact.high.to_entity()]
            .into_iter()
            .any(|id| id == wall)
            && [impact.low.to_entity(), impact.high.to_entity()]
                .into_iter()
                .any(|id| children.contains(&id))
    }));
    assert!(w.require::<Transform>(root).0.translation.x < 1.4);
    assert!(w.resource::<TouchingSet>().0.iter().all(|(pair, _)| {
        !(children.contains(&pair.low.to_entity()) && children.contains(&pair.high.to_entity()))
    }));
}

/// A compound child moves with its root alone: an active target on the child
/// is refused by name, before any row is read; an inactive one is not.
#[test]
fn a_child_motion_command_is_refused() {
    for active in [0, 1] {
        let mut sim = scene();
        let child = sim.edit(|w| make_compound(w, false).1[0]);
        sim.edit(step).unwrap();
        let before = sim.save();
        let result = sim.edit(|w| {
            let pose = w.require::<Transform>(child).0;
            w.insert(child, KinematicTarget { active, pose });
            step(w).map(drop)
        });
        match active {
            0 => assert_eq!(result, Ok(())),
            _ => {
                assert_eq!(result, Err(StepError::Invalid("compound child motion")));
                assert_ne!(sim.save(), before, "the refused edit stays in the world");
            }
        }
    }
}
