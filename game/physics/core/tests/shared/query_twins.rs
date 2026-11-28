//! A world that asks and a twin that does not. Both run the same public
//! operations from the same seed; the asking world also places queries. After
//! every scope and every step the two must agree on the saved bytes, the step
//! result and report, and the derived state the step reads; and an answer at
//! a boundary must equal the same query on a fork and on a world loaded from
//! that boundary's save.
use super::*;
use crate::query_test_shapes as shim;
use exact_game_core::{ForkBudget, Game, Identity, Input, Sim};
use std::panic::{catch_unwind, AssertUnwindSafe};

struct Twin;
impl Game for Twin {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(
            w,
            Some(Limits {
                max_bodies: 64,
                max_colliders: 64,
                max_entity_slots: 160,
                max_active_pairs: 256,
                max_manifolds: 256,
                max_touching_pairs: 256,
                max_map_row_slots: 256,
                max_constraint_rows: 512,
                max_scratch_bytes: 1 << 20,
                ..Limits::default()
            }),
        );
        shim::install_shapes(w);
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

const SOURCES: [ShapeSource; 5] = [
    ShapeSource::Primitive(Shape::Sphere { radius: 0.5 }),
    ShapeSource::Primitive(Shape::Capsule {
        radius: 0.25,
        half_height: 0.5,
    }),
    ShapeSource::Primitive(Shape::Box {
        half: Vec3::new(0.5, 0.25, 0.5),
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

/// One public operation inside an edit scope.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    Spawn {
        shape: u8,
        motion: u8,
        x: i8,
        y: i8,
    },
    Candidate {
        source: ShapeSource,
        x: i8,
    },
    Replace {
        slot: u8,
        shape: u8,
    },
    Motion {
        slot: u8,
        motion: u8,
    },
    Remove {
        slot: u8,
    },
    Impulse {
        slot: u8,
    },
    Force {
        slot: u8,
    },
    Torque {
        slot: u8,
    },
    Prescribe {
        slot: u8,
        dx: i8,
    },
    RawTarget {
        slot: u8,
        dx: i8,
    },
    RawVelocity {
        slot: u8,
        vx: i8,
    },
    /// A raw linear velocity of 2^127 along X.
    Enormous {
        slot: u8,
    },
    Joint {
        a: u8,
        b: u8,
    },
    JointEnd {
        b: u8,
    },
    Table {
        other: bool,
    },
    Material {
        slot: u8,
    },
    Slop {
        invalid: bool,
    },
    Gravity {
        y: i8,
    },
    Config {
        dt: f32,
    },
    Cold,
    Ask {
        kind: u8,
        x: i8,
    },
}

/// One stage of a sequence.
#[derive(Clone, Debug)]
pub(crate) enum Stage {
    Scope(Vec<Op>),
    Step(u8),
    /// A step watched for the pushes of every kinematic body.
    Watched,
    Load,
    Fork,
    Rewind,
}

struct Run {
    sim: Sim,
    bodies: Vec<Entity>,
    joint: Option<Entity>,
}

fn pose(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.),
        ..Pose::IDENTITY
    }
}

fn request(kind: u8, x: f32) -> Query {
    let at = Vec3::new(x, 0.25, 0.);
    match kind % 6 {
        0 => Query::Ray {
            origin: Vec3::new(x - 6., 0.25, 0.),
            direction: Vec3::X,
            max_distance: 12.,
        },
        1 => Query::Sweep {
            shape: SOURCES[0],
            pose: pose(x - 6., 0.25),
            delta: Vec3::X * 12.,
        },
        2 => Query::OverlapPoint(at),
        3 => Query::OverlapShape {
            shape: SOURCES[2],
            pose: pose(x, 0.25),
        },
        4 => Query::OverlapRegion {
            min: at - Vec3::splat(2.),
            max: at + Vec3::splat(2.),
        },
        _ => Query::Nearest {
            point: at,
            max_distance: 8.,
        },
    }
}

