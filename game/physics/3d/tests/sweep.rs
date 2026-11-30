mod common;
use common::*;
fn swept(w: &mut World, e: Entity) {
    let mut r = *w.require::<RigidBody3D>(e);
    r.ccd_mode = CcdMode::SWEPT;
    set(w, e, r);
}
fn fast(w: &mut World) {
    no_gravity(w);
    let mut c = w.resource_mut::<PhysicsConfig>();
    c.substeps = 1;
    c.contact_hertz = 12.;
}
fn moving_wall(cap: u32) -> (Sim, Entity, Entity, Entity) {
    let mut sim = scene();
    let (b, wall, other) = sim.edit(|w| {
        fast(w);
        w.resource_mut::<Limits>().max_ccd_advances = cap;
        let b = body(w, 0., 0., 2, circle(0.05));
        swept(w, b);
        velocity(w, b, 120., 0.);
        let wall = body(w, 2.2, 0., 1, block(0.01, 2.));
        let mut pose = w.require::<Transform>(wall).0;
        pose.translation.x -= 0.5;
        w.insert(wall, KinematicTarget { active: 1, pose });
        let other = body(w, 0., 20., 2, circle(0.2));
        velocity(w, other, 6., 0.);
        (b, wall, other)
    });
    (sim, b, wall, other)
}
#[test]
fn seeded_tight_leaf_misses_moving_wall() {
    let (mut sim, b, wall, _) = moving_wall(16);
    let before = sim.save();
    sim.step(1);
    let start = Sim::load::<Scene>(&before).unwrap();
    let tight = start
        .world()
        .get::<Transform>(wall)
        .unwrap()
        .0
        .translation
        .x
        - 0.01;
    let travel = start.world().get::<Velocity3D>(b).unwrap().linear[0]
        * start.world().resource::<PhysicsConfig>().dt;
    assert!(travel + 0.05 < tight);
    let impacts = sim.world().resource::<Impacts>().clone();
    assert_eq!(impacts.as_slice().len(), 1);
    let expected = Impacts::new(vec![Impact {
        substep: 0,
        toi_bits: 1062937296,
        low: EntityKey::from_entity(b),
        high: EntityKey::from_entity(wall),
        normal: [1., 0., 0.],
        impulse: 150.,
        ..Default::default()
    }])
    .unwrap();
    let encode = |batch: &Impacts| {
        use exact_game_data::{Data, Writer};
        let mut w = Writer::new();
        batch.encode(&mut w);
        w.into_bytes()
    };
    assert_eq!(encode(&impacts), encode(&expected));
    assert!(
        sim.world().get::<Transform>(b).unwrap().0.translation.x
            <= sim.world().get::<Transform>(wall).unwrap().0.translation.x - 0.059
    );
    let mut twin = Sim::load::<Scene>(&before).unwrap();
    twin.step(1);
    assert_eq!(twin.save(), sim.save());
}
#[test]
fn cap_clamps_one_trajectory_in_blocker_frame() {
    let (mut sim, b, wall, other) = moving_wall(0);
    sim.step(1);
    assert_eq!(sim.world().resource::<SolverDiagnostics>().clamped_ccd, 1);
    assert!(sim.world().resource::<Impacts>().as_slice().is_empty());
    assert!(
        sim.world().get::<Transform>(b).unwrap().0.translation.x
            < sim.world().get::<Transform>(wall).unwrap().0.translation.x
    );
    assert!((sim.world().get::<Transform>(other).unwrap().0.translation.x - 0.1).abs() < 1e-6);
}
#[test]
fn a_blocked_body_still_stops_the_following_sweep() {
    let mut sim = scene();
    let (front, rear) = sim.edit(|w| {
        fast(w);
        w.resource_mut::<Limits>().max_ccd_advances = 0;
        body(w, 1., 0., 0, block(0.1, 2.));
        let front = body(w, 0., 0., 2, circle(0.2));
        let rear = body(w, -0.5, 0., 2, circle(0.2));
        for e in [front, rear] {
            swept(w, e);
            velocity(w, e, 60., 0.);
        }
        (front, rear)
    });
    sim.step(1);
    let x = |e| sim.world().get::<Transform>(e).unwrap().0.translation.x;
    assert!((x(front) - 0.7).abs() < 0.005, "{}", x(front));
    assert!((x(rear) - 0.3).abs() < 0.005, "{}", x(rear));
    assert_eq!(sim.world().resource::<SolverDiagnostics>().clamped_ccd, 2);
}

