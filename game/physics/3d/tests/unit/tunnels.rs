//! Generated rigid bodies and finite terrain for the material replay.
use crate::*;
use exact_game_collide::{Collider, Shape};
#[path = "../../../core/tests/shared/sweep_inputs.rs"]
mod inputs;
use exact_game_core::{Entity, Game, Identity, Input, Registration, Sim, Transform, World};
use exact_game_math::{Pose, Quat};
use inputs::*;

struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(crate::fallback_tests::common::limits()));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

fn inertia(parts: &[(Form, Pose)]) -> [f32; 6] {
    let r = parts
        .iter()
        .map(|(f, p)| f.extent() + len(d3(p.translation)))
        .fold(0.1, f64::max);
    let i = (0.4 * r * r) as f32;
    [1. / i, 1. / i, 1. / i, 0., 0., 0.]
}

fn record(case: &Case, i: usize) {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let roots: Vec<Entity> = sim.edit(|w| {
        *w.resource_mut::<Gravity3D>() = Gravity3D {
            acceleration: [case.gravity.x, case.gravity.y, case.gravity.z],
        };
        if let Some((v, t)) = &case.mesh {
            let mesh = TriMesh3D::seal(v.clone(), t.clone()).unwrap();
            w.insert_resource(Shapes3D::seal(vec![], vec![mesh]).unwrap());
            let e = w.spawn((
                Transform(Pose::IDENTITY),
                Collider::new(Shape::Sphere { radius: 1. }),
                ShapeRef {
                    table_kind: 2,
                    ordinal: 0,
                },
            ));
            set(w, e, RigidBody3D::default());
        }
        case.solids
            .iter()
            .map(|s| {
                let material = Material {
                    friction: s.friction,
                    restitution: s.restitution,
                };
                let single = s.parts.len() == 1 && s.parts[0].1 == Pose::IDENTITY;
                let root = if single {
                    w.spawn((
                        Transform(s.pose),
                        Collider::new(s.parts[0].0.shape()),
                        material,
                    ))
                } else {
                    let root = w.spawn((Transform(s.pose),));
                    for &(form, local) in &s.parts {
                        let child =
                            w.spawn((Transform(local), Collider::new(form.shape()), material));
                        w.set_parent(child, Some(root)).unwrap();
                    }
                    root
                };
                set(
                    w,
                    root,
                    RigidBody3D {
                        motion_kind: if s.dynamic {
                            MotionKind::DYNAMIC
                        } else {
                            MotionKind::STATIC
                        },
                        ccd_mode: CcdMode::SWEPT,
                        ..Default::default()
                    },
                );
                if s.dynamic {
                    set(
                        w,
                        root,
                        MassProps3D {
                            inv_mass: 1.,
                            inv_inertia: inertia(&s.parts),
                            ..Default::default()
                        },
                    );
                    set(
                        w,
                        root,
                        Velocity3D {
                            linear: [s.v.x, s.v.y, s.v.z],
                            angular: [s.w.x, s.w.y, s.w.z],
                            ..Default::default()
                        },
                    );
                }
                root
            })
            .collect()
    });
    use crate::capture::{Capture, Part, Solid as Source};
    let parts = case
        .solids
        .iter()
        .zip(&roots)
        .map(|(s, e)| {
            Source(
                e.index,
                s.pose,
                s.parts
                    .iter()
                    .map(|&(f, l)| match f {
                        Form::Box(h) => Part(2, h, l),
                        Form::Ball(r) => Part(0, [r, 0., 0.], l),
                        Form::Capsule(r, h) => Part(1, [r, h, 0.], l),
                    })
                    .collect(),
            )
        })
        .collect();
    let tris = case
        .mesh
        .iter()
        .flat_map(|(v, ts)| ts.iter().map(|t| t.map(|x| v[x as usize])))
        .collect();

    sim.edit(|w| {
        w.capability_mut::<Physics3D>().state.2.ccd.audit.record = Capture::open(i, 1, parts, tris)
    });
    for tick in 0..case.ticks {
        sim.edit(step)
            .unwrap_or_else(|error| panic!("case {i} tick {tick}: {error:?}"));
        let poses: Vec<_> = roots
            .iter()
            .map(|&e| sim.world().require::<Transform>(e).0)
            .collect();
        sim.edit(|w| {
            if let Some(c) = &mut w.capability_mut::<Physics3D>().state.2.ccd.audit.record {
                c.end(&poses);
            }
        });
    }
}

