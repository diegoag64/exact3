//! The spatial tier's kinds, rows and readings for the generated geometry corpus.
use crate::fallback_tests::common::*;
use exact_game_math::Quat;

type PhysicsTier = Physics3D;
const PLANAR: bool = false;
/// The quarter turn of a wrong tilted end pose.
/// A point of the surface outside the central strip.
const OFF_CENTRE: Vec3 = Vec3::new(1.0, 0., -0.8);
const TILT: Vec3 = Vec3::X;

#[path = "corpus/harness.rs"]
mod harness;
#[allow(dead_code)]
#[path = "corpus/matrix.rs"]
mod matrix;
#[path = "corpus/meshes.rs"]
pub(crate) mod meshes;
#[path = "corpus/rest.rs"]
mod rest;
#[path = "corpus/scenes.rs"]
mod scenes;
#[path = "corpus/turning.rs"]
mod turning;
#[allow(dead_code)]
#[path = "corpus/witness.rs"]
mod witness;
use crate::added_hulls::AddedHulls;
use harness::Hit;
use matrix::{configure, Launch};
pub(crate) use scenes::assert_clamp_iterations;
use witness::{Free, Part, Solid};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Sphere,
    Capsule,
    Box,
    Hull,
    Thin,
    Mesh,
    Prism,
    PointHull,
    Compound,
}
const KINDS: [Kind; 9] = [
    Kind::Sphere,
    Kind::Capsule,
    Kind::Box,
    Kind::Hull,
    Kind::Thin,
    Kind::Mesh,
    Kind::Prism,
    Kind::PointHull,
    Kind::Compound,
];
const BALL: Kind = Kind::Sphere;
const SURFACE: Kind = Kind::Mesh;
const TRIANGLE: [Vec3; 3] = [
    Vec3::new(-1.5, 0., -1.),
    Vec3::new(0., 0., 1.5),
    Vec3::new(1.5, 0., -1.),
];

impl Kind {
    fn child(self) -> bool {
        matches!(self, Self::Compound)
    }
    fn surface(self) -> bool {
        matches!(self, Self::Mesh)
    }
    fn half(self, size: f32) -> Vec3 {
        match self {
            Self::Box | Self::Hull => Vec3::new(0.27, 0.16, 0.21) * size,
            Self::Thin => Vec3::new(0.3 * size, 0.02, 0.2 * size),
            Self::Compound => Vec3::new(0.36, 0.12, 0.13) * size,
            _ => unreachable!(),
        }
    }
    fn solid(self, size: f32) -> Solid {
        let part = match self {
            Self::Sphere => Part::rounded(vec![Vec3::ZERO], 0.19 * size),
            Self::Capsule => Part::rounded(
                vec![Vec3::Y * (-0.2 * size), Vec3::Y * (0.2 * size)],
                0.11 * size,
            ),
            Self::Box | Self::Hull | Self::Thin => Part::cuboid(self.half(size), Pose::IDENTITY),
            Self::Compound => Part::cuboid(self.half(size), child_pose(size)),
            Self::Mesh => Part::triangle(TRIANGLE),
            Self::Prism => prism(size),
            Self::PointHull => tetrahedron(size),
        };
        Solid {
            parts: vec![part],
            surface: self.surface(),
        }
    }
    fn down(self, pose: Pose, size: f32) -> f32 {
        let box_extent = |q: Quat, half: Vec3| {
            q.rotate(Vec3::X).y.abs() * half.x
                + q.rotate(Vec3::Y).y.abs() * half.y
                + q.rotate(Vec3::Z).y.abs() * half.z
        };
        match self {
            Self::Sphere => 0.19 * size,
            Self::Capsule => (0.11 + 0.20 * pose.rotation.rotate(Vec3::Y).y.abs()) * size,
            Self::Box | Self::Hull | Self::Thin => box_extent(pose.rotation, self.half(size)),
            Self::Compound => {
                let child = child_pose(size);
                box_extent(pose.rotation * child.rotation, self.half(size))
                    - pose.rotation.rotate(child.translation).y
            }
            Self::Mesh => 0.,
            Self::Prism | Self::PointHull => self.solid(size).parts[0]
                .points
                .iter()
                .map(|&point| -pose.rotation.rotate(point).y)
                .fold(0., f32::max),
        }
    }
    /// Half the extent along X, unrotated.
    fn side(self, size: f32) -> f32 {
        match self {
            Self::Sphere => 0.19 * size,
            Self::Capsule => 0.11 * size,
            Self::Box | Self::Hull | Self::Thin => self.half(size).x,
            Self::Compound => 0.21 * size + 0.36 * size,
            Self::Mesh => 1.5,
            Self::Prism => 0.23 * size,
            Self::PointHull => 0.24 * size,
        }
    }
}