#[test]
fn two_wall_ricochet_in_one_drift() {
    let mut sim = scene();
    sim.edit(|w| {
        fast(w);
        let b = body(w, 0., 0., 2, circle(0.05));
        swept(w, b);
        velocity(w, b, 120., 0.);
        for x in [-0.55, 0.55] {
            let e = body(w, x, 0., 0, block(0.01, 1.));
            w.insert(
                e,
                Material {
                    restitution: 1.,
                    friction: 0.,
                },
            );
        }
    });
    sim.step(1);
    let impacts = sim.world().resource::<Impacts>();
    let hits = impacts.as_slice();
    assert_eq!(hits.len(), 2);
    assert!(hits[0].toi_bits < hits[1].toi_bits);
}
#[test]
fn rotating_thin_bar_has_swept_only_impact() {
    let run = |enable| {
        let mut sim = scene();
        sim.edit(|w| {
            fast(w);
            let bar = body(
                w,
                0.,
                0.,
                2,
                Shape::Box {
                    half: Vec3::new(2., 0.015, 0.015),
                },
            );
            let q = exact_game_math::Quat::from_axis_angle(Vec3::Z, -0.75);
            let mut p = w.require::<Transform>(bar).0;
            p.rotation = q;
            w.insert(bar, Transform(p));
            set(
                w,
                bar,
                Velocity3D {
                    angular: [0., 0., 90.],
                    ..Default::default()
                },
            );
            if enable {
                swept(w, bar);
            }
            body(w, 1.8, 0., 0, circle(0.05));
        });
        sim.step(1);
        let impacts = sim.world().resource::<Impacts>().as_slice().len();
        impacts
    };
    assert_eq!(run(false), 0);
    assert!(run(true) > 0);
}

#[test]
fn dividing_trajectories_clear_without_spending_an_advance() {
    let mut sim = scene();
    let moving = sim.edit(|w| {
        fast(w);
        w.resource_mut::<Limits>().max_ccd_advances = 0;
        body(w, 0., 0., 0, circle(1.));
        let b = body(w, 2.0001, 0., 2, circle(1.));
        swept(w, b);
        velocity(w, b, 3., 0.);
        b
    });
    sim.step(1);
    assert_eq!(sim.world().resource::<SolverDiagnostics>().clamped_ccd, 0);
    assert!(sim.world().resource::<Impacts>().as_slice().is_empty());
    assert!(
        (sim.world()
            .get::<Transform>(moving)
            .unwrap()
            .0
            .translation
            .x
            - 2.0501)
            .abs()
            < 1e-6
    );
}

#[path = "architecture/swept.rs"]
mod swept_trace;

#[test]
#[ignore = "the pinned swept trace runs hourly"]
fn the_pinned_swept_trace_shows_every_event() {
    let expected = include_str!("../../scripts/digests.txt")
        .lines()
        .find_map(|line| line.strip_prefix("3d "))
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|word| word.strip_prefix("0x"))
        .map(|hex| u64::from_str_radix(hex, 16).expect("swept pin is hexadecimal"))
        .expect("the swept trace has a pin for this tier");
    let digest = swept_trace::digest();
    assert_eq!(digest, expected, "swept trace");
    println!("{digest:#018x}");
}