fn edge_case(d: &mut Draw) -> Case {
    let (hx, hz) = (d.range(1., 10.), d.range(0.5, 10.));
    let platform = fixed(
        Form::Box([hx as f64, 0.5, hz as f64]),
        at(Vec3::new(-hx, -0.5, 0.), Quat::IDENTITY),
    );
    let form = {
        let size = d.range(0.2, 1.);
        d.form(size)
    };
    let tilt = Quat::from_axis_angle(Vec3::Z, d.range(-1.1, 1.1));
    let yaw = Quat::from_axis_angle(Vec3::Y, d.range(0., std::f32::consts::TAU));
    let rotation = (yaw * tilt).normalize();
    let low = lowest(form, rotation);
    let y = d.range(0.01, 1.5) - low;
    let x = d.range(-0.7, 0.7);
    let v = Vec3::new(d.range(-30., 10.), -d.log(1., 90.), d.range(-5., 5.));
    let body = moving(
        form,
        at(Vec3::new(x, y, d.range(-0.4, 0.4) * hz), rotation),
        v,
        spin(d, 30.),
        d,
    );
    Case {
        solids: vec![platform, body],
        mesh: None,
        gravity: gravity(d),
        ticks: 40,
    }
}

/// Solids stored with rotations whose length is not one, by a little and by a lot.
fn skew_case(d: &mut Draw) -> Case {
    let stretch = [1e-7f32, 1e-6, 1e-5, 4e-5, 9e-5][d.pick(5)] * if d.coin() { 1. } else { -1. };
    let skew = |q: Quat| scaled(q, 1. + stretch);
    let base = [
        Quat::IDENTITY,
        Quat {
            x: 0.,
            y: 0.,
            z: 1.,
            w: 0.,
        },
        Quat::from_axis_angle(Vec3::Y, 0.7),
        // Turned over about X: the top stays at |y| = 0.5.
        Quat::from_axis_angle(Vec3::Y, 2.)
            * Quat {
                x: 1.,
                y: 0.,
                z: 0.,
                w: 0.,
            },
    ][d.pick(4)];
    let long = d.log(1., 3000.);
    let fixed_rot = skew(base);
    let platform = fixed(
        Form::Box([long as f64, 0.5, d.range(0.5, 3.) as f64]),
        at(Vec3::ZERO, fixed_rot),
    );
    let form = {
        let size = d.range(0.2, 1.);
        d.form(size)
    };
    let rotation = if d.coin() {
        skew(d.rotation())
    } else {
        Quat::IDENTITY
    };
    let x = d.range(-0.9, 0.9) * long;
    let low = lowest(form, rotation);
    // The platform's top is at |y| = 0.5 for the bases above, all of which keep Y.
    let y = 0.5 + d.range(0.05, 1.) - low;
    let v = Vec3::new(d.range(-2., 2.), -d.log(1., 60.), 0.);
    let body = moving(form, at(Vec3::new(x, y, 0.), rotation), v, spin(d, 10.), d);
    Case {
        solids: vec![platform, body],
        mesh: None,
        gravity: gravity(d),
        ticks: 30,
    }
}

/// Extents of 1e-3 to 1e5 along the axes the motion does not use.
fn extent_case(d: &mut Draw) -> Case {
    let e = |d: &mut Draw| d.log(1e-3, 1e5) as f64;
    let thick = d.log(0.01, 1.) as f64;
    let platform = fixed(
        Form::Box([e(d), thick, e(d)]),
        at(Vec3::new(0., -thick as f32, 0.), Quat::IDENTITY),
    );
    let form = match d.pick(3) {
        0 => Form::Box([e(d), d.range(0.05, 0.5) as f64, e(d)]),
        1 => Form::Ball(d.log(0.01, 1.) as f64),
        _ => Form::Capsule(d.log(0.01, 0.5) as f64, e(d)),
    };
    // A capsule lies along X, the box and ball as drawn.
    let rotation = match form {
        Form::Capsule(..) => Quat::from_axis_angle(Vec3::Z, 1.570_796_4),
        _ => Quat::IDENTITY,
    };
    let low = lowest(form, rotation);
    let y = d.range(0.01, 1.) - low;
    let v = Vec3::new(0., -d.log(0.5, 90.), 0.);
    let body = moving(form, at(Vec3::new(0., y, 0.), rotation), v, Vec3::ZERO, d);
    Case {
        solids: vec![platform, body],
        mesh: None,
        gravity: gravity(d),
        ticks: 30,
    }
}

