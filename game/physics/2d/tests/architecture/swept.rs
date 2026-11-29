//! A pinned trace of swept contact: a small fast body into a moving wall, a
//! thin bar turning into a post, a two-hit ricochet in one substep, a diagonal
//! entry onto a chain, a resting contact reloaded mid-contact, an offset-centre
//! prescribed hit and two simultaneous impacts. Each event is asserted to occur;
//! the digest covers every impact's bytes and the sampled state, and both
//! delivery orders give it.
use super::common::*;
use exact_game_data::Hasher;
use exact_game_math::{Quat, Vec2};

#[derive(Clone, Copy)]
struct Spec {
    at: Vec2,
    kind: u8,
    shape: Shape,
    linear: Vec2,
    spin: f32,
    restitution: f32,
    chain: bool,
    centre: [f32; 2],
    target: Option<(Vec2, f32)>,
}

fn spec(x: f32, y: f32, kind: u8, shape: Shape) -> Spec {
    Spec {
        at: Vec2::new(x, y),
        kind,
        shape,
        linear: Vec2::new(0., 0.),
        spin: 0.,
        restitution: 0.,
        chain: false,
        centre: [0., 0.],
        target: None,
    }
}

/// The events, by the indices of the two bodies each must show an impact for.
const EVENTS: [(&str, usize, usize); 8] = [
    ("fast body into a moving wall", 0, 1),
    ("thin bar into a post", 2, 3),
    ("ricochet off the near wall", 4, 5),
    ("ricochet off the far wall", 4, 6),
    ("diagonal entry onto a chain", 7, 8),
    ("offset-centre prescribed hit", 10, 11),
    ("first simultaneous impact", 12, 13),
    ("second simultaneous impact", 14, 15),
];

fn specs() -> Vec<Spec> {
    let wall = |x, y, h| spec(x, y, MotionKind::STATIC, block(0.1, h));
    let mut s = vec![
        // A radius-0.05 body meets a wall moving toward it.
        Spec {
            linear: Vec2::new(150., 0.),
            ..spec(0., 0., MotionKind::DYNAMIC, circle(0.05))
        },
        Spec {
            target: Some((Vec2::new(0.6, 0.), 0.)),
            ..spec(1.4, 0., MotionKind::KINEMATIC, block(0.1, 0.5))
        },
        // A thin bar turning into a post beside its end.
        Spec {
            spin: 40.,
            ..spec(0., 5., MotionKind::DYNAMIC, block(0.5, 0.02))
        },
        spec(0.45, 5.12, MotionKind::STATIC, circle(0.05)),
        // A ball between two walls 0.5 apart crosses the gap twice in one tick.
        Spec {
            linear: Vec2::new(-90., 0.),
            restitution: 1.,
            ..spec(0., 10., MotionKind::DYNAMIC, circle(0.1))
        },
        Spec {
            restitution: 1.,
            ..wall(-0.45, 10., 0.5)
        },
        Spec {
            restitution: 1.,
            ..wall(0.45, 10., 0.5)
        },
        // A ball entering a chain diagonally.
        Spec {
            linear: Vec2::new(120., -100.),
            ..spec(-1., 16., MotionKind::DYNAMIC, circle(0.1))
        },
        Spec {
            chain: true,
            ..spec(0., 15., MotionKind::STATIC, circle(0.1))
        },
        // A ball resting on the floor, reloaded mid-contact.
        spec(4., 15.1, MotionKind::DYNAMIC, circle(0.1)),
        // A prescribed bar with an offset centre turns and moves into a ball.
        Spec {
            centre: [0.4, -0.3],
            target: Some((Vec2::new(0.5, 20.), 0.04)),
            ..spec(-0.6, 20., MotionKind::KINEMATIC, block(0.6, 0.1))
        },
        spec(0.4, 20.05, MotionKind::DYNAMIC, circle(0.1)),
    ];
    // Two projectiles whose walls are exactly one tick of travel away.
    for y in [25., 28.] {
        s.push(Spec {
            linear: Vec2::new(60., 0.),
            ..spec(0., y, MotionKind::DYNAMIC, circle(0.25))
        });
        s.push(wall(1.35, y, 1.));
    }
    s
}