/// Kinds 0 to 5 ask at `x`; 6 and 7 ask a point and a nearest query at the
/// accepted position of the first rigid root, wherever it has gone.
fn ask(w: &World, kind: u8, x: i8) -> String {
    let request = match kind {
        6 | 7 => {
            let mut first: Option<Entity> = None;
            w.query::<&crate::authored::Rigid>()
                .for_each_entity(|e, _| {
                    first = first.filter(|f| f.index < e.index).or(Some(e));
                });
            let at = first.and_then(|e| w.get::<Transform>(e).map(|t| t.0.translation));
            let Some(at) = at else {
                return String::new();
            };
            if kind == 6 {
                Query::OverlapPoint(at)
            } else {
                Query::Nearest {
                    point: at,
                    max_distance: 1.,
                }
            }
        }
        _ => request(kind, f32::from(x)),
    };
    format!("{:?}", query(w, request, QueryFilter::ALL, 8))
}

impl Run {
    fn new(seed: u64) -> Self {
        let sim = Sim::new::<Twin>((), seed, Identity::default()).unwrap();
        Self {
            sim,
            bodies: Vec::new(),
            joint: None,
        }
    }
}

/// Applies one operation; returns a query's answer or a call's result.
fn apply(bodies: &mut Vec<Entity>, joint: &mut Option<Entity>, w: &mut World, op: Op) -> String {
    {
        let list = bodies.clone();
        let body = |slot: u8| (!list.is_empty()).then(|| list[slot as usize % list.len()]);
        match op {
            Op::Spawn {
                shape,
                motion,
                x,
                y,
            } => {
                let motion =
                    [Motion::Static, Motion::Kinematic, Motion::Dynamic][motion as usize % 3];
                let source = SOURCES[shape as usize % 5];
                let motion = match source {
                    ShapeSource::Sealed(r) if r.table_kind == 2 => Motion::Static,
                    _ => motion,
                };
                let def = BodyDef::new(motion, pose(f32::from(x), f32::from(y) * 0.5));
                match spawn_body(w, def, &[BodyShape::new(source)]) {
                    Ok(e) => {
                        bodies.push(e);
                        "spawned".into()
                    }
                    Err(e) => format!("{e:?}"),
                }
            }
            Op::Candidate { source, x } => {
                let def = BodyDef::new(Motion::Static, pose(f32::from(x), 0.));
                match spawn_body(w, def, &[BodyShape::new(source)]) {
                    Ok(e) => {
                        bodies.push(e);
                        "spawned".into()
                    }
                    Err(e) => format!("{e:?}"),
                }
            }
            Op::Replace { slot, shape } => body(slot).map_or(String::new(), |e| {
                let source = SOURCES[shape as usize % 4];
                let policy = BodyMass::Density(1.);
                format!(
                    "{:?}",
                    replace_shape(w, e, 0, BodyShape::new(source), policy)
                )
            }),
            Op::Motion { slot, motion } => body(slot).map_or(String::new(), |e| {
                let motion =
                    [Motion::Static, Motion::Kinematic, Motion::Dynamic][motion as usize % 3];
                format!("{:?}", set_motion(w, e, motion))
            }),
            Op::Remove { slot } => body(slot).map_or(String::new(), |e| {
                let result = remove_body(w, e);
                if result.is_ok() {
                    bodies.retain(|&b| b != e);
                }
                format!("{result:?}")
            }),
            Op::Impulse { slot } => body(slot).map_or(String::new(), |e| {
                format!("{:?}", apply_impulse(w, e, shim::lin(1., 0.5), None))
            }),
            Op::Force { slot } => body(slot).map_or(String::new(), |e| {
                format!(
                    "{:?}",
                    apply_force(w, e, shim::lin(0., 3.), Some(shim::lin(0.25, 0.)))
                )
            }),
            Op::Torque { slot } => body(slot).map_or(String::new(), |e| {
                format!("{:?}", apply_torque(w, e, shim::spin(0.5)))
            }),
            Op::Prescribe { slot, dx } => body(slot).map_or(String::new(), |e| {
                let Some(at) = w.get::<Transform>(e).map(|t| t.0) else {
                    return String::new();
                };
                let next = Pose {
                    translation: at.translation + Vec3::X * f32::from(dx) * 0.125,
                    ..at
                };
                format!("{:?}", move_kinematic(w, e, KinematicMotion::Pose(next)))
            }),
            Op::RawTarget { slot, dx } => body(slot).map_or(String::new(), |e| {
                let Some(at) = w.get::<Transform>(e).map(|t| t.0) else {
                    return String::new();
                };
                let target = KinematicTarget {
                    pose: Pose {
                        translation: at.translation + Vec3::X * f32::from(dx) * 0.125,
                        ..at
                    },
                    active: 1,
                };
                w.insert(e, target);
                "raw target".into()
            }),
            Op::Enormous { slot } => body(slot).map_or(String::new(), |e| {
                shim::spin_velocity(w, e, [2f32.powi(127), 0., 0.]);
                "enormous velocity".into()
            }),
            Op::RawVelocity { slot, vx } => body(slot).map_or(String::new(), |e| {
                shim::spin_velocity(w, e, [f32::from(vx), 0., 0.]);
                "raw velocity".into()
            }),
            Op::Joint { a, b } => {
                let (Some(a), Some(b)) = (body(a), body(b)) else {
                    return String::new();
                };
                if a == b {
                    return String::new();
                }
                let e = *joint.get_or_insert_with(|| w.spawn(()));
                shim::joint(w, e, EntityKey::from_entity(a), EntityKey::from_entity(b));
                "joint".into()
            }
            Op::JointEnd { b } => {
                let (Some(e), Some(b)) = (*joint, body(b)) else {
                    return String::new();
                };
                let Some([a, _]) = shim::joint_endpoints(w, e) else {
                    return String::new();
                };
                if a.to_entity() != b {
                    shim::joint(w, e, a, EntityKey::from_entity(b));
                }
                "joint end".into()
            }
            Op::Table { other } => {
                if other {
                    shim::install_other_shapes(w);
                } else {
                    shim::install_shapes(w);
                }
                "table".into()
            }
            Op::Material { slot } => body(slot).map_or(String::new(), |e| {
                let Some(&part) = body_parts(w, e).collect::<Vec<_>>().first() else {
                    return String::new();
                };
                w.insert(
                    part,
                    Material {
                        friction: 0.25,
                        restitution: 0.5,
                    },
                );
                "material".into()
            }),
            Op::Slop { invalid } => {
                let mut c = *w.resource::<PhysicsConfig>();
                c.slop = if invalid {
                    -1.
                } else {
                    PhysicsConfig::default().slop
                };
                w.insert_resource(c);
                "slop".into()
            }
            Op::Gravity { y } => {
                shim::gravity(w, f32::from(y));
                "gravity".into()
            }
            Op::Config { dt } => {
                let mut c = *w.resource::<PhysicsConfig>();
                c.dt = dt;
                // A contact frequency the longer tick admits.
                c.contact_hertz = c.contact_hertz.min(0.25 / dt);
                w.insert_resource(c);
                "config".into()
            }
            Op::Cold => {
                begin_cold_rebuild(w);
                "cold".into()
            }
            Op::Ask { kind, x } => ask(w, kind, x),
        }
    }
}