/// Meshes: a triangle whose side axis already overlaps the solid, a
/// tessellated floor with interior edges, and slivers.
fn mesh_case(d: &mut Draw) -> Case {
    let kind = d.pick(3);
    let (vertices, triangles) = match kind {
        0 => (
            vec![
                Vec3::new(0., 0., -2.),
                Vec3::new(-4., 0., 0.),
                Vec3::new(0., 0., 2.),
            ],
            vec![[0, 1, 2]],
        ),
        1 => {
            let n = 4;
            let size = 1.5;
            let mut v = vec![];
            for i in 0..=n {
                for j in 0..=n {
                    v.push(Vec3::new(
                        (i as f32 - 2.) * size,
                        0.,
                        (j as f32 - 2.) * size,
                    ));
                }
            }
            let mut t = vec![];
            for i in 0..n {
                for j in 0..n {
                    let a = i * (n + 1) + j;
                    let (b, c, e) = (a + 1, a + n + 1, a + n + 2);
                    t.push([a, b, c]);
                    t.push([b, e, c]);
                }
            }
            (v, t)
        }
        _ => {
            // A fan of slivers 6 long and about 0.006 wide at the rim.
            let mut v = vec![Vec3::new(-3., 0., 0.)];
            let k = 16;
            for i in 0..=k {
                v.push(Vec3::new(3., 0., -0.05 + 0.1 * i as f32 / k as f32));
            }
            let t = (0..k as u32).map(|i| [0, i + 2, i + 1]).collect();
            (v, t)
        }
    };
    let form = {
        let size = d.range(0.2, 0.8);
        d.form(size)
    };
    let rotation = if d.coin() {
        d.rotation()
    } else {
        Quat::from_axis_angle(Vec3::Y, d.range(0., std::f32::consts::TAU))
    };
    let low = lowest(form, rotation);
    let x = match kind {
        // The solid's side just past or just short of the edge at x = 0.
        0 => {
            let p = Placed::new(form, at(Vec3::ZERO, rotation), Pose::IDENTITY);
            let left = p
                .samples()
                .into_iter()
                .map(|q| q[0])
                .fold(f64::INFINITY, f64::min) as f32;
            -left + d.range(-0.012, 0.012)
        }
        1 => d.range(-3., 3.),
        _ => d.range(-2.5, 2.5),
    };
    let z = match kind {
        2 => d.range(-0.05, 0.05),
        _ => d.range(-1., 1.),
    };
    let y = d.range(0.01, 1.5) - low;
    let v = Vec3::new(
        d.range(-10., 10.),
        -d.log(1., 180.),
        d.range(-10., 10.) * f32::from(kind == 1),
    );
    let body = moving(form, at(Vec3::new(x, y, z), rotation), v, spin(d, 20.), d);
    Case {
        solids: vec![body],
        mesh: Some((vertices, triangles)),
        gravity: gravity(d),
        ticks: 40,
    }
}

/// Both bodies moving and spinning, thrown at each other.
fn pair_case(d: &mut Draw) -> Case {
    let a = {
        let size = d.range(0.1, 1.);
        d.form(size)
    };
    let b = {
        let size = d.range(0.1, 1.);
        d.form(size)
    };
    let gap = d.range(0.5, 4.);
    let dir = d.direction();
    let pa = Vec3::ZERO;
    let pb = dir * (gap + a.extent() as f32 + b.extent() as f32);
    let speed = d.log(1., 120.);
    let aim = |d: &mut Draw| d.direction() * d.range(0., 0.3);
    let va = (dir + aim(d)) * speed * d.range(0.2, 1.);
    let vb = -(dir + aim(d)) * speed * d.range(0.2, 1.);
    let sa = moving(a, at(pa, d.rotation()), va, spin(d, 40.), d);
    let sb = moving(b, at(pb, d.rotation()), vb, spin(d, 40.), d);
    Case {
        solids: vec![sa, sb],
        mesh: None,
        gravity: Vec3::ZERO,
        ticks: 30,
    }
}

