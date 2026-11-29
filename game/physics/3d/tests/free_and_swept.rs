//! Small spatial scenes with independent geometric or mechanical oracles.
use exact_game_core::math::{Quat, Vec3};
use exact_game_core::*;
use exact_game_physics_3d::{self as p, BodyDef, BodyShape, Motion, Shape, Velocity3D};

fn at(x: f32, y: f32, z: f32) -> math::Pose {
    math::Pose {
        translation: Vec3::new(x, y, z),
        ..math::Pose::IDENTITY
    }
}

struct Tank;
impl Game for Tank {
    type Args = ();
    fn registration() -> Registration {
        p::register(Registration::new().hz(60))
    }
    fn setup(w: &mut World, _: &()) {
        p::initialize(w, Some(p::Limits::sized(64, 512, 16)));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        p::step(w).unwrap();
    }
}
fn tank() -> Sim {
    Sim::new::<Tank>((), 1, Identity::default()).unwrap()
}
fn box_shape(x: f32, y: f32, z: f32) -> BodyShape {
    BodyShape::new(Shape::Box {
        half: Vec3::new(x, y, z),
    })
}
fn sphere(radius: f32) -> BodyShape {
    BodyShape::new(Shape::Sphere { radius })
}
fn pos(sim: &Sim, e: Entity) -> Vec3 {
    sim.world().require::<Transform>(e).0.translation
}
fn vel(sim: &Sim, e: Entity) -> Vec3 {
    let [x, y, z] = sim.world().require::<Velocity3D>(e).linear;
    Vec3::new(x, y, z)
}
fn slab(w: &mut World) -> Entity {
    p::spawn_body(
        w,
        BodyDef::new(Motion::Static, at(0., -0.025, 0.)),
        &[box_shape(10., 0.025, 10.)],
    )
    .unwrap()
}
fn fast(w: &mut World, at: math::Pose, speed: Vec3, shape: BodyShape) -> Entity {
    let mut d = BodyDef::new(Motion::Dynamic, at);
    d.swept = true;
    d.gravity_scale = 0.;
    d.linear_velocity = speed;
    d.material.restitution = 0.;
    p::spawn_body(w, d, &[shape]).unwrap()
}

#[test]
fn fast_mail_cannot_cross_a_five_centimetre_deck() {
    for speed in [32., 120., 480., 960.] {
        for (shape, half) in [
            (sphere(0.1), 0.1),
            (box_shape(0.09, 0.12, 0.16), 0.12),
            (
                BodyShape::new(Shape::Capsule {
                    radius: 0.09,
                    half_height: 0.13,
                }),
                0.22,
            ),
        ] {
            let mut sim = tank();
            let e = sim.edit(|w| {
                slab(w);
                fast(w, at(0., 1., 0.), Vec3::new(0., -speed, 0.), shape)
            });
            for _ in 0..12 {
                sim.step(1);
                assert!(
                    pos(&sim, e).y >= half - 0.012,
                    "crossed deck, speed={speed}, half={half}, tick={:?}, centre={:?}",
                    sim.tick(),
                    pos(&sim, e)
                );
            }
        }
    }
}

#[test]
fn swept_fast_bodies_cannot_exchange_sides() {
    let mut sim = tank();
    let (left, right) = sim.edit(|w| {
        (
            fast(w, at(-1., 0., 0.), Vec3::X * 240., sphere(0.12)),
            fast(w, at(1., 0., 0.), -Vec3::X * 240., sphere(0.12)),
        )
    });
    sim.step(1);
    assert!(
        pos(&sim, left).x + 0.23 <= pos(&sim, right).x,
        "balls passed through one another: {:?} {:?}",
        pos(&sim, left),
        pos(&sim, right)
    );
    let energy = vel(&sim, left).length_squared() + vel(&sim, right).length_squared();
    assert!(
        energy <= 2. * 240. * 240. * 1.001,
        "kinetic energy rose: {energy}"
    );
}