impl Run {
    fn scope(&mut self, ops: &[Op]) -> Vec<String> {
        let (bodies, joint) = (&mut self.bodies, &mut self.joint);
        self.sim
            .edit(|w| ops.iter().map(|&op| apply(bodies, joint, w, op)).collect())
    }

    fn stage(&mut self, stage: &Stage) -> Vec<String> {
        let budget = ForkBudget {
            ticks: 64,
            bytes: 1 << 22,
        };
        match stage {
            Stage::Scope(ops) => self.scope(ops),
            Stage::Step(n) => (0..*n)
                .map(|_| format!("{:?}", self.sim.edit(step)))
                .collect(),
            Stage::Watched => {
                let bodies = self.bodies.clone();
                let movers = self.sim.edit(|w| {
                    let kinematic = |e: &&Entity| {
                        w.get::<crate::authored::Rigid>(**e)
                            .is_some_and(|r| r.motion_kind == MotionKind::KINEMATIC)
                    };
                    bodies.iter().filter(kinematic).copied().collect::<Vec<_>>()
                });
                vec![format!(
                    "{:?}",
                    self.sim.edit(|w| step_with_pushes(w, &movers))
                )]
            }
            Stage::Load => {
                self.sim = Sim::load::<Twin>(&self.sim.save()).unwrap();
                Vec::new()
            }
            Stage::Fork => {
                self.sim = self.sim.fork(budget).unwrap();
                Vec::new()
            }
            Stage::Rewind => {
                let at = self.sim.checkpoint();
                let _ = self.sim.edit(step);
                self.sim.restore(&at).unwrap();
                Vec::new()
            }
        }
    }
}