/// Thin plates struck edge-on, and thin plates thrown edge-on.
fn plate_case(d: &mut Draw) -> Case {
    let thin = d.log(1e-3, 1e-2) as f64;
    let size = d.range(0.3, 3.) as f64;
    let plate = Form::Box([size, thin, size * d.range(0.3, 1.) as f64]);
    let rotation = d.rotation();
    let normal = rotation.rotate(Vec3::Y);
    // Edge-on: the motion lies in the plate's plane, or within a few degrees.
    let along = {
        let t = d.direction();
        let t = t - normal * t.dot(normal);
        (t / t.length() + normal * d.range(-0.05, 0.05)).normalize_or_zero()
    };
    let projectile = {
        let size = d.range(0.03, 0.5);
        d.form(size)
    };
    let start = -along * (size as f32 + projectile.extent() as f32 + d.range(0.2, 3.));
    let speed = d.log(5., 240.);
    if d.coin() {
        Case {
            solids: vec![
                fixed(plate, at(Vec3::ZERO, rotation)),
                moving(
                    projectile,
                    at(start, d.rotation()),
                    along * speed,
                    spin(d, 30.),
                    d,
                ),
            ],
            mesh: None,
            gravity: Vec3::ZERO,
            ticks: 30,
        }
    } else {
        Case {
            solids: vec![
                moving(plate, at(start, rotation), along * speed, spin(d, 10.), d),
                fixed(projectile, at(Vec3::ZERO, d.rotation())),
            ],
            mesh: None,
            gravity: Vec3::ZERO,
            ticks: 30,
        }
    }
}

/// A solid touching a floor and spinning, so that within one substep a
/// point leaves the floor and another closes on it.
fn turn_case(d: &mut Draw) -> Case {
    let form = match d.pick(2) {
        0 => Form::Box([
            d.range(0.3, 1.5) as f64,
            d.range(0.05, 0.5) as f64,
            d.range(0.1, 0.5) as f64,
        ]),
        _ => Form::Capsule(d.range(0.05, 0.3) as f64, d.range(0.3, 1.5) as f64),
    };
    let rotation = Quat::from_axis_angle(Vec3::Z, d.range(-1.57, 1.57));
    let low = lowest(form, rotation);
    let y = -low + d.range(-0.004, 0.004);
    let w = Vec3::new(
        d.range(-2., 2.),
        d.range(-2., 2.),
        d.log(1., 120.) * if d.coin() { 1. } else { -1. },
    );
    let v = Vec3::new(d.range(-10., 10.), d.range(-2., 2.), 0.);
    let floor = if d.coin() {
        Case {
            solids: vec![fixed(
                Form::Box([20., 0.5, 20.]),
                at(Vec3::new(0., -0.5, 0.), Quat::IDENTITY),
            )],
            mesh: None,
            gravity: gravity(d),
            ticks: 30,
        }
    } else {
        Case {
            solids: vec![],
            mesh: Some((
                vec![
                    Vec3::new(-20., 0., -20.),
                    Vec3::new(-20., 0., 20.),
                    Vec3::new(20., 0., 20.),
                    Vec3::new(20., 0., -20.),
                ],
                vec![[0, 1, 2], [0, 2, 3]],
            )),
            gravity: gravity(d),
            ticks: 30,
        }
    };
    let mut case = floor;
    case.solids
        .push(moving(form, at(Vec3::new(0., y, 0.), rotation), v, w, d));
    case
}

/// A compound root of rotated children, spinning past a platform edge.
fn compound_case(d: &mut Draw) -> Case {
    let mut c = edge_case(d);
    let body = c.solids.pop().unwrap();
    let mut parts = vec![];
    for _ in 0..1 + d.pick(2) {
        let form = {
            let size = d.range(0.1, 0.5);
            d.form(size)
        };
        let local = at(d.direction() * d.range(0.2, 1.2), d.rotation());
        parts.push((form, local));
    }
    let low = parts
        .iter()
        .flat_map(|&(f, l)| Placed::new(f, at(Vec3::ZERO, body.pose.rotation), l).samples())
        .map(|q| q[1])
        .fold(f64::INFINITY, f64::min) as f32;
    let y = d.range(0.01, 1.5) - low;
    let pose = at(
        Vec3::new(body.pose.translation.x, y, body.pose.translation.z),
        body.pose.rotation,
    );
    c.solids.push(Solid {
        parts,
        pose,
        w: d.direction() * d.log(1., 40.),
        ..body
    });
    c
}

