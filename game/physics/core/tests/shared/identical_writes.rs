//! An edit that changes no saved bit wakes nothing and owes nothing; one that
//! changes any bit behaves as an edit does (LLP 1188 D3, Wake matrix).
use super::physics::*;
use super::{Gravity, Joint, JointImpulse, Mass, RigidBody, Tier, Velocity};
use exact_game_collide::{Collider, Shape};
use exact_game_core::{Entity, Game, Identity, Input, Sim, Transform, World};
use exact_game_math::{Pose, Quat, Vec3};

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
                max_bodies: 16,
                max_colliders: 16,
                max_entity_slots: 64,
                max_map_row_slots: 64,
                max_active_pairs: 64,
                max_manifolds: 64,
                max_touching_pairs: 64,
                max_joints: 4,
                max_constraint_rows: 256,
                max_scratch_bytes: 1 << 20,
                ..Limits::default()
            }),
        );
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

struct Bodies {
    floor: Entity,
    platform: Entity,
    balls: [Entity; 3],
    joint: Entity,
}

fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.),
        ..Pose::IDENTITY
    }
}

/// A floor with two balls joined at rest on it, and a ball at rest on a
/// kinematic platform; every dynamic body asleep.
fn settled() -> (Sim, Bodies) {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let bodies = sim.edit(|w| {
        let boxed = |x, y| {
            BodyShape::new(Shape::Box {
                half: Vec3::new(x, y, 1.),
            })
        };
        let ball = BodyShape::new(Shape::Sphere { radius: 0.5 });
        let floor = BodyDef::new(Motion::Static, at(0., -0.5));
        let floor = spawn_body(w, floor, &[boxed(20., 0.5)]).unwrap();
        let platform = BodyDef::new(Motion::Kinematic, at(10., 0.5));
        let platform = spawn_body(w, platform, &[boxed(1., 0.5)]).unwrap();
        let balls = [(0., 0.5), (3., 0.5), (10., 1.5)]
            .map(|(x, y)| spawn_body(w, BodyDef::new(Motion::Dynamic, at(x, y)), &[ball]).unwrap());
        let joint = w.spawn(());
        let row = Joint {
            endpoints: [balls[0], balls[1]].map(EntityKey::from_entity),
            rest_length: 3.,
            ..Default::default()
        };
        set(w, joint, row);
        Bodies {
            floor,
            platform,
            balls,
            joint,
        }
    });
    sim.step(120);
    for ball in bodies.balls {
        assert_eq!(sim.world().require::<Velocity>(ball).flags, FLAG_ASLEEP);
    }
    (sim, bodies)
}