/// The derived state a step, a save or a law reads.
pub(crate) fn derived(w: &World) -> String {
    let cap = w.capability::<Physics>();
    let d = &cap.state.0;
    format!(
        "since {:?} retry_since {:?} digest {} known {:?} retry {:?} {:?} targets {:?} \
         settings {:?} changed {} removed {} movers {:?} owed {:?} last {:?}\n{}",
        d.since,
        cap.state.1.retry_since,
        d.shape_digest,
        d.known,
        d.retry,
        d.retry_targets,
        d.target_only,
        d.settings,
        d.shape_changed,
        d.removed,
        d.movers,
        cap.owed(),
        cap.last_report(),
        d.fingerprint(),
    )
}

/// Runs one sequence on an asking world and its twin; returns each difference.
/// Queries asked: answered with a hit, answered with none, refused.
pub(crate) type Asked = [u64; 3];

pub(crate) fn compare(name: &str, stages: &[Stage]) -> Vec<String> {
    compare_counted(name, stages, &mut [0; 3])
}

pub(crate) fn compare_counted(name: &str, stages: &[Stage], asked: &mut Asked) -> Vec<String> {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let mut found = Vec::new();
        let (mut asking, mut twin) = (Run::new(7), Run::new(7));
        for (at, stage) in stages.iter().enumerate() {
            let quiet = match stage {
                Stage::Scope(ops) => Stage::Scope(
                    ops.iter()
                        .copied()
                        .filter(|op| !matches!(op, Op::Ask { .. }))
                        .collect(),
                ),
                other => other.clone(),
            };
            let said = asking.stage(stage);
            let heard = twin.stage(&quiet);
            if let Stage::Scope(ops) = stage {
                for (_, said) in ops
                    .iter()
                    .zip(&said)
                    .filter(|(op, _)| matches!(op, Op::Ask { .. }))
                {
                    let kind = if said.starts_with("Ok([Q") {
                        0
                    } else if said.starts_with("Ok") {
                        1
                    } else {
                        2
                    };
                    asked[kind] += 1;
                }
                let edits: Vec<_> = ops
                    .iter()
                    .zip(&said)
                    .filter(|(op, _)| !matches!(op, Op::Ask { .. }))
                    .map(|(_, s)| s.clone())
                    .collect();
                if edits != heard {
                    found.push(format!("{name}@{at}: edits {edits:?} twin {heard:?}"));
                }
                // Answers at the boundary against a fork and a load.
                let boundary: Vec<_> = ops
                    .iter()
                    .rev()
                    .take_while(|op| matches!(op, Op::Ask { .. }))
                    .copied()
                    .collect();
                if !boundary.is_empty() {
                    let bytes = asking.sim.save();
                    let mut loaded = Sim::load::<Twin>(&bytes).unwrap();
                    let budget = ForkBudget {
                        ticks: 8,
                        bytes: 1 << 22,
                    };
                    let mut forked = asking.sim.fork(budget).unwrap();
                    // A restored world: a fork that steps and returns to its checkpoint.
                    let mut restored = asking.sim.fork(budget).unwrap();
                    let mark = restored.checkpoint();
                    let _ = restored.edit(step);
                    restored.restore(&mark).unwrap();
                    for op in boundary {
                        let Op::Ask { kind, x } = op else { continue };
                        let live = asking.sim.edit(|w| ask(w, kind, x));
                        for (path, other) in [
                            ("loaded", &mut loaded),
                            ("forked", &mut forked),
                            ("restored", &mut restored),
                        ] {
                            let there = other.edit(|w| ask(w, kind, x));
                            if there != live {
                                found.push(format!(
                                    "{name}@{at}: answer {path}: {there} live: {live}"
                                ));
                            }
                        }
                    }
                }
            } else if said != heard {
                found.push(format!("{name}@{at}: step {said:?} twin {heard:?}"));
            }
            let (a, b) = (asking.sim.save(), twin.sim.save());
            if a != b {
                found.push(format!("{name}@{at}: saved bytes differ"));
            }
            let (a, b) = (
                asking.sim.edit(|w| derived(w)),
                twin.sim.edit(|w| derived(w)),
            );
            if a != b {
                let line = a
                    .lines()
                    .zip(b.lines())
                    .position(|(x, y)| x != y)
                    .unwrap_or(0);
                found.push(format!(
                    "{name}@{at}: derived differs at line {line}: {} | twin {}",
                    a.lines().nth(line).unwrap_or(""),
                    b.lines().nth(line).unwrap_or("")
                ));
            }
        }
        found
    }));
    outcome.unwrap_or_else(|panic| {
        let text = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        vec![format!("{name}: panic {text}")]
    })
}