#[test]
fn swept_parcel_and_a_crossing_gate_do_not_pass_through() {
    let mut sim = tank();
    let (gate, ball) = sim.edit(|w| {
        let gate = p::spawn_body(
            w,
            BodyDef::new(Motion::Kinematic, at(-1., 0., 0.)),
            &[box_shape(0.03, 1., 1.)],
        )
        .unwrap();
        let ball = fast(w, at(0., 0., 0.), Vec3::ZERO, sphere(0.1));
        p::move_kinematic(w, gate, p::KinematicMotion::Pose(at(1., 0., 0.))).unwrap();
        (gate, ball)
    });
    sim.step(1);
    assert!(
        pos(&sim, ball).x >= pos(&sim, gate).x + 0.12,
        "gate {:?} crossed parcel {:?}",
        pos(&sim, gate),
        pos(&sim, ball)
    );
}

#[test]
fn stack_never_sinks_through_its_quay() {
    for count in [2, 16] {
        let mut sim = tank();
        let boxes = sim.edit(|w| {
            slab(w);
            (0..count)
                .map(|i| {
                    p::spawn_body(
                        w,
                        BodyDef::new(Motion::Dynamic, at(0., 0.2 + 0.4 * i as f32, 0.)),
                        &[box_shape(0.25, 0.2, 0.25)],
                    )
                    .unwrap()
                })
                .collect::<Vec<_>>()
        });
        for t in 1..=3000 {
            sim.step(1);
            for &e in &boxes {
                assert!(
                    pos(&sim, e).y >= 0.175,
                    "{count}-high stack sank, tick {t}: {:?}",
                    pos(&sim, e)
                );
            }
        }
    }
}

#[test]
fn an_inelastic_drop_never_gains_more_than_a_substep_of_energy() {
    let mut sim = tank();
    let (ball, g) = sim.edit(|w| {
        slab(w);
        let mut d = BodyDef::new(Motion::Dynamic, at(0., 3., 0.));
        d.material.restitution = 0.;
        let e = p::spawn_body(w, d, &[sphere(0.20)]).unwrap();
        (e, -w.resource::<p::Gravity3D>().acceleration[1])
    });
    let mut previous = 3. * g;
    for t in 1..=1000 {
        sim.step(1);
        let energy = g * pos(&sim, ball).y + 0.5 * vel(&sim, ball).length_squared();
        // Solver slop permits a small recovery in potential energy after contact.
        assert!(
            energy <= previous + 0.01 * g && energy <= 3.01 * g,
            "tick {t}: {previous} -> {energy}"
        );
        previous = energy;
    }
}

#[test]
fn ray_finds_rotated_offset_part_before_and_after_load() {
    let mut sim = tank();
    let owner = sim.edit(|w| {
        let mut d = BodyDef::new(Motion::Static, at(1., 0., 2.));
        d.pose.rotation = Quat::from_axis_angle(Vec3::Y, core::f32::consts::FRAC_PI_2);
        let mut end = box_shape(0.25, 0.25, 0.25);
        end.pose = at(2., 0., 0.);
        p::spawn_body(w, d, &[sphere(0.20), end]).unwrap()
    });
    let query = |sim: &mut Sim| {
        sim.edit(|w| {
            p::ray_first(w, Vec3::new(1., 2., 0.), -Vec3::Y, 4., p::QueryFilter::ALL)
                .unwrap()
                .map(|h| h.body.to_entity())
        })
    };
    assert_eq!(query(&mut sim), Some(owner));
    let mut other = Sim::load::<Tank>(&sim.save()).unwrap();
    assert_eq!(query(&mut other), Some(owner));
    sim.step(1);
    other.step(1);
    assert_eq!(other.hash(), sim.hash());
}

