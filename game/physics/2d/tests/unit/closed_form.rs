//! Generated planar compounds against closed forms: one to six solid children
//! of each primitive kind, offsets from zero to far from the origin, rotations,
//! overlaps and a scaled collider-free sibling. The derived mass, centroid and
//! central inertia equal the closed form to a stated bound and are
//! bit-identical under every attachment order tried.
use super::*;
use crate::step::retained::common::scene;
use exact_game_collide::{Collider, Shape};

/// The bound, relative to: the area; for the centroid, the largest child
/// distance `R` from the root; for the central inertia, `I + A R²`, the scale
/// its binary32 terms carry.
const BOUND: f64 = 4e-6;

#[derive(Clone, Copy, Debug)]
enum Kind {
    Box(f32, f32),
    Circle(f32),
    Capsule(f32, f32),
}

impl Kind {
    fn shape(self) -> Shape {
        match self {
            Kind::Box(x, y) => Shape::Box {
                half: Vec3::new(x, y, 0.5),
            },
            Kind::Circle(r) => Shape::Sphere { radius: r },
            Kind::Capsule(r, h) => Shape::Capsule {
                radius: r,
                half_height: h,
            },
        }
    }
    /// Area and polar moment about the shape's own centre, in binary64.
    fn moment(self) -> (f64, f64) {
        use std::f64::consts::PI;
        match self {
            Kind::Box(x, y) => {
                let (x, y) = (f64::from(x), f64::from(y));
                let a = 4. * x * y;
                (a, a * (x * x + y * y) / 3.)
            }
            Kind::Circle(r) => {
                let r = f64::from(r);
                let a = PI * r * r;
                (a, a * r * r / 2.)
            }
            Kind::Capsule(r, h) => {
                let (r, l) = (f64::from(r), 2. * f64::from(h));
                let (disk, rect) = (PI * r * r, 2. * r * l);
                let i = disk * (r * r / 2. + l * l / 4.)
                    + rect * (l * l + 4. * r * r) / 12.
                    + 4. / 3. * l * r * r * r;
                (disk + rect, i)
            }
        }
    }
}

const KINDS: [Kind; 5] = [
    Kind::Box(0.5, 0.25),
    // A box narrower than a binary32 unit at 1024.
    Kind::Box(1. / 65536., 0.5),
    Kind::Circle(0.3),
    Kind::Capsule(0.2, 0.4),
    Kind::Box(2., 0.05),
];
const OFFSETS: [f32; 5] = [0., 0.1, 1.5, 30., 1024.];

/// One child: its kind, its pose in the root and its collider offset.
#[derive(Clone, Copy, Debug)]
struct Child {
    kind: Kind,
    at: [f32; 2],
    turn: f32,
    offset: [f32; 2],
}

fn children(seed: u64, n: usize) -> Vec<Child> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    (0..n)
        .map(|_| {
            let kind = KINDS[(next() % KINDS.len() as u64) as usize];
            let far = OFFSETS[(next() % OFFSETS.len() as u64) as usize];
            let sign = |v: u64| if v.is_multiple_of(2) { 1. } else { -1. };
            let at = [
                far * sign(next()),
                (next() % 3) as f32 * 0.25 * sign(next()),
            ];
            let turn = (next() % 8) as f32 * 0.4;
            let offset = match next() % 3 {
                0 => [0., 0.],
                1 => [0.25, -0.125],
                _ => [far * 0.5, 0.],
            };
            Child {
                kind,
                at,
                turn,
                offset,
            }
        })
        .collect()
}

/// The closed form: area, centroid and central polar inertia.
fn closed(children: &[Child]) -> (f64, [f64; 2], f64) {
    let parts: Vec<(f64, [f64; 2], f64)> = children
        .iter()
        .map(|c| {
            let (a, i) = c.kind.moment();
            let (s, k) = (f64::from(c.turn).sin(), f64::from(c.turn).cos());
            let [ox, oy] = c.offset.map(f64::from);
            let centre = [
                f64::from(c.at[0]) + k * ox - s * oy,
                f64::from(c.at[1]) + s * ox + k * oy,
            ];
            (a, centre, i)
        })
        .collect();
    let area: f64 = parts.iter().map(|p| p.0).sum();
    let centre = [0, 1].map(|j| parts.iter().map(|p| p.0 * p.1[j]).sum::<f64>() / area);
    let inertia = parts
        .iter()
        .map(|&(a, c, i)| {
            let (x, y) = (c[0] - centre[0], c[1] - centre[1]);
            i + a * (x * x + y * y)
        })
        .sum();
    (area, centre, inertia)
}