fn ask_all(x: i8) -> Vec<Op> {
    (0..6).map(|kind| Op::Ask { kind, x }).collect()
}

fn scope(ops: impl IntoIterator<Item = Op>) -> Stage {
    Stage::Scope(ops.into_iter().collect())
}

/// Six sequences in which a query once wrote what a step reads, by name.
pub(crate) fn named() -> Vec<(&'static str, Vec<Stage>)> {
    use Op::*;
    let floor = Spawn {
        shape: 2,
        motion: 0,
        x: 0,
        y: -2,
    };
    let ball = |x| Spawn {
        shape: 0,
        motion: 2,
        x,
        y: 0,
    };
    vec![
        (
            "spawn, query and remove before the first step",
            vec![
                scope([floor]),
                scope([ball(0)]),
                scope(ask_all(0)),
                scope([Remove { slot: 1 }]),
                Stage::Step(4),
            ],
        ),
        (
            "a query between a joint's edit and its undo in one scope",
            vec![
                scope([floor, ball(-2), ball(2), ball(4)]),
                scope([Joint { a: 1, b: 2 }]),
                Stage::Step(3),
                scope([JointEnd { b: 3 }, Ask { kind: 4, x: 0 }, JointEnd { b: 2 }]),
                Stage::Step(3),
            ],
        ),
        (
            "a query between two shape tables, the first restored before the step",
            vec![
                scope([
                    Spawn {
                        shape: 3,
                        motion: 2,
                        x: 0,
                        y: 0,
                    },
                    floor,
                ]),
                Stage::Step(90),
                scope([
                    Table { other: true },
                    Ask { kind: 2, x: 0 },
                    Table { other: false },
                ]),
                Stage::Step(3),
                scope([Table { other: true }]),
                scope(ask_all(0)),
                scope([Table { other: false }]),
                Stage::Step(3),
            ],
        ),
        (
            "a current-pose query after an enormous accepted motion",
            vec![
                scope([
                    ball(0),
                    Gravity { y: 0 },
                    Config { dt: 1. },
                    Enormous { slot: 0 },
                ]),
                scope([Op::Ask { kind: 6, x: 0 }]),
                Stage::Step(1),
                scope([Op::Ask { kind: 6, x: 0 }, Op::Ask { kind: 7, x: 0 }]),
                Stage::Step(1),
                scope([Op::Ask { kind: 6, x: 0 }, Op::Ask { kind: 7, x: 0 }]),
            ],
        ),
        (
            "a refused query on a warm world, then the step",
            vec![
                scope([floor, ball(0)]),
                Stage::Step(3),
                scope([Slop { invalid: true }]),
                scope(ask_all(0)),
                scope([Slop { invalid: false }]),
                Stage::Step(3),
            ],
        ),
        (
            "a query after an impact carries a resting body out of its leaf",
            vec![
                scope([
                    Spawn {
                        shape: 2,
                        motion: 2,
                        x: 2,
                        y: 0,
                    },
                    Spawn {
                        shape: 0,
                        motion: 2,
                        x: 0,
                        y: 0,
                    },
                    Gravity { y: 0 },
                    RawVelocity { slot: 1, vx: 120 },
                ]),
                Stage::Step(1),
                scope(ask_all(2)),
                Stage::Step(1),
                scope(ask_all(5)),
                Stage::Step(1),
                scope(ask_all(5)),
                Stage::Step(3),
            ],
        ),
    ]
}