fn fill(w: &mut World, e: Entity, s: &Spec) {
    w.insert(
        e,
        Transform(Pose {
            translation: Vec3::new(s.at.x, s.at.y, 0.),
            ..Pose::IDENTITY
        }),
    );
    w.insert(e, Collider::new(s.shape));
    w.insert(
        e,
        Material {
            friction: 0.,
            restitution: s.restitution,
        },
    );
    set(
        w,
        e,
        RigidBody2D {
            motion_kind: s.kind,
            ccd_mode: if s.kind == MotionKind::DYNAMIC {
                CcdMode::SWEPT
            } else {
                CcdMode::SPECULATIVE
            },
            ..Default::default()
        },
    );
    set(
        w,
        e,
        MassProps2D {
            inv_mass: 1.,
            inv_inertia: 6.,
            local_centre: s.centre,
        },
    );
    set(
        w,
        e,
        Velocity2D {
            linear: [s.linear.x, s.linear.y],
            angular: s.spin,
            ..Default::default()
        },
    );
    if s.chain {
        w.insert(
            e,
            ShapeRef {
                table_kind: 2,
                ordinal: 0,
            },
        );
    }
    if let Some((at, angle)) = s.target {
        w.insert(
            e,
            KinematicTarget {
                active: 1,
                pose: Pose {
                    translation: Vec3::new(at.x, at.y, 0.),
                    rotation: Quat::from_axis_angle(Vec3::Z, angle),
                    ..Pose::IDENTITY
                },
            },
        );
    }
}

type Sample = fn(&mut Sim, &mut Hasher);

fn trace(
    reverse: bool,
    mut answers: Option<(&mut Hasher, Sample)>,
    arm: fn(&mut World),
) -> (u64, Vec<usize>) {
    let mut sim = scene();
    sim.edit(arm);
    let specs = specs();
    let entities = sim.edit(|w| {
        w.insert_resource(Gravity2D::default());
        let mut config = w.resource_mut::<PhysicsConfig>();
        config.substeps = 1;
        config.contact_hertz = 12.;
        drop(config);
        let chain = [-3., -2., 2., 3.].map(|x| Vec2::new(x, 0.)).to_vec();
        let floor = [3., 3.5, 4.5, 5.].map(|x| Vec2::new(x, 15.)).to_vec();
        w.insert_resource(Shapes2D::seal(vec![], vec![chain, floor]).unwrap());
        let entities: Vec<Entity> = specs.iter().map(|_| w.spawn(())).collect();
        let mut order: Vec<usize> = (0..specs.len()).collect();
        if reverse {
            order.reverse();
        }
        for i in order {
            fill(w, entities[i], &specs[i]);
        }
        let floor = w.spawn(());
        fill(
            w,
            floor,
            &Spec {
                chain: true,
                ..spec(0., 0., MotionKind::STATIC, circle(0.1))
            },
        );
        w.insert(
            floor,
            ShapeRef {
                table_kind: 2,
                ordinal: 1,
            },
        );
        entities
    });
    let mut digest = Hasher::new();
    let mut seen = vec![0; EVENTS.len()];
    for tick in 1..=20 {
        if tick == 6 {
            sim = Sim::load::<Scene>(&sim.save()).unwrap();
            sim.edit(arm);
        }
        sim.step(1);
        let w = sim.world();
        for impact in w.resource::<Impacts>().as_slice() {
            digest.bytes(&exact_game_data::encode(impact));
            let pair = [impact.low, impact.high].map(EntityKey::to_entity);
            for (k, &(_, a, b)) in EVENTS.iter().enumerate() {
                if pair.contains(&entities[a]) && pair.contains(&entities[b]) {
                    seen[k] += 1;
                }
            }
        }
        if let Some((answers, sample)) = answers.as_mut() {
            sample(&mut sim, answers);
        }
        digest.bytes(&sim.hash().to_le_bytes());
    }
    (digest.finish(), seen)
}

pub fn digest() -> u64 {
    digest_armed(|_| {})
}

/// The digest of a trace whose worlds `arm` edits once made and once loaded.
pub fn digest_armed(arm: fn(&mut World)) -> u64 {
    let (forward, seen) = trace(false, None, arm);
    for (k, &(event, ..)) in EVENTS.iter().enumerate() {
        assert!(seen[k] > 0, "the swept trace lacks its {event}");
    }
    assert_eq!(seen[6], seen[7], "one simultaneous impact was lost");
    let (backward, _) = trace(true, None, arm);
    assert_eq!(
        forward, backward,
        "the delivery order changes the swept trace"
    );
    forward
}

#[allow(dead_code)]
pub fn query_trace(answers: &mut Hasher, sample: Sample) {
    let with = trace(false, Some((answers, sample)), |_| {}).0;
    let without = trace(false, None, |_| {}).0;
    assert_eq!(with, without, "queries change the swept trace");
}