type Edit = (&'static str, fn(&mut World, &Bodies));

fn part(w: &World, root: Entity) -> Entity {
    body_parts(w, root).next().unwrap()
}

fn roots(b: &Bodies) -> [Entity; 5] {
    [b.floor, b.platform, b.balls[0], b.balls[1], b.balls[2]]
}

/// Every edit kind of the wake matrix, each writing what the row holds.
const IDENTICAL: &[Edit] = &[
    ("pose", |w, b| {
        for e in roots(b) {
            let pose = *w.require::<Transform>(e);
            w.insert(e, pose);
        }
    }),
    ("velocity", |w, b| {
        for e in roots(b) {
            let row = *w.require::<Velocity>(e);
            set(w, e, row);
        }
    }),
    ("motion row", |w, b| {
        for e in roots(b) {
            let row = *w.require::<RigidBody>(e);
            set(w, e, row);
        }
    }),
    ("mass", |w, b| {
        for e in roots(b) {
            let row = *w.require::<Mass>(e);
            set(w, e, row);
        }
    }),
    ("collider", |w, b| {
        for e in roots(b) {
            let part = part(w, e);
            let row = *w.require::<Collider>(part);
            w.insert(part, row);
        }
    }),
    ("material", |w, b| {
        for e in roots(b) {
            let part = part(w, e);
            let row = *w.require::<Material>(part);
            w.insert(part, row);
        }
    }),
    ("part pose", |w, b| {
        for e in roots(b) {
            let part = part(w, e);
            let row = *w.require::<Transform>(part);
            w.insert(part, row);
        }
    }),
    ("parent link", |w, b| {
        for e in roots(b) {
            let part = part(w, e);
            w.set_parent(part, Some(e)).unwrap();
        }
    }),
    ("joint", |w, b| {
        let row = *w.require::<Joint>(b.joint);
        set(w, b.joint, row);
    }),
    ("kinematic hold", |w, b| {
        let pose = w.require::<Transform>(b.platform).0;
        move_kinematic(w, b.platform, KinematicMotion::Pose(pose)).unwrap();
    }),
    ("typed motion", |w, b| {
        for e in roots(b) {
            let kind = match w.require::<RigidBody>(e).motion_kind {
                MotionKind::STATIC => Motion::Static,
                MotionKind::KINEMATIC => Motion::Kinematic,
                _ => Motion::Dynamic,
            };
            set_motion(w, e, kind).unwrap();
        }
    }),
    ("typed shape", |w, b| {
        let ball = BodyShape::new(Shape::Sphere { radius: 0.5 });
        replace_shape(w, b.balls[0], 0, ball, BodyMass::Density(1.)).unwrap();
    }),
    ("zero load", |w, b| {
        apply_force(w, b.balls[0], Default::default(), None).unwrap();
        apply_impulse(w, b.balls[1], Default::default(), None).unwrap();
    }),
    ("settings", |w, _| {
        let (config, limits) = (*w.resource::<PhysicsConfig>(), *w.resource::<Limits>());
        let gravity = *w.resource::<Gravity>();
        w.insert_resource(config);
        w.insert_resource(limits);
        w.insert_resource(gravity);
    }),
];

/// The same kinds, each changing one bit a step reads.
const CHANGING: &[Edit] = &[
    ("pose", |w, b| {
        let mut pose = *w.require::<Transform>(b.balls[0]);
        pose.0.translation.x += 1e-3;
        w.insert(b.balls[0], pose);
    }),
    ("velocity", |w, b| {
        let mut row = *w.require::<Velocity>(b.balls[2]);
        row.linear[0] = 0.25;
        set(w, b.balls[2], row);
    }),
    ("material", |w, b| {
        let part = part(w, b.balls[0]);
        let mut row = *w.require::<Material>(part);
        row.friction = 0.25;
        w.insert(part, row);
    }),
    ("joint", |w, b| {
        let mut row = *w.require::<Joint>(b.joint);
        row.rest_length = 3.25;
        set(w, b.joint, row);
    }),
    ("kinematic move", |w, b| {
        let mut pose = w.require::<Transform>(b.platform).0;
        pose.translation.y += 0.01;
        move_kinematic(w, b.platform, KinematicMotion::Pose(pose)).unwrap();
    }),
    ("gravity", |w, _| {
        let mut gravity = *w.resource::<Gravity>();
        gravity.acceleration[1] = -9.5;
        w.insert_resource(gravity);
    }),
];

fn awake(sim: &Sim, b: &Bodies) -> usize {
    let w = sim.world();
    b.balls
        .iter()
        .filter(|&&e| w.require::<Velocity>(e).flags & FLAG_ASLEEP == 0)
        .count()
}

/// Applies an edit to the settled world, loaded from its save, and steps
/// once; returns how many balls are awake, the step's active bodies and
/// whether a save made after the edit continues as the world that kept
/// running.
fn run(
    (settled, bodies): (&[u8], &Bodies),
    edit: fn(&mut World, &Bodies),
    seed: Option<bool>,
) -> (usize, u64, bool) {
    let mut sim = Sim::load::<Scene>(settled).unwrap();
    sim.edit(|w| w.capability_mut::<Tier>().state.0.unchanged_seed = seed);
    sim.edit(|w| edit(w, bodies));
    let mut loaded = Sim::load::<Scene>(&sim.save()).unwrap();
    sim.step(1);
    let report = tool_report(&mut sim).report;
    let woke = awake(&sim, bodies);
    sim.step(10);
    loaded.step(11);
    (woke, report.active_bodies, sim.save() == loaded.save())
}

/// The identical edits that woke a ball or stepped an active body.
fn woken(seed: Option<bool>) -> Vec<String> {
    let (sim, bodies) = settled();
    let settled = sim.save();
    let mut woke = Vec::new();
    for &(name, edit) in IDENTICAL {
        let (balls, active, same) = run((&settled, &bodies), edit, seed);
        assert!(same, "{name}: a save after the edit continues differently");
        if balls != 0 || active != 0 {
            woke.push(format!("{name}: {balls} balls awake, {active} active"));
        }
    }
    woke
}

/// The changing edits that left every ball asleep.
fn slept(seed: Option<bool>) -> Vec<&'static str> {
    let (sim, bodies) = settled();
    let settled = sim.save();
    let mut slept = Vec::new();
    for &(name, edit) in CHANGING {
        let (balls, _, same) = run((&settled, &bodies), edit, seed);
        assert!(same, "{name}: a save after the edit continues differently");
        if balls == 0 {
            slept.push(name);
        }
    }
    slept
}