#[test]
fn a_distance_joint_holds_a_swinging_load_without_creating_energy() {
    let mut sim = tank();
    let (bob, g) = sim.edit(|w| {
        let pivot = p::spawn_body(
            w,
            BodyDef::new(Motion::Static, at(0., 0., 0.)),
            &[sphere(0.05)],
        )
        .unwrap();
        let mut d = BodyDef::new(Motion::Dynamic, at(1.5, 0., 0.));
        d.sleep_allowed = false;
        let bob = p::spawn_body(w, d, &[sphere(0.1)]).unwrap();
        p::spawn_joint(w, p::JointDef::distance(pivot, bob, 1.5)).unwrap();
        (bob, -w.resource::<p::Gravity3D>().acceleration[1])
    });
    for t in 1..=3600 {
        sim.step(1);
        let centre = pos(&sim, bob);
        let energy = 0.5 * vel(&sim, bob).length_squared() + g * centre.y;
        assert!(
            (centre.length() - 1.5).abs() < 0.025,
            "rope stretched at {t}, p={centre:?}"
        );
        assert!(
            energy <= 0.10 * g,
            "pendulum gained a tenth of a metre in head at {t}, energy/m={energy}"
        );
    }
}

#[test]
fn rotating_gate_strikes_a_stationary_swept_parcel() {
    let mut sim = tank();
    let e = sim.edit(|w| {
        let mut initial = at(0., 0., 0.);
        initial.rotation = Quat::from_axis_angle(Vec3::Y, -0.65);
        let gate = p::spawn_body(
            w,
            BodyDef::new(Motion::Kinematic, initial),
            &[box_shape(2., 0.10, 0.03)],
        )
        .unwrap();
        let mut target = initial;
        target.rotation = Quat::from_axis_angle(Vec3::Y, 0.65);
        let e = fast(w, at(1.7, 0., 0.), Vec3::ZERO, sphere(0.08));
        p::move_kinematic(w, gate, p::KinematicMotion::Pose(target)).unwrap();
        e
    });
    sim.step(1);
    assert!(
        vel(&sim, e).length() > 0.1,
        "the gate swept through the untouched ball at {:?}",
        pos(&sim, e)
    );
}

#[test]
fn a_swept_offset_part_cannot_pass_through_a_pier_edge() {
    for side in [-1., 1.] {
        let mut sim = tank();
        let e = sim.edit(|w| {
            p::spawn_body(
                w,
                BodyDef::new(Motion::Static, at(side, 0., 0.)),
                &[box_shape(0.2, 0.5, 0.025)],
            )
            .unwrap();
            let mut foot = sphere(0.12);
            foot.pose = at(side, 0., 0.);
            let mut d = BodyDef::new(Motion::Dynamic, at(0., 0., -1.));
            d.gravity_scale = 0.;
            d.linear_velocity = Vec3::Z * 240.;
            d.swept = true;
            p::spawn_body(w, d, &[sphere(0.15), foot]).unwrap()
        });
        sim.step(1);
        let pose = sim.world().require::<Transform>(e).0;
        let foot = pose.transform(Vec3::new(side, 0., 0.));
        assert!(
            foot.z < 0.14 || (foot.x - side).abs() > 0.31,
            "offset part crossed the pier at {foot:?}"
        );
    }
}

#[test]
fn a_resting_stack_preserves_the_order_and_separation_of_its_layers() {
    let mut sim = tank();
    let boxes = sim.edit(|w| {
        slab(w);
        (0..16)
            .map(|i| {
                p::spawn_body(
                    w,
                    BodyDef::new(Motion::Dynamic, at(0., 0.2 + 0.4 * i as f32, 0.)),
                    &[box_shape(0.40, 0.2, 0.40)],
                )
                .unwrap()
            })
            .collect::<Vec<_>>()
    });
    for t in 1..=3000 {
        sim.step(1);
        for pair in boxes.windows(2) {
            let lower = pos(&sim, pair[0]);
            let upper = pos(&sim, pair[1]);
            if (lower.x - upper.x).abs() < 0.1 && (lower.z - upper.z).abs() < 0.1 {
                assert!(
                    upper.y - lower.y > 0.35,
                    "layers merged at {t}: {lower:?}, {upper:?}"
                );
            }
        }
    }
}