/// A generated sequence: every operation at random, with queries at every
/// position of a scope and at every boundary kind.
pub(crate) fn generated(seed: u64, stages: usize) -> Vec<Stage> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut next = move |n: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    };
    let mut out = vec![Stage::Scope(vec![Op::Spawn {
        shape: 2,
        motion: 0,
        x: 0,
        y: -2,
    }])];
    for _ in 0..stages {
        let pick = next(14);
        out.push(match pick {
            0..=6 => {
                let mut ops = Vec::new();
                for _ in 0..1 + next(4) {
                    if next(3) == 0 {
                        ops.push(Op::Ask {
                            kind: next(6) as u8,
                            x: next(9) as i8 - 4,
                        });
                    }
                    let slot = next(8) as u8;
                    ops.push(match next(19) {
                        0..=2 => Op::Spawn {
                            shape: next(5) as u8,
                            motion: next(3) as u8,
                            x: next(9) as i8 - 4,
                            y: next(4) as i8,
                        },
                        3 => Op::Replace {
                            slot,
                            shape: next(4) as u8,
                        },
                        4 => Op::Motion {
                            slot,
                            motion: next(3) as u8,
                        },
                        5 => Op::Remove { slot },
                        6 => Op::Impulse { slot },
                        7 => Op::Force { slot },
                        8 => Op::Torque { slot },
                        9 => Op::Prescribe {
                            slot,
                            dx: next(5) as i8 - 2,
                        },
                        10 => Op::RawTarget {
                            slot,
                            dx: next(5) as i8 - 2,
                        },
                        11 => Op::Joint {
                            a: slot,
                            b: next(8) as u8,
                        },
                        12 => Op::JointEnd { b: slot },
                        13 => Op::Table {
                            other: next(2) == 0,
                        },
                        14 => Op::Material { slot },
                        15 => Op::Slop {
                            invalid: next(3) == 0,
                        },
                        16 => Op::Gravity {
                            y: -(next(11) as i8),
                        },
                        17 => Op::Cold,
                        _ => Op::RawVelocity {
                            slot,
                            vx: next(40) as i8,
                        },
                    });
                }
                if next(2) == 0 {
                    ops.push(Op::Ask {
                        kind: next(6) as u8,
                        x: next(9) as i8 - 4,
                    });
                }
                Stage::Scope(ops)
            }
            7..=9 => Stage::Step(1 + next(3) as u8),
            10 => Stage::Watched,
            11 => Stage::Load,
            12 => Stage::Fork,
            _ => Stage::Rewind,
        });
    }
    out
}