#[test]
fn an_edit_that_changes_no_bit_wakes_nothing() {
    let woke = woken(None);
    assert!(woke.is_empty(), "identical writes woke bodies: {woke:#?}");
}

#[test]
fn an_edit_that_changes_a_bit_wakes_as_before() {
    let slept = slept(None);
    assert!(slept.is_empty(), "changing writes woke nothing: {slept:?}");
}

/// Seeds: a comparison that finds every marked row changed wakes on the
/// identical writes that mark (all but the typed calls, which write nothing
/// unchanged), and one that finds every row unchanged leaves the changing
/// row writes asleep (all but the target and the settings, which a row
/// comparison does not decide).
#[test]
fn the_row_comparison_seeds_are_refused() {
    let woke = woken(Some(false));
    assert_eq!(woke.len(), 8, "{woke:#?}");
    assert_eq!(
        slept(Some(true)),
        ["pose", "velocity", "material", "joint"],
        "a comparison that keeps nothing"
    );
}

/// A ball hanging from a static anchor by a joint, settled, with the joint's
/// warm impulse carrying its weight.
fn hanging() -> (Sim, Entity) {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let joint = sim.edit(|w| {
        let ball = BodyShape::new(Shape::Sphere { radius: 0.5 });
        let anchor = spawn_body(w, BodyDef::new(Motion::Static, at(0., 3.)), &[ball]).unwrap();
        let hung = spawn_body(w, BodyDef::new(Motion::Dynamic, at(0., 1.)), &[ball]).unwrap();
        let joint = w.spawn(());
        let row = Joint {
            endpoints: [anchor, hung].map(EntityKey::from_entity),
            rest_length: 2.,
            ..Default::default()
        };
        set(w, joint, row);
        joint
    });
    sim.step(30);
    (sim, joint)
}

/// A joint row changed and restored before the step keeps its warm impulse:
/// the save is the unedited world's and so is every step after it. A row
/// changed at one boundary and kept starts the next step without it.
#[test]
fn a_joint_changed_and_restored_keeps_its_warm_impulse() {
    let (mut sim, joint) = hanging();
    let impulse = sim.world().require::<JointImpulse>(joint).impulse;
    assert!(impulse != 0., "the hanging joint carries its weight");
    let mut control = Sim::load::<Scene>(&sim.save()).unwrap();
    sim.edit(|w| {
        let row = *w.require::<Joint>(joint);
        let mut longer = row;
        longer.rest_length = 2.25;
        set(w, joint, longer);
        set(w, joint, row);
    });
    assert!(sim.save() == control.save(), "the restored joint's save");
    sim.step(5);
    control.step(5);
    assert!(sim.save() == control.save(), "the restored joint's steps");
    // A changed row starts the step without its impulse, live and loaded.
    sim.edit(|w| {
        let mut row = *w.require::<Joint>(joint);
        row.rest_length = 2.25;
        set(w, joint, row);
    });
    let mut loaded = Sim::load::<Scene>(&sim.save()).unwrap();
    sim.step(1);
    loaded.step(1);
    control.step(1);
    assert!(sim.save() == loaded.save(), "a changed joint after a load");
    assert_ne!(
        sim.world().require::<JointImpulse>(joint).impulse,
        control.world().require::<JointImpulse>(joint).impulse
    );
}