#[test]
fn grazing_mail_hits_only_inside_the_sum_of_radii() {
    for speed in [120., 384., 1024.] {
        for offset in [0., 0.18, 0.27, 0.33, 0.50] {
            let mut sim = tank();
            let ball = sim.edit(|w| {
                p::spawn_body(
                    w,
                    BodyDef::new(Motion::Static, at(0., 0., 0.)),
                    &[sphere(0.15)],
                )
                .unwrap();
                fast(w, at(-1., offset, 0.), Vec3::X * speed, sphere(0.15))
            });
            sim.step(1);
            let impact = sim.world().resource::<p::Impacts>().len();
            assert_eq!(
                impact > 0,
                offset < 0.30,
                "speed={speed} offset={offset}: {:?} impacts={impact}",
                pos(&sim, ball)
            );
            assert!(vel(&sim, ball).length() <= speed * 1.001);
        }
    }
}

#[test]
fn revolving_gate_covers_the_arc_between_substep_endpoints() {
    for (start, end) in [(-0.18, 1.12), (-0.39, 0.91), (-0.65, 0.65)] {
        let mut sim = tank();
        let ball = sim.edit(|w| {
            let mut from = at(0., 0., 0.);
            from.rotation = Quat::from_axis_angle(Vec3::Y, start);
            let d = BodyDef::new(Motion::Kinematic, from);
            let gate = p::spawn_body(w, d, &[box_shape(2., 0.1, 0.015)]).unwrap();
            let mut to = from;
            to.rotation = Quat::from_axis_angle(Vec3::Y, end);
            let e = fast(w, at(1.7, 0., 0.), Vec3::ZERO, sphere(0.04));
            p::move_kinematic(w, gate, p::KinematicMotion::Pose(to)).unwrap();
            e
        });
        sim.step(1);
        assert!(
            vel(&sim, ball).length() > 0.1,
            "{start} to {end}: rotating gate passed through {:?}",
            pos(&sim, ball)
        );
    }
}

#[test]
fn removing_a_quay_wakes_its_sleeping_cargo() {
    let mut sim = tank();
    let (quay, ball) = sim.edit(|w| {
        let quay = slab(w);
        let ball = p::spawn_body(
            w,
            BodyDef::new(Motion::Dynamic, at(0., 0.2, 0.)),
            &[sphere(0.2)],
        )
        .unwrap();
        (quay, ball)
    });
    sim.step(180);
    assert!(sim.edit(|w| p::is_asleep(w, ball).unwrap()));
    sim.edit(|w| p::remove_body(w, quay).unwrap());
    let mut cold = Sim::load::<Tank>(&sim.save()).unwrap();
    sim.step(30);
    cold.step(30);
    assert_eq!(
        sim.hash(),
        cold.hash(),
        "removing sleeping support before a save"
    );
    assert!(
        pos(&sim, ball).y < -0.8,
        "cargo still hanging at {:?}",
        pos(&sim, ball)
    );
}

#[test]
fn an_oblique_collision_preserves_momentum_and_cannot_add_energy() {
    for speed in [4., 40., 400.] {
        for miss in [0., 0.12, 0.45] {
            for swept in [false, true] {
                let mut sim = tank();
                let (a, b) = sim.edit(|w| {
                    let make = |w: &mut World, x, y, v| {
                        let mut d = BodyDef::new(Motion::Dynamic, at(x, y, 0.));
                        d.swept = swept;
                        d.linear_velocity = Vec3::X * v;
                        d.linear_damping = 0.;
                        d.angular_damping = 0.;
                        d.gravity_scale = 0.;
                        d.material.restitution = 1.;
                        d.material.friction = 0.;
                        p::spawn_body(w, d, &[sphere(0.25)]).unwrap()
                    };
                    (make(w, -0.52, 0., speed), make(w, 0.52, miss, -0.6 * speed))
                });
                for t in 1..=25 {
                    sim.step(1);
                    let u = vel(&sim, a);
                    let v = vel(&sim, b);
                    let discrepancy = (u + v - Vec3::X * (0.4 * speed)).length();
                    assert!(
                        discrepancy < speed * 0.002,
                        "{speed} {miss} swept={swept} t={t} momentum error {discrepancy}"
                    );
                    let ratio = (u.length_squared() + v.length_squared()) / (1.36 * speed * speed);
                    assert!(
                        ratio <= 1.005,
                        "{speed} {miss} swept={swept} t={t} energy ratio {ratio}"
                    );
                }
            }
        }
    }
}