/// A swept ball that rebounds off one hull toward a second hull its first
/// path missed meets the second in the same tick and never passes it.
#[test]
fn a_rebound_into_a_hull_the_first_path_missed_is_met() {
    let cube = ConvexHull3D::seal(
        (0..8)
            .map(|i| {
                Vec3::new(
                    (i & 1) as f32 - 0.5,
                    ((i >> 1) & 1) as f32 - 0.5,
                    ((i >> 2) & 1) as f32 - 0.5,
                )
            })
            .collect(),
        vec![
            vec![0, 4, 6, 2],
            vec![1, 3, 7, 5],
            vec![0, 1, 5, 4],
            vec![2, 6, 7, 3],
            vec![0, 2, 3, 1],
            vec![4, 5, 7, 6],
        ],
    )
    .unwrap();
    for (speed, seed) in [(120., false), (240., false), (120., true)] {
        let mut sim = scene();
        let (ball, second) = sim.edit(|w| {
            fast(w);
            w.insert_resource(Shapes3D::seal(vec![cube.clone()], vec![]).unwrap());
            let hull = |w: &mut World, at: Vec3, turn: f32| {
                let e = body(w, at.x, at.y, MotionKind::STATIC, circle(1.));
                w.insert(
                    e,
                    Transform(Pose {
                        translation: at,
                        rotation: exact_game_math::Quat::from_axis_angle(Vec3::Z, turn),
                        ..Pose::IDENTITY
                    }),
                );
                w.insert(
                    e,
                    ShapeRef {
                        table_kind: 1,
                        ordinal: 0,
                    },
                );
                w.insert(
                    e,
                    Material {
                        friction: 0.,
                        restitution: 1.,
                    },
                );
                e
            };
            // A cube turned an eighth of a turn meets the ball on a face that
            // turns it toward +Y; the second cube sits above, off its first
            // path (the seed moves it far away).
            hull(w, Vec3::new(1.2, 0., 0.), std::f32::consts::FRAC_PI_4);
            let second = if seed {
                hull(w, Vec3::new(5., 30., 0.), 0.)
            } else {
                hull(w, Vec3::new(0.75, 1.4, 0.), 0.)
            };
            let ball = body(w, 0., 0.2, MotionKind::DYNAMIC, circle(0.05));
            swept(w, ball);
            w.insert(
                ball,
                Material {
                    friction: 0.,
                    restitution: 1.,
                },
            );
            velocity(w, ball, speed, 0.);
            (ball, second)
        });
        let mut met = false;
        for _ in 0..3 {
            sim.step(1);
            let w = sim.world();
            met |= w
                .resource::<Impacts>()
                .as_slice()
                .iter()
                .any(|i| [i.low, i.high].map(EntityKey::to_entity).contains(&second));
            let p = w.require::<Transform>(ball).0.translation;
            if !seed {
                assert!(
                    p.y < 0.95,
                    "the ball passed the second cube at {speed}: {p:?}"
                );
            }
        }
        assert_eq!(met, !seed, "the second cube at {speed}, seeded {seed}");
    }
}