/// Builds the compound, attaching its children in `order`, and where `visual`
/// a scaled collider-free sibling last; returns the derived mass.
fn derive(
    children: &[Child],
    order: &[usize],
    (visual, seed): (bool, bool),
) -> Result<Option<MassProps2D>, StepError> {
    let mut sim = scene();
    sim.edit(|w| {
        let root = w.spawn(Transform(Pose::IDENTITY));
        let spawned: Vec<Entity> = children
            .iter()
            .map(|c| {
                let pose = Pose {
                    translation: Vec3::new(c.at[0], c.at[1], 0.),
                    rotation: rotation_about_axis(Vec3::Z, c.turn),
                    ..Pose::IDENTITY
                };
                let mut collider = Collider::new(c.kind.shape());
                collider.offset = Vec3::new(c.offset[0], c.offset[1], 0.);
                w.spawn((Transform(pose), collider))
            })
            .collect();
        let sibling = w.spawn(Transform(Pose {
            translation: Vec3::new(3., 1., 0.),
            scale: Vec3::splat(2.),
            ..Pose::IDENTITY
        }));
        for &i in order {
            w.set_parent(spawned[i], Some(root)).unwrap();
        }
        if visual {
            w.set_parent(sibling, Some(root)).unwrap();
        }
        set(
            w,
            root,
            RigidBody2D {
                motion_kind: MotionKind::DYNAMIC,
                ..Default::default()
            },
        );
        mass(w, root, &mut None, (&mut Vec::new(), &mut Vec::new()), seed)
    })
}

fn orders(n: usize) -> Vec<Vec<usize>> {
    let mut all = vec![(0..n).collect::<Vec<_>>(), (0..n).rev().collect()];
    for r in 1..n {
        all.push((0..n).map(|i| (i + r) % n).collect());
    }
    if n >= 3 {
        all.push(
            (0..n)
                .map(|i| if i % 2 == 0 { i / 2 } else { n - 1 - i / 2 })
                .collect(),
        );
    }
    all
}

/// Every failure of the generated compounds, with how many were compared.
fn failures(placed: bool) -> (usize, Vec<String>) {
    let mut found = Vec::new();
    let mut compared = 0;
    for n in 1..=6 {
        for seed in 0..40u64 {
            let children = children(seed * 7 + n as u64, n);
            let (area, centre, inertia) = closed(&children);
            let reach = children
                .iter()
                .map(|c| f64::from(c.at[0].abs() + c.at[1].abs() + c.offset[0].abs()))
                .fold(1., f64::max);
            let mut first: Option<MassProps2D> = None;
            for order in orders(n) {
                let got = match derive(&children, &order, (seed % 2 == 1, placed)) {
                    Ok(Some(m)) => m,
                    other => {
                        found.push(format!("{children:?} order {order:?}: {other:?}"));
                        break;
                    }
                };
                compared += 1;
                if let Some(first) = first {
                    let bits = |m: MassProps2D| {
                        (
                            m.local_centre.map(f32::to_bits),
                            m.inv_mass.to_bits(),
                            m.inv_inertia.to_bits(),
                        )
                    };
                    if bits(first) != bits(got) {
                        found.push(format!("{children:?}: order {order:?} changes the bits"));
                    }
                    continue;
                }
                first = Some(got);
                let rel = |a: f64, b: f64| ((a - b) / b).abs();
                let a = 1. / f64::from(got.inv_mass);
                let i = 1. / f64::from(got.inv_inertia);
                let c = got.local_centre.map(f64::from);
                let off = (c[0] - centre[0]).abs().max((c[1] - centre[1]).abs()) / reach;
                let spread = ((i - inertia) / (inertia + area * reach * reach)).abs();
                if rel(a, area) > BOUND || spread > BOUND || off > BOUND {
                    found.push(format!(
                        "{children:?}: area {a} vs {area}, inertia {i} vs {inertia}, centre {c:?} vs {centre:?}"
                    ));
                }
            }
        }
    }
    (compared, found)
}

#[test]
#[ignore = "the generated compound check runs hourly"]
fn compound_mass_matches_the_closed_form_in_every_attachment_order() {
    let (compared, found) = failures(false);
    for f in &found {
        println!("{f}");
    }
    println!(
        "{compared} compounds and orders compared, {} differ",
        found.len()
    );
    assert!(compared >= 900, "only {compared} compounds were compared");
    assert!(found.is_empty(), "{} compounds differ", found.len());
}

/// Seed: each solid's moment taken where it is placed, so a narrow solid far
/// from the root loses its area to rounding; the comparison refuses it.
#[test]
#[ignore = "negative control for the hourly compound check"]
fn seeded_placed_moment_is_refused() {
    let (_, found) = failures(true);
    println!("{} compounds differ", found.len());
    assert!(
        !found.is_empty(),
        "moments taken where placed match the closed form"
    );
}