#[test]
fn predicted_kinematic_pose_does_not_add_a_second_tick_of_drive() {
    let mut sim = tank();
    let gate = sim.edit(|w| {
        let e = p::spawn_body(
            w,
            BodyDef::new(Motion::Kinematic, at(0., 0., 0.)),
            &[sphere(0.2)],
        )
        .unwrap();
        p::move_kinematic(w, e, p::KinematicMotion::Pose(at(1., 2., 3.))).unwrap();
        e
    });
    let mut cold = Sim::load::<Tank>(&sim.save()).unwrap();
    for t in 1..=60 {
        sim.step(1);
        cold.step(1);
        assert_eq!(
            pos(&sim, gate),
            Vec3::new(1., 2., 3.),
            "unexpected motion at {t}"
        );
        assert_eq!(sim.hash(), cold.hash(), "pending kinematic step {t}");
    }
}

#[test]
fn the_centre_of_a_freely_spinning_offset_sphere_travels_in_a_straight_line() {
    let mut sim = tank();
    let e = sim.edit(|w| {
        let mut ball = sphere(0.25);
        ball.pose = at(1., 0., 0.);
        let mut d = BodyDef::new(Motion::Dynamic, at(0., 0., 0.));
        d.angular_velocity = Vec3::Y * 3.;
        d.gravity_scale = 0.;
        d.linear_damping = 0.;
        d.angular_damping = 0.;
        p::spawn_body(w, d, &[ball]).unwrap()
    });
    let centre = |sim: &Sim| sim.world().require::<Transform>(e).0.transform(Vec3::X);
    let a = centre(&sim);
    sim.step(30);
    let middle = centre(&sim);
    sim.step(30);
    let end = centre(&sim);
    assert!(
        (middle - (a + end) * 0.5).length() < 0.005,
        "centre follows a curve without a force: {a:?} -> {middle:?} -> {end:?}"
    );
}

#[test]
fn a_rebounding_swept_parcel_stays_between_two_closed_gates() {
    for speed in [12., 60., 240., 960.] {
        let mut sim = tank();
        let e = sim.edit(|w| {
            for x in [-0.52, 0.52] {
                let mut wall = BodyDef::new(Motion::Static, at(x, 0., 0.));
                wall.material.restitution = 1.;
                p::spawn_body(w, wall, &[box_shape(0.02, 1., 1.)]).unwrap();
            }
            let mut d = BodyDef::new(Motion::Dynamic, at(0., 0., 0.));
            d.swept = true;
            d.gravity_scale = 0.;
            d.material.restitution = 1.;
            d.linear_damping = 0.;
            d.linear_velocity = Vec3::X * speed;
            p::spawn_body(w, d, &[sphere(0.1)]).unwrap()
        });
        for t in 1..=240 {
            sim.step(1);
            let v = vel(&sim, e);
            assert!(
                pos(&sim, e).x.abs() < 0.414,
                "speed {speed}, escaped at {t}: {:?} {v:?}",
                pos(&sim, e)
            );
            assert!(
                v.length() <= speed * 1.002,
                "speed {speed}, gained energy at {t}: {v:?}"
            );
        }
    }
}

fn cube_hull(x: f32, y: f32, z: f32) -> p::ConvexHull3D {
    let points = [
        [-x, -y, -z],
        [x, -y, -z],
        [x, y, -z],
        [-x, y, -z],
        [-x, -y, z],
        [x, -y, z],
        [x, y, z],
        [-x, y, z],
    ];
    let faces = [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 4, 7, 3],
        [1, 2, 6, 5],
        [3, 7, 6, 2],
        [0, 1, 5, 4],
    ];
    p::ConvexHull3D::seal(
        points.map(|[x, y, z]| Vec3::new(x, y, z)).to_vec(),
        faces.map(|f| f.to_vec()).to_vec(),
    )
    .unwrap()
}