/// Solids already inside the band or past it, driven further in: zero-time
/// clamps and their retries.
fn clamp_case(d: &mut Draw) -> Case {
    let form = {
        let size = d.range(0.2, 1.);
        d.form(size)
    };
    let rotation = d.rotation();
    let low = lowest(form, rotation);
    let y = -low - d.range(0., 0.012);
    let v = Vec3::new(d.range(-5., 5.), -d.log(0.01, 60.), d.range(-5., 5.));
    let mut solids = vec![fixed(
        Form::Box([10., 0.5, 10.]),
        at(Vec3::new(0., -0.5, 0.), Quat::IDENTITY),
    )];
    solids.push(moving(
        form,
        at(Vec3::new(0., y, 0.), rotation),
        v,
        spin(d, 30.),
        d,
    ));
    // A second body resting on the first, wedging it.
    if d.coin() {
        let top = {
            let size = d.range(0.2, 1.);
            d.form(size)
        };
        let above = Placed::new(form, at(Vec3::new(0., y, 0.), rotation), Pose::IDENTITY)
            .samples()
            .into_iter()
            .map(|q| q[1])
            .fold(f64::NEG_INFINITY, f64::max) as f32;
        let r = d.rotation();
        let y2 = above - lowest(top, r) + d.range(0., 0.01);
        solids.push(moving(
            top,
            at(Vec3::new(0., y2, 0.), r),
            Vec3::new(0., -d.log(0.01, 60.), 0.),
            spin(d, 30.),
            d,
        ));
    }
    Case {
        solids,
        mesh: None,
        gravity: Vec3::new(0., -9.81, 0.),
        ticks: 30,
    }
}

/// Solids landing on the crease of two triangles, concave or convex, near
/// the crease and spinning.
fn crease_case(d: &mut Draw) -> Case {
    let slope = d.range(-0.9, 0.9);
    let (sn, cs) = (slope.sin(), slope.cos());
    let far = Vec3::new(4. * cs, 4. * sn, 0.);
    let vertices = vec![
        Vec3::new(-4., 0., -3.),
        Vec3::new(-4., 0., 3.),
        Vec3::new(0., 0., 3.),
        Vec3::new(0., 0., -3.),
        far + Vec3::new(0., 0., 3.),
        far + Vec3::new(0., 0., -3.),
    ];
    // Wound so that both faces look up.
    let triangles = vec![[0, 1, 2], [0, 2, 3], [3, 2, 4], [3, 4, 5]];
    let size = d.range(0.1, 0.8);
    let form = d.form(size);
    let rotation = d.rotation();
    let low = lowest(form, rotation);
    let x = d.range(-1., 1.);
    let floor = if x > 0. { x * sn / cs } else { 0. };
    let y = floor.max(0.) + d.range(0.02, 1.5) - low;
    let v = Vec3::new(d.range(-20., 20.), -d.log(1., 180.), d.range(-3., 3.));
    let body = moving(
        form,
        at(Vec3::new(x, y, d.range(-1., 1.)), rotation),
        v,
        spin(d, 60.),
        d,
    );
    Case {
        solids: vec![body],
        mesh: Some((vertices, triangles)),
        gravity: gravity(d),
        ticks: 40,
    }
}