fn tetrahedron(size: f32) -> Part {
    let points = [[1., 1., 1.], [-1., -1., 1.], [1., -1., -1.], [-1., 1., -1.]]
        .map(|[x, y, z]| V::new(0.24 * x, 0.22 * y, 0.21 * z) * size);
    let faces = [[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]].map(|[a, b, c]| {
        (points[b] - points[a])
            .cross(points[c] - points[a])
            .normalize_or_zero()
    });
    Part {
        points: points.to_vec(),
        faces: faces.to_vec(),
        edges: vec![[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]],
        radius: 0.,
    }
}

fn prism(size: f32) -> Part {
    const N: usize = 24;
    let t = std::f64::consts::TAU / N as f64;
    let ring = |height| {
        (0..N).map(move |i| {
            let (sin, cos) = (i as f64 * t).sin_cos();
            V::new(0.23 * size * cos as f32, height, 0.23 * size * sin as f32)
        })
    };
    let points = ring(-0.2 * size).chain(ring(0.2 * size)).collect();
    let mut edges = Vec::new();
    let mut faces = vec![V::Y, -V::Y];
    for i in 0..N {
        let j = (i + 1) % N;
        edges.extend([[i, j], [i + N, j + N], [i, i + N]]);
        let (sin, cos) = ((i as f64 + 0.5) * t).sin_cos();
        faces.push(V::new(cos as f32, 0., sin as f32));
    }
    Part {
        points,
        edges,
        faces,
        radius: 0.,
    }
}

fn child_pose(size: f32) -> Pose {
    Pose {
        translation: Vec3::new(0.21, -0.08, 0.) * size,
        rotation: Quat::from_axis_angle(Vec3::Z, 0.19),
        ..Pose::IDENTITY
    }
}

fn box_hull(half: Vec3, centre: Vec3) -> ConvexHull3D {
    let points = (0..8)
        .map(|i| {
            centre
                + Vec3::new(
                    if i & 1 == 0 { -half.x } else { half.x },
                    if i & 2 == 0 { -half.y } else { half.y },
                    if i & 4 == 0 { -half.z } else { half.z },
                )
        })
        .collect();
    ConvexHull3D::seal(
        points,
        vec![
            vec![0, 4, 6, 2],
            vec![1, 3, 7, 5],
            vec![0, 1, 5, 4],
            vec![2, 6, 7, 3],
            vec![0, 2, 3, 1],
            vec![4, 5, 7, 6],
        ],
    )
    .unwrap()
}

/// The shape tables a case reads. The prism and the point hull are sealed
/// only for a case that selects one, so a case of earlier kinds builds what
/// it built before they were offered.
fn install_shapes(w: &mut World, size: f32, kinds: [Kind; 2]) {
    let mut hulls = vec![box_hull(Kind::Hull.half(size), Vec3::ZERO)];
    if kinds
        .iter()
        .any(|k| matches!(k, Kind::Prism | Kind::PointHull))
    {
        hulls.push(ConvexHull3D::prism(0.23 * size, 0.2 * size).unwrap());
        let cloud = tetrahedron(size).points;
        hulls.push(
            ConvexHull3D::from_points(cloud.into_iter().rev().chain([V::ZERO]).collect()).unwrap(),
        );
    }
    let mesh = TriMesh3D::seal(TRIANGLE.to_vec(), vec![[0, 1, 2]]).unwrap();
    w.insert_resource(Shapes3D::seal(hulls, vec![mesh]).unwrap());
}