#[test]
fn swept_mail_hits_a_sealed_hull_and_a_triangle_seam() {
    for mesh in [false, true] {
        for (x, z) in [(0., 0.), (0., 0.04), (-0.35, 0.4)] {
            for moving_hull in [false, true] {
                let mut sim = tank();
                let e = sim.edit(|w| {
                    let verts = [[-2., 0., -2.], [-2., 0., 2.], [2., 0., 2.], [2., 0., -2.]];
                    let plate = p::TriMesh3D::seal(
                        verts.map(|[x, y, z]| Vec3::new(x, y, z)).to_vec(),
                        vec![[0, 1, 2], [0, 2, 3]],
                    )
                    .unwrap();
                    let table = p::Shapes3D::seal(
                        vec![cube_hull(2., 0.025, 2.), cube_hull(0.12, 0.12, 0.12)],
                        vec![plate],
                    )
                    .unwrap();
                    w.insert_resource(table);
                    let source = if mesh {
                        p::ShapeSource::terrain(0)
                    } else {
                        p::ShapeSource::convex(0)
                    };
                    p::spawn_body(
                        w,
                        BodyDef::new(Motion::Static, at(0., 0., 0.)),
                        &[BodyShape::new(source)],
                    )
                    .unwrap();
                    let cargo = if moving_hull {
                        BodyShape::new(p::ShapeSource::convex(1))
                    } else {
                        sphere(0.12)
                    };
                    fast(w, at(x, 1., z), -Vec3::Y * 240., cargo)
                });
                sim.step(1);
                assert!(
                    pos(&sim, e).y >= 0.105,
                    "mesh {mesh} moving hull {moving_hull} at {x},{z}: passed through at {:?}",
                    pos(&sim, e)
                );
            }
        }
    }
}