/// Two hierarchies an identical pose write leaves asleep: a static floor
/// stored with a negative-sign quaternion, and a ball whose collider hangs
/// from an entity with a pose and nothing else. Each write's save continues
/// as the world that kept running.
#[test]
fn identical_pose_writes_on_either_hierarchy_wake_nothing() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let (floor, ball, between) = sim.edit(|w| {
        let mut pose = at(0., -0.5);
        pose.rotation = Quat {
            x: 0.,
            y: 0.,
            z: 0.,
            w: -1.,
        };
        let slab = BodyShape::new(Shape::Box {
            half: Vec3::new(20., 0.5, 1.),
        });
        let floor = spawn_body(w, BodyDef::new(Motion::Static, at(0., -0.5)), &[slab]).unwrap();
        w.insert(floor, Transform(pose));
        let shape = BodyShape::new(Shape::Sphere { radius: 0.5 });
        let ball = spawn_body(w, BodyDef::new(Motion::Dynamic, at(0., 0.5)), &[shape]).unwrap();
        let collider = part(w, ball);
        let between = w.spawn((Transform(Pose::IDENTITY),));
        w.set_parent(between, Some(ball)).unwrap();
        w.set_parent(collider, Some(between)).unwrap();
        (floor, ball, between)
    });
    sim.step(120);
    let asleep = |sim: &Sim| sim.world().require::<Velocity>(ball).flags == FLAG_ASLEEP;
    assert!(asleep(&sim), "the ball settles");
    assert!(sim.world().require::<Transform>(floor).0.rotation.w < 0.);
    let settled = sim.save();
    let mut woke = Vec::new();
    for (name, e) in [
        ("negative-sign floor", floor),
        ("pose-only parent", between),
    ] {
        let mut sim = Sim::load::<Scene>(&settled).unwrap();
        sim.edit(|w| {
            let row = *w.require::<Transform>(e);
            w.insert(e, row);
        });
        let mut loaded = Sim::load::<Scene>(&sim.save()).unwrap();
        sim.step(1);
        if !asleep(&sim) {
            woke.push(name);
        }
        sim.step(10);
        loaded.step(11);
        assert!(sim.save() == loaded.save(), "{name}: the save continues");
    }
    assert!(
        woke.is_empty(),
        "identical pose writes woke the ball: {woke:?}"
    );
}

/// A refused step changes no wake obligation: identical pose writes on a
/// sleeping pile owe nothing, a step refused for capacity leaves the save as
/// it was, and the amended step continues as a world that was never refused,
/// the pile asleep.
#[test]
fn a_refused_step_leaves_the_wake_obligation_as_it_was() {
    let (sim, bodies) = settled();
    let settled = sim.save();
    let prepare = || {
        let mut sim = Sim::load::<Scene>(&settled).unwrap();
        sim.edit(|w| {
            for e in roots(&bodies) {
                let pose = *w.require::<Transform>(e);
                w.insert(e, pose);
            }
        });
        sim.edit(|w| w.resource_mut::<Limits>().max_bodies = 1);
        sim
    };
    let (mut refused, mut clean) = (prepare(), prepare());
    let outcome = refused.edit(step);
    assert!(
        matches!(
            outcome,
            Err(StepError::Capacity {
                field: "max_bodies",
                ..
            })
        ),
        "{outcome:?}"
    );
    assert!(
        refused.save() == clean.save(),
        "the refusal changed the save"
    );
    for sim in [&mut refused, &mut clean] {
        sim.edit(|w| w.resource_mut::<Limits>().max_bodies = 16);
        sim.step(1);
    }
    assert_eq!(
        awake(&refused, &bodies),
        0,
        "the amended step woke the pile"
    );
    assert!(
        refused.save() == clean.save(),
        "the amended step continues differently"
    );
}

/// A pose changed at one boundary and restored before the next step: the
/// boundary between owes the body, and a save there holds that owed id and
/// the changed pose, not the pose the last step accepted. A world loaded
/// from it cannot tell the restore from a new write, so the restore wakes
/// the body in both, and both continue alike (LLP 1188 D3).
#[test]
fn a_pose_restored_across_a_boundary_wakes_as_its_save_does() {
    let (sim, bodies) = settled();
    let settled = sim.save();
    let ball = bodies.balls[0];
    let mut live = Sim::load::<Scene>(&settled).unwrap();
    let pose = *live.world().require::<Transform>(ball);
    live.edit(|w| {
        let mut moved = pose;
        moved.0.translation.x += 1e-3;
        w.insert(ball, moved);
    });
    let mut loaded = Sim::load::<Scene>(&live.save()).unwrap();
    for sim in [&mut live, &mut loaded] {
        sim.edit(|w| w.insert(ball, pose));
        sim.step(1);
    }
    let woke = [awake(&live, &bodies), awake(&loaded, &bodies)];
    assert!(woke[0] > 0, "the owed body wakes");
    assert_eq!(woke[0], woke[1], "live and loaded wake alike");
    live.step(10);
    loaded.step(10);
    assert!(
        live.save() == loaded.save(),
        "live and loaded continue alike"
    );
}