fn populate(w: &mut World, e: Entity, spec: Launch) {
    let Launch {
        kind,
        size,
        at,
        linear,
        angular,
        offset,
        active,
        swept,
        child,
        asleep,
    } = spec;
    let shape = match kind {
        Kind::Capsule => Shape::Capsule {
            radius: 0.11 * size,
            half_height: 0.20 * size,
        },
        Kind::Box | Kind::Thin => Shape::Box {
            half: kind.half(size),
        },
        _ => circle(0.19 * size),
    };
    w.insert(
        e,
        Transform(Pose {
            translation: at,
            ..Pose::IDENTITY
        }),
    );
    if let Some(child) = child {
        w.insert(child, Transform(child_pose(size)));
        w.insert(
            child,
            Collider::new(Shape::Box {
                half: kind.half(size),
            }),
        );
        w.set_parent(child, Some(e)).unwrap();
    } else {
        w.insert(e, Collider::new(shape));
    }
    if let Some((table_kind, ordinal)) = match kind {
        Kind::Hull => Some((1, 0)),
        Kind::Mesh => Some((2, 0)),
        Kind::Prism => Some((1, 1)),
        Kind::PointHull => Some((1, 2)),
        _ => None,
    } {
        w.insert(
            e,
            ShapeRef {
                table_kind,
                ordinal,
            },
        );
    }
    set(
        w,
        e,
        RigidBody3D {
            motion_kind: if active || asleep {
                MotionKind::DYNAMIC
            } else {
                MotionKind::STATIC
            },
            ccd_mode: if swept && active {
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
            local_centre: [offset, -offset, 0.],
        },
    );
    set(
        w,
        e,
        Velocity3D {
            linear: [linear.x, linear.y, linear.z],
            angular: [0., 0., angular],
            flags: if asleep { FLAG_ASLEEP } else { 0 },
            quiet_ticks: if asleep { 30 } else { 0 },
        },
    );
}

fn free_of(sim: &Sim, e: Entity) -> Free {
    let w = sim.world();
    let pose = w.get::<Transform>(e).unwrap().0;
    let v = w.get::<Velocity3D>(e).unwrap();
    let m = w.get::<MassProps3D>(e).unwrap();
    let target = w
        .get::<KinematicTarget>(e)
        .filter(|t| t.active != 0)
        .map(|t| t.pose);
    let [x, y, z] = v.linear;
    let [a, b, c] = v.angular;
    let [p, q, r] = m.local_centre;
    Free {
        pose,
        centre: Vec3::new(p, q, r),
        linear: Vec3::new(x, y, z),
        angular: Vec3::new(a, b, c),
        target,
    }
}

fn end_pose(sim: &Sim, e: Entity) -> Pose {
    sim.world().get::<Transform>(e).unwrap().0
}

/// Every swept response of the last step, published or not: the corpus asks
/// whether the sweep answered a meeting, and a resting pair's response is a
/// contact, not a published impact (LLP 1188 D7).
fn hits_of(sim: &mut Sim) -> Vec<Hit> {
    let (responses, redirects) = sim.edit(|w| {
        let drift = &w.capability::<Physics3D>().state.2.ccd;
        (drift.responses.clone(), drift.audit.redirections.clone())
    });
    let w = sim.world();
    let root = |mut entity| {
        while !w.has::<RigidBody3D>(entity) {
            let Some(parent) = w.parent(entity) else {
                break;
            };
            entity = parent;
        }
        entity
    };
    responses
        .iter()
        .map(|i| Hit {
            low: root(i.low.to_entity()),
            high: root(i.high.to_entity()),
            toi: f32::from_bits(i.toi_bits),
            redirected: false,
        })
        .chain(redirects.iter().map(|(key, toi)| Hit {
            low: root(key.low.to_entity()),
            high: root(key.high.to_entity()),
            toi: *toi,
            redirected: true,
        }))
        .collect()
}

fn clamps_of(sim: &Sim) -> u64 {
    sim.world().resource::<SolverDiagnostics>().clamped_ccd
}

/// The bytes of a body's saved pose and velocity rows, sleep state included.
fn rows_of(sim: &Sim, e: Entity) -> Vec<u8> {
    let w = sim.world();
    let mut bytes = exact_game_data::encode(&w.get::<Transform>(e).unwrap().0);
    bytes.extend(exact_game_data::encode(&*w.get::<Velocity3D>(e).unwrap()));
    bytes
}

fn bump_quiet(w: &mut World, e: Entity) {
    let mut v = *w.require::<Velocity3D>(e);
    v.quiet_ticks = v.quiet_ticks.wrapping_add(1);
    set(w, e, v);
}

/// Seeds a step that reads bodies in the world's delivery order.
fn order_dependent_step(w: &mut World) {
    w.capability_mut::<PhysicsTier>().state.2.ccd.delivery_seed = true;
}

fn mark_asleep(w: &mut World, e: Entity) {
    set(
        w,
        e,
        Velocity3D {
            flags: FLAG_ASLEEP,
            quiet_ticks: 30,
            ..Default::default()
        },
    );
}

fn set_spin(w: &mut World, e: Entity, linear: Vec3, angular: f32) {
    set(
        w,
        e,
        Velocity3D {
            linear: [linear.x, linear.y, linear.z],
            angular: [0., 0., angular],
            ..Default::default()
        },
    );
}

fn spin_of(sim: &Sim, e: Entity) -> f32 {
    sim.world().get::<Velocity3D>(e).unwrap().angular[2]
}

fn enable_sweep(w: &mut World, e: Entity) {
    let mut rigid = *w.require::<RigidBody3D>(e);
    rigid.ccd_mode = CcdMode::SWEPT;
    set(w, e, rigid);
}

fn rounded(r: f32) -> (Shape, Solid) {
    (
        circle(r),
        Solid {
            parts: vec![Part::rounded(vec![Vec3::ZERO], r)],
            surface: false,
        },
    )
}

fn cuboid(half: Vec3) -> (Shape, Solid) {
    (
        Shape::Box { half },
        Solid {
            parts: vec![Part::cuboid(half, Pose::IDENTITY)],
            surface: false,
        },
    )
}

fn turn(angle: f32) -> Quat {
    Quat::from_axis_angle(Vec3::Z, angle)
}

fn restore_gravity(w: &mut World) {
    w.insert_resource(Gravity3D {
        acceleration: [0., -9.81, 0.],
    });
}

fn set_centre(w: &mut World, e: Entity, centre: Vec3) {
    let mut m = *w.require::<MassProps3D>(e);
    m.local_centre = [centre.x, centre.y, centre.z];
    set(w, e, m);
}

#[test]
#[ignore = "the rotated reach witness runs hourly"]
fn rotated_child_support_fits_root_radius() {
    for angle in [0.21, 0.46, 0.71, 0.85, 1.570_796_4] {
        let mut sim = scene();
        let (root, child) = sim.edit(|w| {
            let root = body(w, 0., 0., MotionKind::DYNAMIC, circle(0.1));
            set(
                w,
                root,
                MassProps3D {
                    local_centre: [0., -6., 0.],
                    inv_mass: 1.,
                    ..Default::default()
                },
            );
            let child = w.spawn((
                Transform(Pose {
                    rotation: Quat::from_axis_angle(Vec3::Z, angle),
                    ..Pose::IDENTITY
                }),
                Collider::new(Shape::Box {
                    half: Vec3::new(4., 0.1, 0.1),
                }),
            ));
            w.set_parent(child, Some(root)).unwrap();
            (root, child)
        });
        sim.step(1);
        sim.edit(|w| {
            let r = w
                .capability::<Physics3D>()
                .state
                .0
                .get(child.index)
                .unwrap()
                .body
                .radius;
            let pose = w.require::<Transform>(child).0;
            let (w, z) = (f64::from(pose.rotation.w), f64::from(pose.rotation.z));
            let norm = w * w + z * z;
            let (cos, sin) = ((w * w - z * z) / norm, 2. * w * z / norm);
            let side = f64::from(0.1_f32);
            for x in [-4., 4.] {
                for y in [-side, side] {
                    let dx = cos * x - sin * y;
                    let dy = sin * x + cos * y + 6.;
                    let reach = (dx * dx + dy * dy + side * side).sqrt();
                    assert!(
                        reach <= f64::from(r),
                        "child {child:?} on {root:?} at {angle} reaches {reach} beyond {r}"
                    );
                }
            }
        });
    }
}

#[test]
#[ignore = "the shallow front-side mesh witness runs hourly"]
fn mesh_retains_front_contact_past_plane() {
    let run = |previous: bool| {
        let mut sim = scene();
        let ball = sim.edit(|w| {
            no_gravity(w);
            install_shapes(w, 1., [Kind::Mesh, BALL]);
            let mesh = body(w, 0., 0., MotionKind::STATIC, circle(0.1));
            w.insert(
                mesh,
                ShapeRef {
                    table_kind: 2,
                    ordinal: 0,
                },
            );
            body(
                w,
                0.,
                if previous { 0.019 } else { -0.001 },
                MotionKind::DYNAMIC,
                circle(0.02),
            )
        });
        if previous {
            sim.step(1);
            assert_eq!(sim.world().resource::<TouchingSet>().0.len(), 1);
            sim.edit(|w| {
                w.insert(
                    ball,
                    Transform(Pose {
                        translation: Vec3::Y * -0.001,
                        ..Pose::IDENTITY
                    }),
                )
            });
        }
        sim.step(1);
        let count = sim.world().resource::<TouchingSet>().0.len();
        count
    };
    assert_eq!(run(false), 0, "fresh back-side query");
    assert_eq!(
        run(true),
        1,
        "shallow contact with an accepted front-side witness"
    );
}

/// Every tilted box of the platform-edge family meets the platform's top.
#[test]
#[ignore = "hourly: the generated platform-edge family"]
fn every_box_falling_past_a_platform_edge_meets_its_top() {
    let (scenes, failed) = crate::edge_tests::family();
    println!(
        "edge family: {} of {scenes} scenes pass",
        scenes - failed.len()
    );
    assert_eq!(scenes, 192);
    let worst = failed.iter().max_by(|a, b| a.1.total_cmp(&b.1));
    assert!(
        failed.is_empty(),
        "{} fail, deepest {worst:?}",
        failed.len()
    );
}

/// All eight authored corners lie in the root's angular bound, including
/// the final rounding of a long child rotating about an offset mass centre.
#[test]
fn child_corners_fit_the_published_angular_bound() {
    for angle in [0.43, 0.87, 1.24] {
        let mut sim = scene();
        let q = Quat::from_axis_angle(Vec3::Z, angle);
        let child = sim.edit(|w| {
            no_gravity(w);
            let root = body(w, 0., 0., MotionKind::DYNAMIC, circle(0.1));
            set(
                w,
                root,
                MassProps3D {
                    local_centre: [0., -60000., 0.],
                    inv_mass: 1.,
                    ..Default::default()
                },
            );
            let child = w.spawn((
                Transform(Pose {
                    rotation: q,
                    ..Pose::IDENTITY
                }),
                Collider::new(Shape::Box {
                    half: Vec3::new(40000., 0.125, 0.25),
                }),
            ));
            w.set_parent(child, Some(root)).unwrap();
            child
        });
        sim.step(1);
        let (z, w) = (f64::from(q.z), f64::from(q.w));
        let (c, s) = (
            (w * w - z * z) / (w * w + z * z),
            2. * z * w / (w * w + z * z),
        );
        sim.edit(|world| {
            let bound = f64::from(
                world
                    .capability::<Physics3D>()
                    .state
                    .0
                    .get(child.index)
                    .unwrap()
                    .body
                    .radius,
            );
            for x in [-40000., 40000.] {
                for y in [-0.125, 0.125] {
                    let (x, y) = (c * x - s * y, s * x + c * y + 60000.);
                    assert!(
                        (x * x + y * y + 0.25 * 0.25).sqrt() <= bound,
                        "angle {angle}"
                    );
                }
            }
        });
    }
}

/// The capsule's centre passes behind the plane while its right end is
/// still above the triangle. No contact row exists to remember that side.
#[test]
fn a_front_approach_survives_the_rim_and_a_save() {
    let mut sim = scene();
    let ball = sim.edit(|w| {
        no_gravity(w);
        let mut c = w.resource_mut::<PhysicsConfig>();
        c.substeps = 1;
        c.dt = 1. / 60.;
        c.contact_hertz = 12.;
        drop(c);
        let tri = TriMesh3D::seal(
            vec![
                Vec3::new(0., 0., -2.),
                Vec3::new(0., 0., 2.),
                Vec3::new(2., 0., 0.),
            ],
            vec![[0, 1, 2]],
        )
        .unwrap();
        w.insert_resource(Shapes3D::seal(vec![], vec![tri]).unwrap());
        let ground = body(w, 0., 0., MotionKind::STATIC, circle(0.1));
        w.insert(
            ground,
            ShapeRef {
                table_kind: 2,
                ordinal: 0,
            },
        );
        let e = body(
            w,
            -0.3,
            0.01,
            MotionKind::DYNAMIC,
            Shape::Capsule {
                radius: 0.04,
                half_height: 0.8,
            },
        );
        let mut p = w.require::<Transform>(e).0;
        p.rotation = Quat::from_axis_angle(Vec3::Z, -std::f32::consts::FRAC_PI_4);
        w.insert(e, Transform(p));
        select_sweep(w, e, true);
        velocity(w, e, 0., -3.6);
        e
    });
    sim.step(1);
    assert!(sim.world().require::<Transform>(ball).0.translation.y < 0.);
    let witness = |world: &Sim| {
        world
            .world()
            .resource::<ManifoldMetas3D>()
            .0
            .iter()
            .next()
            .map(|(key, m)| (*key, m.count, m.normal))
    };
    let saved = sim.save();
    let mut loaded = Sim::load::<Scene>(&saved).unwrap();
    assert_eq!(loaded.save(), saved);
    assert_eq!(witness(&sim), witness(&loaded));
    let first = witness(&loaded);
    let triangle = Part::triangle([
        Vec3::new(0., 0., -2.),
        Vec3::new(0., 0., 2.),
        Vec3::new(2., 0., 0.),
    ]);
    let capsule = Part::rounded(vec![Vec3::Y * -0.8, Vec3::Y * 0.8], 0.04);
    let clearance = |world: &Sim| {
        let pose = world.world().require::<Transform>(ball).0;
        witness::separation(&capsule.placed(pose), &triangle, false).0
    };
    let mut least = clearance(&sim);
    assert!(
        least > 0.005,
        "the resumed flight must begin clear: {least}"
    );
    for tick in 2..=12 {
        sim.step(1);
        loaded.step(1);
        let gap = clearance(&sim);
        assert!(gap >= -0.005, "tick {tick}: capsule gap {gap}");
        least = least.min(gap);
        assert_eq!(sim.save(), loaded.save(), "tick {tick}");
    }
    assert!(least <= 0.005, "capsule never approached the rim: {least}");
    assert_eq!(
        first.map(|(_, count, normal)| (count, normal)),
        Some((0, [0., 1., 0.]))
    );
    let mut leaving = Sim::load::<Scene>(&saved).unwrap();
    leaving.edit(|w| velocity(w, ball, -120., 0.));
    leaving.step(1);
    assert!(leaving.world().resource::<ManifoldMetas3D>().0.is_empty());
}