#[test]
fn restitution_cannot_add_energy_at_an_oblique_box_corner() {
    for speed in [6., 60., 240.] {
        for angle in [0.1, 0.6, 1.2] {
            for swept in [false, true] {
                let mut sim = tank();
                let e = sim.edit(|w| {
                    let mut wall = BodyDef::new(Motion::Static, at(0., 0., 0.));
                    wall.material.restitution = 1.;
                    wall.material.friction = 0.;
                    p::spawn_body(w, wall, &[box_shape(0.025, 2., 2.)]).unwrap();
                    let mut d = BodyDef::new(Motion::Dynamic, at(-0.5, 0., 0.));
                    d.pose.rotation = Quat::from_axis_angle(Vec3::Z, angle);
                    d.swept = swept;
                    d.gravity_scale = 0.;
                    d.linear_damping = 0.;
                    d.angular_damping = 0.;
                    d.material.restitution = 1.;
                    d.material.friction = 0.;
                    d.linear_velocity = Vec3::X * speed;
                    p::spawn_body(w, d, &[box_shape(0.2, 0.2, 0.2)]).unwrap()
                });
                for t in 1..=20 {
                    sim.step(1);
                    let v = vel(&sim, e);
                    let [x, y, z] = sim.world().require::<Velocity3D>(e).angular;
                    // Uniform cube: all three moments of inertia per mass are side squared / 6.
                    let ratio = (v.length_squared() + 0.4 * 0.4 / 6. * (x * x + y * y + z * z))
                        / (speed * speed);
                    assert!(
                        ratio <= 1.02,
                        "speed {speed}, angle {angle}, swept {swept}, t {t}: energy ratio {ratio}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_landing_reports_a_contact_and_only_a_swept_landing_reports_a_strike() {
    for swept in [true, false] {
        let mut sim = tank();
        let ball = sim.edit(|w| {
            slab(w);
            let mut d = BodyDef::new(Motion::Dynamic, at(0., 1., 0.));
            d.material.restitution = 0.;
            d.swept = swept;
            p::spawn_body(w, d, &[sphere(0.20)]).unwrap()
        });
        let mut strikes = Vec::new();
        let mut began = 0;
        for t in 1..=300 {
            sim.step(1);
            let w = sim.world();
            for i in w.resource::<p::Impacts>().iter() {
                strikes.push((t, i.impulse));
            }
            began += w
                .resource::<p::PublishedContacts>()
                .0
                .iter()
                .filter(|e| e.phase == p::Phase::Began)
                .count();
        }
        assert_eq!(began, 1, "swept {swept}, centre {:?}", pos(&sim, ball));
        assert_eq!(
            strikes.len(),
            usize::from(swept),
            "swept {swept}, strikes {strikes:?}"
        );
    }
}

#[test]
fn a_tetrahedral_pier_answers_queries_on_its_sloping_face() {
    let mut sim = tank();
    let e = sim.edit(|w| {
        let hull = p::ConvexHull3D::seal(
            vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z],
            vec![vec![0, 2, 1], vec![0, 1, 3], vec![0, 3, 2], vec![1, 2, 3]],
        )
        .unwrap();
        w.insert_resource(p::Shapes3D::seal(vec![hull], vec![]).unwrap());
        p::spawn_body(
            w,
            BodyDef::new(Motion::Static, at(0., 0., 0.)),
            &[BodyShape::new(p::ShapeSource::convex(0))],
        )
        .unwrap()
    });
    sim.step(1);
    for (x, z) in [(0.05, 0.05), (0.6, 0.2), (0.8, 0.7)] {
        sim.edit(|w| {
            let pt = Vec3::new(x, 2., z);
            let hit = p::ray_first(w, pt, -Vec3::Y, 3., p::QueryFilter::ALL).unwrap();
            if x + z < 1. {
                let h = hit.expect("ray onto tetrahedron");
                assert_eq!(h.body.to_entity(), e);
                assert!(
                    (h.distance - (1. + x + z)).abs() < 0.005,
                    "x{x} z{z}: {h:?}"
                );
            } else {
                assert!(hit.is_none(), "ray outside the triangle: {hit:?}");
            }
        });
    }
}

#[test]
fn swept_parcel_misses_the_empty_half_of_a_triangle() {
    for (x, z, hit) in [
        (0.25, 0.25, true),
        (0.75, 0.75, false),
        (0.55, 0.55, false),
        (0.52, 0.52, true),
    ] {
        let mut sim = tank();
        let ball = sim.edit(|w| {
            let mesh =
                p::TriMesh3D::seal(vec![Vec3::ZERO, Vec3::Z, Vec3::X], vec![[0, 1, 2]]).unwrap();
            w.insert_resource(p::Shapes3D::seal(vec![], vec![mesh]).unwrap());
            p::spawn_body(
                w,
                BodyDef::new(Motion::Static, at(0., 0., 0.)),
                &[BodyShape::new(p::ShapeSource::terrain(0))],
            )
            .unwrap();
            fast(w, at(x, 1., z), -Vec3::Y * 240., sphere(0.04))
        });
        sim.step(1);
        assert_eq!(
            !sim.world().resource::<p::Impacts>().is_empty(),
            hit,
            "{x},{z}, {:?}",
            pos(&sim, ball)
        );
    }
}

#[test]
fn changing_the_speed_of_a_ray_keeps_its_metric_distance() {
    let mut sim = tank();
    sim.edit(|w| {
        slab(w);
        for factor in [0.1, 1., 10., 1000.] {
            let h = p::ray_first(
                w,
                Vec3::new(0., 2., 0.),
                -Vec3::Y * factor,
                3.,
                p::QueryFilter::ALL,
            )
            .unwrap()
            .unwrap();
            assert!(
                (h.distance - 2.).abs() < 0.001,
                "direction norm {factor}: {h:?}"
            );
        }
    });
}

#[test]
fn a_spinning_free_cube_has_no_secular_energy_gain() {
    let mut sim = tank();
    let e = sim.edit(|w| {
        let mut d = BodyDef::new(Motion::Dynamic, at(0., 0., 0.));
        d.gravity_scale = 0.;
        d.angular_velocity = Vec3::new(2., 3., 7.);
        d.angular_damping = 0.;
        p::spawn_body(w, d, &[box_shape(0.2, 0.2, 0.2)]).unwrap()
    });
    for _ in 0..600 {
        sim.step(10);
        let [x, y, z] = sim.world().require::<Velocity3D>(e).angular;
        assert!(
            ((x * x + y * y + z * z) / 62. - 1.).abs() < 0.002,
            "free cube spin changed: {x},{y},{z}"
        );
    }
}

#[test]
fn a_gate_leaves_a_parcel_outside_its_arc_untouched() {
    for z in [-1.45, 1.45] {
        let mut sim = tank();
        let ball = sim.edit(|w| {
            let mut from = at(0., 0., 0.);
            from.rotation = Quat::from_axis_angle(Vec3::Y, -0.65);
            let gate = p::spawn_body(
                w,
                BodyDef::new(Motion::Kinematic, from),
                &[box_shape(2., 0.10, 0.03)],
            )
            .unwrap();
            let e = fast(w, at(1.4, 0., z), Vec3::ZERO, sphere(0.04));
            let mut to = from;
            to.rotation = Quat::from_axis_angle(Vec3::Y, 0.65);
            p::move_kinematic(w, gate, p::KinematicMotion::Pose(to)).unwrap();
            e
        });
        sim.step(1);
        assert_eq!(
            vel(&sim, ball),
            Vec3::ZERO,
            "spurious strike outside the gate arc at z={z}"
        );
    }
}

#[test]
fn a_fully_elastic_head_on_strike_returns_its_normal_speed() {
    for swept in [true, false] {
        let mut sim = tank();
        let ball = sim.edit(|w| {
            let mut wall = BodyDef::new(Motion::Static, at(0., 0., 0.));
            wall.material.restitution = 1.;
            wall.material.friction = 0.;
            p::spawn_body(w, wall, &[box_shape(0.1, 1., 1.)]).unwrap();
            let mut ball = BodyDef::new(Motion::Dynamic, at(-0.75, 0., 0.));
            ball.swept = swept;
            ball.gravity_scale = 0.;
            ball.material.restitution = 1.;
            ball.material.friction = 0.;
            ball.linear_velocity = Vec3::X * 12.;
            ball.linear_damping = 0.;
            p::spawn_body(w, ball, &[sphere(0.12)]).unwrap()
        });
        sim.step(12);
        assert!(
            (vel(&sim, ball).x + 12.).abs() < 0.24,
            "swept {swept} bounced at {:?}, position {:?}",
            vel(&sim, ball),
            pos(&sim, ball)
        );
    }
}

#[test]
fn carrying_a_collision_with_the_current_preserves_relative_motion() {
    let collision = |drift: Vec3| {
        let mut sim = tank();
        let (a, b) = sim.edit(|w| {
            (
                fast(w, at(-1., 0., 0.), drift + Vec3::X * 120., sphere(0.2)),
                fast(w, at(1., 0.15, 0.), drift - Vec3::X * 120., sphere(0.2)),
            )
        });
        sim.step(1);
        (pos(&sim, a) - pos(&sim, b), vel(&sim, a) - vel(&sim, b))
    };
    let still = collision(Vec3::ZERO);
    for drift in [Vec3::Z * 120., Vec3::X * 100., Vec3::new(10., 25., -60.)] {
        let moving = collision(drift);
        assert!(
            (moving.0 - still.0).length() < 0.01,
            "drift {drift:?} changed relative position: {still:?} -> {moving:?}"
        );
        assert!(
            (moving.1 - still.1).length() < 0.5,
            "drift {drift:?} changed relative velocity: {still:?} -> {moving:?}"
        );
    }
}