/// Solids resting on a floor, a box or a tessellated mesh, sliding fast and
/// spinning about the floor's normal and across it.
fn slide_case(d: &mut Draw) -> Case {
    let size = d.range(0.1, 0.8);
    let form = d.form(size);
    let rotation = Quat::from_axis_angle(Vec3::Y, d.range(0., std::f32::consts::TAU));
    let low = lowest(form, rotation);
    let y = -low + d.range(0., 0.004);
    let heading = d.range(0., std::f32::consts::TAU);
    let speed = d.log(1., 240.);
    let v = Vec3::new(
        heading.cos() * speed,
        d.range(-1., 0.),
        heading.sin() * speed,
    );
    let w = Vec3::new(d.range(-1., 1.), d.log(0.1, 60.), d.range(-1., 1.))
        * if d.coin() { 1. } else { 0.2 };
    let body = moving(
        form,
        at(Vec3::new(d.range(-2., 2.), y, d.range(-2., 2.)), rotation),
        v,
        w,
        d,
    );
    let mesh = d.coin();
    let mut solids = vec![];
    let mut surface = None;
    if mesh {
        let n = 8;
        let cell = 2.5;
        let mut v = vec![];
        for i in 0..=n {
            for j in 0..=n {
                v.push(Vec3::new(
                    (i as f32 - 4.) * cell,
                    0.,
                    (j as f32 - 4.) * cell,
                ));
            }
        }
        let mut t = vec![];
        for i in 0..n {
            for j in 0..n {
                let a = i * (n + 1) + j;
                t.push([a, a + 1, a + n + 1]);
                t.push([a + 1, a + n + 2, a + n + 1]);
            }
        }
        surface = Some((v, t));
    } else {
        solids.push(fixed(
            Form::Box([10., 0.5, 10.]),
            at(Vec3::new(0., -0.5, 0.), Quat::IDENTITY),
        ));
    }
    solids.push(body);
    Case {
        solids,
        mesh: surface,
        gravity: Vec3::new(0., -9.81, 0.),
        ticks: 40,
    }
}

/// Thin solids, 1e-4 to 1e-2 across, landing edge-first or flat on a floor
/// or a mesh, and thin floors under fast bodies.
fn thin_case(d: &mut Draw) -> Case {
    let thin = d.log(1e-4, 1e-2) as f64;
    let size = d.range(0.2, 2.) as f64;
    let plate = Form::Box([size, thin, size * d.range(0.2, 1.) as f64]);
    let rotation = if d.coin() {
        d.rotation()
    } else {
        Quat::from_axis_angle(Vec3::Z, d.range(-0.2, 0.2))
    };
    let low = lowest(plate, rotation);
    let y = d.range(0.02, 1.) - low;
    let v = Vec3::new(d.range(-5., 5.), -d.log(1., 240.), d.range(-5., 5.));
    let body = moving(
        plate,
        at(Vec3::new(0., y, 0.), rotation),
        v,
        spin(d, 30.),
        d,
    );
    if d.coin() {
        let floor = d.log(1e-4, 1e-2) as f64;
        let projectile = {
            let size = d.range(0.05, 0.5);
            d.form(size)
        };
        let r = d.rotation();
        let low = lowest(projectile, r);
        let y = d.range(0.02, 1.) - low;
        Case {
            solids: vec![
                fixed(
                    Form::Box([4., floor, 4.]),
                    at(Vec3::new(0., -floor as f32, 0.), Quat::IDENTITY),
                ),
                moving(
                    projectile,
                    at(Vec3::new(d.range(-1., 1.), y, 0.), r),
                    Vec3::new(0., -d.log(1., 480.), 0.),
                    spin(d, 30.),
                    d,
                ),
            ],
            mesh: None,
            gravity: gravity(d),
            ticks: 30,
        }
    } else {
        Case {
            solids: vec![
                fixed(
                    Form::Box([10., 0.5, 10.]),
                    at(Vec3::new(0., -0.5, 0.), Quat::IDENTITY),
                ),
                body,
            ],
            mesh: None,
            gravity: gravity(d),
            ticks: 30,
        }
    }
}

pub(crate) const FAMILIES: [Family; 12] = [
    ("edge", edge_case, 240),
    ("skew", skew_case, 200),
    ("extent", extent_case, 200),
    ("mesh", mesh_case, 300),
    ("pairs", pair_case, 240),
    ("plates", plate_case, 240),
    ("turning", turn_case, 200),
    ("compound", compound_case, 160),
    ("clamps", clamp_case, 160),
    ("crease", crease_case, 240),
    ("slide", slide_case, 240),
    ("thin", thin_case, 240),
];

#[test]
#[ignore = "run by the sweep replay"]
fn generated_sweeps() {
    let Ok(family) = std::env::var("SWEEP_FAMILY") else {
        return;
    };
    let (k, (_, make, size)) = FAMILIES
        .iter()
        .enumerate()
        .find(|(_, f)| f.0 == family)
        .unwrap();
    for i in 0..size * 4 {
        if crate::capture::selected(i as usize) {
            record(&make(&mut Draw::new(k as u64 + 1, i)), i as usize);
        }
    }
}