#[test]
fn the_named_sequences_ask_without_writing() {
    let mut found = Vec::new();
    for (name, stages) in named() {
        found.extend(compare(name, &stages));
    }
    for line in &found {
        println!("{line}");
    }
    assert!(found.is_empty(), "{} differences", found.len());
}

#[test]
#[ignore = "the generated twins run hourly"]
fn generated_sequences_ask_without_writing() {
    let mut found = Vec::new();
    let count = 160;
    let mut asked = [0; 3];
    for seed in 0..count {
        found.extend(compare_counted(
            &format!("seed {seed}"),
            &generated(seed, 40),
            &mut asked,
        ));
    }
    for line in &found {
        println!("{line}");
    }
    println!(
        "{count} generated sequences of 40 stages: {} queries answered with hits, {} with none, {} refused",
        asked[0], asked[1], asked[2]
    );
    assert!(
        asked[0] >= 500 && asked[2] >= 20,
        "too few queries answered or refused: {asked:?}"
    );
    assert!(found.is_empty(), "{} differences", found.len());
}

/// The enormous accepted motion of the fourth named sequence: the step
/// carries the sphere to 2^127, and the live and the loaded world both find it.
#[test]
fn a_sphere_carried_to_two_to_the_127_is_found_live_and_loaded() {
    use Op::*;
    let mut run = Run::new(7);
    let setup = [
        Spawn {
            shape: 0,
            motion: 2,
            x: 0,
            y: 0,
        },
        Gravity { y: 0 },
        Config { dt: 1. },
        Enormous { slot: 0 },
    ];
    run.stage(&scope(setup));
    let stepped = run.stage(&Stage::Step(1));
    assert!(stepped[0].starts_with("Ok"), "{stepped:?}");
    let x = run
        .sim
        .edit(|w| w.get::<Transform>(run.bodies[0]).unwrap().0.translation.x);
    assert_eq!(x, 2f32.powi(127));
    let live = run.sim.edit(|w| ask(w, 6, 0));
    let mut loaded = Sim::load::<Twin>(&run.sim.save()).unwrap();
    assert_eq!(loaded.edit(|w| ask(w, 6, 0)), live);
    assert!(live.starts_with("Ok([Q"), "{live}");
}

fn compare_shape(source: ShapeSource) -> Result<Asked, StepError> {
    let mut probe = Run::new(7);
    let saved = probe.sim.save();
    let derived_before = probe.sim.edit(|w| derived(w));
    let placed = probe.sim.edit(|w| {
        spawn_body(
            w,
            BodyDef::new(Motion::Static, pose(0., 0.)),
            &[BodyShape::new(source)],
        )
    });
    if let Err(why) = placed {
        assert_eq!(probe.sim.save(), saved);
        assert_eq!(probe.sim.edit(|w| derived(w)), derived_before);
        return Err(why);
    }

    let mut asked = [0; 3];
    let stages = [
        scope([Op::Candidate { source, x: 0 }]),
        scope(ask_all(0)),
        Stage::Step(1),
        scope(ask_all(0)),
        Stage::Load,
        scope(ask_all(0)),
        Stage::Fork,
        scope(ask_all(0)),
        Stage::Rewind,
        scope(ask_all(0)),
    ];
    let differences = compare_counted("shape twin", &stages, &mut asked);
    assert!(differences.is_empty(), "{differences:?}");
    assert_eq!(asked.iter().sum::<u64>(), 30);
    assert_eq!(asked[2], 0);
    Ok(asked)
}

#[test]
#[ignore = "each shape's twin exercises load, fork and restore"]
fn twins_take_a_shape() {
    if PLANAR_QUERY {
        let asked = compare_shape(ShapeSource::terrain(0)).unwrap();
        println!("Chain: {asked:?}");
        return;
    }
    for kind in crate::candidate_shape::Candidate::ALL {
        match compare_shape(kind.source()) {
            Ok(asked) => {
                assert!(asked[0] > 0);
                println!("{kind:?}: {asked:?}");
            }
            Err(reason) => {
                panic!("{kind:?}: {reason:?}");
            }
        }
    }
}
