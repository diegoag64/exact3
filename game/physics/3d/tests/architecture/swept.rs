//! A pinned trace of swept contact: a small fast body into a moving wall, a
//! thin bar turning into a post, a two-hit ricochet in one substep, a diagonal
//! entry onto a mesh, a shallow saved front contact reloaded mid-contact, an offset-centre
//! prescribed hit and two simultaneous impacts. Each event is asserted to occur;
//! the digest covers every impact's bytes and the sampled state, and both
//! delivery orders give it.
use super::common::*;
use exact_game_data::Hasher;
use exact_game_math::Quat;

#[derive(Clone, Copy)]
struct Spec {
    at: Vec3,
    kind: u8,
    shape: Shape,
    linear: Vec3,
    spin: f32,
    restitution: f32,
    mesh: bool,
    centre: [f32; 3],
    target: Option<(Vec3, f32)>,
}

fn spec(x: f32, y: f32, kind: u8, shape: Shape) -> Spec {
    Spec {
        at: Vec3::new(x, y, 0.),
        kind,
        shape,
        linear: Vec3::ZERO,
        spin: 0.,
        restitution: 0.,
        mesh: false,
        centre: [0.; 3],
        target: None,
    }
}

/// The events, by the indices of the two bodies each must show an impact for.
const EVENTS: [(&str, usize, usize); 8] = [
    ("fast body into a moving wall", 0, 1),
    ("thin bar into a post", 2, 3),
    ("ricochet off the near wall", 4, 5),
    ("ricochet off the far wall", 4, 6),
    ("diagonal entry onto a mesh", 7, 8),
    ("offset-centre prescribed hit", 10, 11),
    ("first simultaneous impact", 12, 13),
    ("second simultaneous impact", 14, 15),
];

fn specs() -> Vec<Spec> {
    let wall = |x, y, h| spec(x, y, MotionKind::STATIC, block(0.1, h));
    let mut s = vec![
        // A radius-0.05 body meets a wall moving toward it.
        Spec {
            linear: Vec3::new(150., 0., 0.),
            ..spec(0., 0., MotionKind::DYNAMIC, circle(0.05))
        },
        Spec {
            target: Some((Vec3::new(0.6, 0., 0.), 0.)),
            ..spec(1.4, 0., MotionKind::KINEMATIC, block(0.1, 0.5))
        },
        // A thin bar turning into a post beside its end.
        Spec {
            spin: 40.,
            ..spec(0., 5., MotionKind::DYNAMIC, block(0.5, 0.02))
        },
        spec(0.45, 5.12, MotionKind::STATIC, circle(0.05)),
        // A ball between two walls 0.5 apart crosses the gap twice in a substep.
        Spec {
            linear: Vec3::new(-90., 0., 0.),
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
        // A ball entering a mesh diagonally.
        Spec {
            linear: Vec3::new(120., -100., 0.),
            ..spec(-1., 16., MotionKind::DYNAMIC, circle(0.1))
        },
        Spec {
            mesh: true,
            ..spec(0., 15., MotionKind::STATIC, circle(0.1))
        },
        // A small ball resting on the floor, later held a millimetre behind it
        // by its saved front contact, and reloaded mid-contact.
        spec(4., 15.019, MotionKind::DYNAMIC, circle(0.02)),
        // A prescribed bar with an offset centre turns and moves into a ball.
        Spec {
            centre: [0.4, -0.3, 0.],
            target: Some((Vec3::new(0.5, 20., 0.), 0.04)),
            ..spec(-0.6, 20., MotionKind::KINEMATIC, block(0.6, 0.1))
        },
        spec(0.4, 20.05, MotionKind::DYNAMIC, circle(0.1)),
    ];
    // Two projectiles whose walls are exactly one substep of travel away.
    for y in [25., 28.] {
        s.push(Spec {
            linear: Vec3::new(60., 0., 0.),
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
            translation: s.at,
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
        RigidBody3D {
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
        MassProps3D {
            inv_mass: 1.,
            inv_inertia: [6., 6., 6., 0., 0., 0.],
            local_centre: s.centre,
        },
    );
    set(
        w,
        e,
        Velocity3D {
            linear: [s.linear.x, s.linear.y, s.linear.z],
            angular: [0., 0., s.spin],
            ..Default::default()
        },
    );
    if s.mesh {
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
                    translation: at,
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
        w.insert_resource(Gravity3D::default());
        let mut config = w.resource_mut::<PhysicsConfig>();
        config.substeps = 1;
        config.contact_hertz = 12.;
        drop(config);
        let quad = |x: [f32; 2], y: f32| {
            [
                Vec3::new(x[0], y, -1.),
                Vec3::new(x[0], y, 1.),
                Vec3::new(x[1], y, 1.),
                Vec3::new(x[1], y, -1.),
            ]
        };
        let mut vertices = vec![];
        for corners in [quad([-2., 2.], 0.), quad([3., 5.], 0.)] {
            vertices.extend_from_slice(&corners);
        }
        let triangles = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        let mesh = TriMesh3D::seal(vertices, triangles).unwrap();
        w.insert_resource(Shapes3D::seal(vec![], vec![mesh]).unwrap());
        let entities: Vec<Entity> = specs.iter().map(|_| w.spawn(())).collect();
        let mut order: Vec<usize> = (0..specs.len()).collect();
        if reverse {
            order.reverse();
        }
        for i in order {
            fill(w, entities[i], &specs[i]);
        }
        entities
    });
    let mut digest = Hasher::new();
    let mut seen = vec![0; EVENTS.len()];
    for tick in 1..=20 {
        if tick == 3 {
            let ball = entities[9];
            sim.edit(|w| {
                w.insert(
                    ball,
                    Transform(Pose {
                        translation: Vec3::new(4., 14.999, 0.),
                        ..Pose::IDENTITY
                    }),
                )
            });
        }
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
