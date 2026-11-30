//! Generated rigid bodies and finite terrain for the material replay.
use crate::step::retained::common;
use crate::*;
use exact_game_collide::{Collider, Shape};
use exact_game_core::{Entity, Game, Identity, Input, Registration, Sim, Transform, World};
use exact_game_math::{Pose, Quat};
#[path = "../../../core/tests/shared/sweep_inputs.rs"]
#[allow(dead_code)]
mod inputs;
use inputs::*;

struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(common::limits()));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

/// A planar scene: the extruded case the oracle judges, and the chain the
/// step reads (its ghosts included).
struct Planar {
    case: Case,
    chain: Option<Vec<V>>,
}

fn inertia(parts: &[(Form, Pose)]) -> f32 {
    let r = parts
        .iter()
        .map(|(f, p)| f.extent() as f32 + p.translation.length())
        .fold(0.1, f32::max);
    1. / (0.4 * r * r)
}

fn record(planar: &Planar, i: usize) {
    let case = &planar.case;
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let roots: Vec<Entity> = sim.edit(|w| {
        *w.resource_mut::<Gravity2D>() = Gravity2D {
            acceleration: [case.gravity.x, case.gravity.y],
        };
        if let Some(chain) = &planar.chain {
            w.insert_resource(Shapes2D::seal(vec![], vec![chain.clone()]).unwrap());
            let e = w.spawn((
                Transform(Pose::IDENTITY),
                Collider::new(Shape::Sphere { radius: 1. }),
                ShapeRef {
                    table_kind: 2,
                    ordinal: 0,
                },
            ));
            set(w, e, RigidBody2D::default());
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
                    RigidBody2D {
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
                        MassProps2D {
                            inv_mass: 1.,
                            inv_inertia: inertia(&s.parts),
                            ..Default::default()
                        },
                    );
                    set(
                        w,
                        root,
                        Velocity2D {
                            linear: [s.v.x, s.v.y],
                            angular: s.w.z,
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
        w.capability_mut::<Physics2D>().state.2.ccd.audit.record = Capture::open(i, 1, parts, tris)
    });
    for tick in 0..case.ticks {
        sim.edit(step)
            .unwrap_or_else(|error| panic!("case {i} tick {tick}: {error:?}"));
        let poses: Vec<_> = roots
            .iter()
            .map(|&e| sim.world().require::<Transform>(e).0)
            .collect();
        sim.edit(|w| {
            if let Some(c) = &mut w.capability_mut::<Physics2D>().state.2.ccd.audit.record {
                c.end(&poses);
            }
        });
    }
}

/// The rectangles a chain's segments sweep along Z, wound to face left.
fn extruded(chain: &[V]) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut v = vec![];
    let mut t = vec![];
    for k in 1..chain.len() - 2 {
        let (a, b) = (chain[k], chain[k + 1]);
        let i = v.len() as u32;
        v.extend([
            Vec3::new(a.x, a.y, -1.),
            Vec3::new(b.x, b.y, -1.),
            Vec3::new(b.x, b.y, 1.),
            Vec3::new(a.x, a.y, 1.),
        ]);
        t.push([i, i + 2, i + 1]);
        t.push([i, i + 3, i + 2]);
    }
    (v, t)
}

fn turn(d: &mut Draw) -> Quat {
    Quat::from_axis_angle(Vec3::Z, d.range(0., std::f32::consts::TAU))
}
fn heading(d: &mut Draw) -> Vec3 {
    let a = d.range(0., std::f32::consts::TAU);
    Vec3::new(a.cos(), a.sin(), 0.)
}
fn spinning(d: &mut Draw, most: f32) -> Vec3 {
    if d.coin() {
        Vec3::ZERO
    } else {
        Vec3::new(0., 0., d.log(0.1, most) * if d.coin() { 1. } else { -1. })
    }
}
/// A planar form: a box one unit deep, a disc or a capsule.
fn form(d: &mut Draw, size: f32) -> Form {
    match d.form(size) {
        Form::Box(h) => Form::Box([h[0], h[1], 1.]),
        f => f,
    }
}
fn falling(d: &mut Draw) -> Vec3 {
    if d.coin() {
        Vec3::new(0., -9.81, 0.)
    } else {
        Vec3::ZERO
    }
}
fn solid(case: Case) -> Planar {
    Planar { case, chain: None }
}

fn edge_case(d: &mut Draw) -> Planar {
    let hx = d.range(1., 10.);
    let platform = fixed(
        Form::Box([hx as f64, 0.5, 1.]),
        at(Vec3::new(-hx, -0.5, 0.), Quat::IDENTITY),
    );
    let size = d.range(0.2, 1.);
    let f = form(d, size);
    let rotation = turn(d);
    let low = lowest(f, rotation);
    let y = d.range(0.01, 1.5) - low;
    let x = d.range(-0.7, 0.7);
    let v = Vec3::new(d.range(-30., 10.), -d.log(1., 90.), 0.);
    let body = moving(f, at(Vec3::new(x, y, 0.), rotation), v, spinning(d, 30.), d);
    solid(Case {
        solids: vec![platform, body],
        mesh: None,
        gravity: falling(d),
        ticks: 40,
    })
}

fn skew_case(d: &mut Draw) -> Planar {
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
    ][d.pick(2)];
    let long = d.log(1., 3000.);
    let platform = fixed(
        Form::Box([long as f64, 0.5, 1.]),
        at(Vec3::ZERO, skew(base)),
    );
    let size = d.range(0.2, 1.);
    let f = form(d, size);
    let rotation = if d.coin() {
        skew(turn(d))
    } else {
        Quat::IDENTITY
    };
    let x = d.range(-0.9, 0.9) * long;
    let low = lowest(f, rotation);
    let y = 0.5 + d.range(0.05, 1.) - low;
    let v = Vec3::new(d.range(-2., 2.), -d.log(1., 60.), 0.);
    let body = moving(f, at(Vec3::new(x, y, 0.), rotation), v, spinning(d, 10.), d);
    solid(Case {
        solids: vec![platform, body],
        mesh: None,
        gravity: falling(d),
        ticks: 30,
    })
}

fn extent_case(d: &mut Draw) -> Planar {
    let e = |d: &mut Draw| d.log(1e-3, 1e5) as f64;
    let thick = d.log(0.01, 1.) as f64;
    let platform = fixed(
        Form::Box([e(d), thick, 1.]),
        at(Vec3::new(0., -thick as f32, 0.), Quat::IDENTITY),
    );
    let f = match d.pick(3) {
        0 => Form::Box([e(d), d.range(0.05, 0.5) as f64, 1.]),
        1 => Form::Ball(d.log(0.01, 1.) as f64),
        _ => Form::Capsule(d.log(0.01, 0.5) as f64, e(d)),
    };
    let rotation = match f {
        Form::Capsule(..) => Quat::from_axis_angle(Vec3::Z, 1.570_796_4),
        _ => Quat::IDENTITY,
    };
    let low = lowest(f, rotation);
    let y = d.range(0.01, 1.) - low;
    let v = Vec3::new(0., -d.log(0.5, 90.), 0.);
    let body = moving(f, at(Vec3::new(0., y, 0.), rotation), v, Vec3::ZERO, d);
    solid(Case {
        solids: vec![platform, body],
        mesh: None,
        gravity: falling(d),
        ticks: 30,
    })
}

/// Chains: a floor with interior vertices, a ridge and a valley, a solid
/// overlapping an exposed end within the slop.
fn chain_case(d: &mut Draw) -> Planar {
    let kind = d.pick(3);
    let chain: Vec<V> = match kind {
        0 => (-1..=9).map(|i| V::new(i as f32 - 4., 0.)).collect(),
        1 => {
            let s = d.range(-0.8, 0.8);
            vec![
                V::new(-5., 0.),
                V::new(-4., 0.),
                V::new(0., 0.),
                V::new(4., 4. * s),
                V::new(5., 5. * s),
            ]
        }
        _ => vec![
            V::new(-5., 0.),
            V::new(-4., 0.),
            V::new(0., 0.),
            V::new(1., -1.),
        ],
    };
    let size = d.range(0.2, 0.8);
    let f = form(d, size);
    let rotation = turn(d);
    let low = lowest(f, rotation);
    let x = match kind {
        2 => {
            let p = Placed::new(f, at(Vec3::ZERO, rotation), Pose::IDENTITY);
            let left = p
                .samples()
                .into_iter()
                .map(|q| q[0])
                .fold(f64::INFINITY, f64::min) as f32;
            -left + d.range(-0.012, 0.012)
        }
        _ => d.range(-2., 2.),
    };
    let floor = match kind {
        1 if x > 0. => x * (chain[3].y / 4.),
        _ => 0.,
    };
    let y = floor.max(0.) + d.range(0.01, 1.5) - low;
    let v = Vec3::new(d.range(-10., 10.), -d.log(1., 180.), 0.);
    let body = moving(f, at(Vec3::new(x, y, 0.), rotation), v, spinning(d, 30.), d);
    Planar {
        case: Case {
            solids: vec![body],
            mesh: Some(extruded(&chain)),
            gravity: falling(d),
            ticks: 40,
        },
        chain: Some(chain),
    }
}

fn pair_case(d: &mut Draw) -> Planar {
    let (sa, sb) = (d.range(0.1, 1.), d.range(0.1, 1.));
    let (a, b) = (form(d, sa), form(d, sb));
    let dir = heading(d);
    let gap = d.range(0.5, 4.);
    let pb = dir * (gap + a.extent() as f32 + b.extent() as f32);
    let speed = d.log(1., 120.);
    let aim = |d: &mut Draw| heading(d) * d.range(0., 0.3);
    let va = (dir + aim(d)) * speed * d.range(0.2, 1.);
    let vb = -(dir + aim(d)) * speed * d.range(0.2, 1.);
    let ra = turn(d);
    let rb = turn(d);
    let (wa, wb) = (spinning(d, 40.), spinning(d, 40.));
    solid(Case {
        solids: vec![
            moving(a, at(Vec3::ZERO, ra), va, wa, d),
            moving(b, at(pb, rb), vb, wb, d),
        ],
        mesh: None,
        gravity: Vec3::ZERO,
        ticks: 30,
    })
}

fn plate_case(d: &mut Draw) -> Planar {
    let thin = d.log(1e-3, 1e-2) as f64;
    let size = d.range(0.3, 3.) as f64;
    let plate = Form::Box([size, thin, 1.]);
    let rotation = turn(d);
    let along = rotation.rotate(Vec3::X);
    let normal = rotation.rotate(Vec3::Y);
    let along = (along + normal * d.range(-0.05, 0.05)).normalize_or_zero();
    let ps = d.range(0.03, 0.5);
    let projectile = form(d, ps);
    let start = -along * (size as f32 + projectile.extent() as f32 + d.range(0.2, 3.));
    let speed = d.log(5., 240.);
    let r = turn(d);
    if d.coin() {
        let w = spinning(d, 30.);
        solid(Case {
            solids: vec![
                fixed(plate, at(Vec3::ZERO, rotation)),
                moving(projectile, at(start, r), along * speed, w, d),
            ],
            mesh: None,
            gravity: Vec3::ZERO,
            ticks: 30,
        })
    } else {
        let w = spinning(d, 10.);
        solid(Case {
            solids: vec![
                moving(plate, at(start, rotation), along * speed, w, d),
                fixed(projectile, at(Vec3::ZERO, r)),
            ],
            mesh: None,
            gravity: Vec3::ZERO,
            ticks: 30,
        })
    }
}

fn turn_case(d: &mut Draw) -> Planar {
    let f = match d.pick(2) {
        0 => Form::Box([d.range(0.3, 1.5) as f64, d.range(0.05, 0.5) as f64, 1.]),
        _ => Form::Capsule(d.range(0.05, 0.3) as f64, d.range(0.3, 1.5) as f64),
    };
    let rotation = Quat::from_axis_angle(Vec3::Z, d.range(-1.57, 1.57));
    let low = lowest(f, rotation);
    let y = -low + d.range(-0.004, 0.004);
    let w = Vec3::new(0., 0., d.log(1., 120.) * if d.coin() { 1. } else { -1. });
    let v = Vec3::new(d.range(-10., 10.), d.range(-2., 2.), 0.);
    let chain = d.coin();
    let body = moving(f, at(Vec3::new(0., y, 0.), rotation), v, w, d);
    if chain {
        let c: Vec<V> = (-1..=9).map(|i| V::new(5. * i as f32 - 20., 0.)).collect();
        Planar {
            case: Case {
                solids: vec![body],
                mesh: Some(extruded(&c)),
                gravity: falling(d),
                ticks: 30,
            },
            chain: Some(c),
        }
    } else {
        solid(Case {
            solids: vec![
                fixed(
                    Form::Box([20., 0.5, 1.]),
                    at(Vec3::new(0., -0.5, 0.), Quat::IDENTITY),
                ),
                body,
            ],
            mesh: None,
            gravity: falling(d),
            ticks: 30,
        })
    }
}

fn compound_case(d: &mut Draw) -> Planar {
    let mut p = edge_case(d);
    let body = p.case.solids.pop().unwrap();
    let mut parts = vec![];
    for _ in 0..1 + d.pick(2) {
        let size = d.range(0.1, 0.5);
        let f = form(d, size);
        let local = at(heading(d) * d.range(0.2, 1.2), turn(d));
        parts.push((f, local));
    }
    let low = parts
        .iter()
        .flat_map(|&(f, l)| Placed::new(f, at(Vec3::ZERO, body.pose.rotation), l).samples())
        .map(|q| q[1])
        .fold(f64::INFINITY, f64::min) as f32;
    let y = d.range(0.01, 1.5) - low;
    let pose = at(
        Vec3::new(body.pose.translation.x, y, 0.),
        body.pose.rotation,
    );
    let w = Vec3::new(0., 0., d.log(1., 40.));
    p.case.solids.push(Solid {
        parts,
        pose,
        w,
        ..body
    });
    p
}

fn clamp_case(d: &mut Draw) -> Planar {
    let size = d.range(0.2, 1.);
    let f = form(d, size);
    let rotation = turn(d);
    let low = lowest(f, rotation);
    let y = -low - d.range(0., 0.012);
    let v = Vec3::new(d.range(-5., 5.), -d.log(0.01, 60.), 0.);
    let w = spinning(d, 30.);
    let mut solids = vec![fixed(
        Form::Box([10., 0.5, 1.]),
        at(Vec3::new(0., -0.5, 0.), Quat::IDENTITY),
    )];
    solids.push(moving(f, at(Vec3::new(0., y, 0.), rotation), v, w, d));
    if d.coin() {
        let ts = d.range(0.2, 1.);
        let top = form(d, ts);
        let above = Placed::new(f, at(Vec3::new(0., y, 0.), rotation), Pose::IDENTITY)
            .samples()
            .into_iter()
            .map(|q| q[1])
            .fold(f64::NEG_INFINITY, f64::max) as f32;
        let r = turn(d);
        let y2 = above - lowest(top, r) + d.range(0., 0.01);
        let v2 = Vec3::new(0., -d.log(0.01, 60.), 0.);
        let w2 = spinning(d, 30.);
        solids.push(moving(top, at(Vec3::new(0., y2, 0.), r), v2, w2, d));
    }
    solid(Case {
        solids,
        mesh: None,
        gravity: Vec3::new(0., -9.81, 0.),
        ticks: 30,
    })
}

fn slide_case(d: &mut Draw) -> Planar {
    let size = d.range(0.1, 0.8);
    let f = form(d, size);
    let rotation = if d.coin() { Quat::IDENTITY } else { turn(d) };
    let low = lowest(f, rotation);
    let y = -low + d.range(0., 0.004);
    let speed = d.log(1., 240.) * if d.coin() { 1. } else { -1. };
    let v = Vec3::new(speed, d.range(-1., 0.), 0.);
    let w = spinning(d, 30.);
    let body = moving(f, at(Vec3::new(d.range(-2., 2.), y, 0.), rotation), v, w, d);
    if d.coin() {
        let c: Vec<V> = (-1..=41).map(|i| V::new(i as f32 - 20., 0.)).collect();
        Planar {
            case: Case {
                solids: vec![body],
                mesh: Some(extruded(&c)),
                gravity: Vec3::new(0., -9.81, 0.),
                ticks: 40,
            },
            chain: Some(c),
        }
    } else {
        solid(Case {
            solids: vec![
                fixed(
                    Form::Box([20., 0.5, 1.]),
                    at(Vec3::new(0., -0.5, 0.), Quat::IDENTITY),
                ),
                body,
            ],
            mesh: None,
            gravity: Vec3::new(0., -9.81, 0.),
            ticks: 40,
        })
    }
}

type PlanarFamily = (&'static str, fn(&mut Draw) -> Planar, u64);
const FAMILIES: [PlanarFamily; 10] = [
    ("edge", edge_case, 240),
    ("skew", skew_case, 200),
    ("extent", extent_case, 200),
    ("chain", chain_case, 300),
    ("pairs", pair_case, 240),
    ("plates", plate_case, 240),
    ("turning", turn_case, 200),
    ("compound", compound_case, 160),
    ("clamps", clamp_case, 160),
    ("slide", slide_case, 240),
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
            record(&make(&mut Draw::new(k as u64 + 100, i)), i as usize);
        }
    }
}