/// A ball of radius 0.26 moving 0.1 a substep at a post 0.52 wide, its path
/// offset by `offset` from the post's axis; frictionless. Returns the end
/// position and velocity after 30 ticks and the least distance from the
/// ball's centre to the post's box along the accepted drift: each tick's
/// path, straight to the impact the step published and straight from it to
/// the tick's end, which the end velocity must reach.
fn grazing(swept_ball: bool, offset: f32, friction: f32) -> (Vec3, Vec3, f64) {
    let mut sim = scene();
    let ball = sim.edit(|w| {
        no_gravity(w);
        let post = body(
            w,
            0.,
            0.,
            MotionKind::STATIC,
            Shape::Box {
                half: Vec3::new(0.26, 1., 0.26),
            },
        );
        w.insert(
            post,
            Material {
                friction,
                restitution: 0.,
            },
        );
        let ball = body(w, -1.5, 0., MotionKind::DYNAMIC, circle(0.26));
        w.insert(
            ball,
            Material {
                friction,
                restitution: 0.,
            },
        );
        let mut pose = w.require::<Transform>(ball).0;
        pose.translation.z = offset;
        w.insert(ball, Transform(pose));
        if swept_ball {
            swept(w, ball);
        }
        velocity(w, ball, 24., 0.);
        ball
    });
    let c = *sim.world().resource::<PhysicsConfig>();
    let (dt, h) = (f64::from(c.dt), f64::from(c.dt / c.substeps as f32));
    let clearance = |x: f64, z: f64| {
        let dx = (x.abs() - 0.26).max(0.);
        let dz = (z.abs() - 0.26).max(0.);
        dx.hypot(dz)
    };
    let along = |a: [f64; 2], b: [f64; 2]| {
        (0..=256)
            .map(|i| {
                let t = f64::from(i) / 256.;
                clearance(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)
            })
            .fold(f64::INFINITY, f64::min)
    };
    let xz = |v: Vec3| [f64::from(v.x), f64::from(v.z)];
    let state = |sim: &Sim| {
        let p = sim.world().require::<Transform>(ball).0.translation;
        let v = sim.world().require::<Velocity3D>(ball).linear;
        (xz(p), [f64::from(v[0]), f64::from(v[2])])
    };
    let mut least = f64::INFINITY;
    let (mut before, mut speed) = state(&sim);
    for _ in 0..30 {
        sim.step(1);
        let (after, next) = state(&sim);
        let first = sim
            .world()
            .resource::<Impacts>()
            .as_slice()
            .iter()
            .filter(|i| [i.low, i.high].map(EntityKey::to_entity).contains(&ball))
            .map(|i| (f64::from(i.substep) + f64::from(f32::from_bits(i.toi_bits))) * h)
            .fold(f64::INFINITY, f64::min);
        let at = match first.is_finite() {
            true => first,
            false => dt,
        };
        let hit = [0, 1].map(|k| before[k] + speed[k] * at);
        // The swept drift is two straight pieces only if the end velocity
        // carries the hit to the tick's end. The unswept control is turned by
        // rows, not impacts, and its clearance is not judged.
        let end = [0, 1].map(|k| hit[k] + next[k] * (dt - at));
        let gap = (end[0] - after[0]).hypot(end[1] - after[1]);
        assert!(
            !swept_ball || gap < 1e-4,
            "offset {offset}: the path misses its end by {gap}"
        );
        least = least.min(along(before, hit).min(along(hit, after)));
        (before, speed) = (after, next);
    }
    let p = sim.world().require::<Transform>(ball).0.translation;
    let v = sim.world().require::<Velocity3D>(ball).linear;
    (p, Vec3::new(v[0], v[1], v[2]), least)
}

/// The closed form for a frictionless grazing hit on the post's vertical
/// edge: the centre meets the edge at the ball's radius, the normal there
/// runs from the edge to the centre, and the hit removes the normal speed,
/// so the ball leaves along the tangent at `v - (v.n) n`. Returns the worst
/// speed error over the offsets and the least clearance below the radius.
fn grazing_judge(swept_ball: bool) -> (f64, f64) {
    let mut worst = (0f64, 0f64);
    for offset in [0.3f32, 0.4, 0.48, 0.5, 0.51, 0.515] {
        let (_, v, least) = grazing(swept_ball, offset, 0.);
        let dz = f64::from(offset) - 0.26;
        let nx = -(0.26f64 * 0.26 - dz * dz).sqrt() / 0.26;
        let nz = dz / 0.26;
        let expect = (24. * (1. - nx * nx), -24. * nx * nz);
        let error = (f64::from(v.x) - expect.0).hypot(f64::from(v.z) - expect.1);
        println!(
            "offset {offset} swept {swept_ball}: v ({:.4}, {:.4}) closed form ({:.4}, {:.4}), least {least:.6}",
            v.x, v.z, expect.0, expect.1
        );
        worst = (worst.0.max(error), worst.1.max(0.26 - least));
    }
    worst
}

/// A ball grazing a post's edge is deflected, not held: the swept ball
/// leaves at the closed form's velocity and never comes nearer the edge
/// than its radius less the slop. The unswept control is refused by the
/// same judge: its speculative row turns it before it reaches the edge
/// (`game/physics/awaited.toml`, `grazing_corner`).
#[test]
fn a_swept_ball_grazing_a_post_edge_leaves_at_the_closed_form() {
    let (error, sink) = grazing_judge(true);
    assert!(
        error < 1e-3 && sink < 0.005,
        "speed error {error}, sink {sink}"
    );
    let (error, _) = grazing_judge(false);
    assert!(
        error > 1.,
        "the unswept control meets the closed form: {error}"
    );
}
