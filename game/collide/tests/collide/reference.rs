//! A slow reference in `f64`, written apart from the crate. A shape's axes are
//! turned as quaternion products (`q v q*`); a distance from a point is a closed
//! form; a distance from a segment is a golden-section search along it, which
//! finds the least of a convex function; two boxes are compared by their fifteen
//! separating axes. A first contact is found by bisection on the distance, or,
//! between two boxes, by clipping the motion against their Minkowski difference,
//! which is the intersection of fifteen slabs.

use exact_game_collide::Shape;
use exact_game_core::math::{Pose, Vec3};

pub type V = [f64; 3];

pub fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V, k: f64) -> V {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn len(a: V) -> f64 {
    dot(a, a).sqrt()
}
pub fn most(a: V) -> f64 {
    a[0].abs().max(a[1].abs()).max(a[2].abs())
}
pub fn wide(v: Vec3) -> V {
    [f64::from(v.x), f64::from(v.y), f64::from(v.z)]
}
fn lerp(a: V, b: V, t: f64) -> V {
    add(a, mul(sub(b, a), t))
}

#[derive(Clone, Copy, Debug)]
pub enum Core {
    P(V),
    S(V, V),
    B { c: V, u: [V; 3], h: V },
}

#[derive(Clone, Copy, Debug)]
pub struct Ref {
    pub core: Core,
    pub r: f64,
}

type Q = [f64; 4];

fn product(a: Q, b: Q) -> Q {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn turn(q: Q, v: V) -> V {
    let t = product(
        product(q, [v[0], v[1], v[2], 0.0]),
        [-q[0], -q[1], -q[2], q[3]],
    );
    [t[0], t[1], t[2]]
}

pub fn place(shape: &Shape, offset: Vec3, pose: &Pose) -> Ref {
    let q = pose.rotation;
    let q = [q.x, q.y, q.z, q.w].map(f64::from);
    let n = dot([q[0], q[1], q[2]], [q[0], q[1], q[2]]) + q[3] * q[3];
    let q = q.map(|x| x / n.sqrt());
    let s = wide(pose.scale);
    let o = wide(offset);
    let c = add(
        wide(pose.translation),
        turn(q, [o[0] * s[0], o[1] * s[1], o[2] * s[2]]),
    );
    match *shape {
        Shape::Sphere { radius } => Ref {
            core: Core::P(c),
            r: f64::from(radius) * s[0],
        },
        Shape::Capsule {
            radius,
            half_height,
        } => {
            let up = turn(q, [0.0, f64::from(half_height) * s[0], 0.0]);
            Ref {
                core: Core::S(sub(c, up), add(c, up)),
                r: f64::from(radius) * s[0],
            }
        }
        Shape::Box { half } => Ref {
            core: Core::B {
                c,
                u: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|e| turn(q, e)),
                h: [half.x, half.y, half.z]
                    .map(f64::from)
                    .iter()
                    .zip(s)
                    .map(|(h, s)| h * s)
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap(),
            },
            r: 0.0,
        },
        _ => unreachable!("a shape the reference does not know"),
    }
}

impl Core {
    pub fn shifted(&self, v: V) -> Core {
        match *self {
            Core::P(p) => Core::P(add(p, v)),
            Core::S(a, b) => Core::S(add(a, v), add(b, v)),
            Core::B { c, u, h } => Core::B { c: add(c, v), u, h },
        }
    }
    /// The centre, and how far the core reaches from it.
    pub fn reach(&self) -> (V, f64) {
        match *self {
            Core::P(p) => (p, 0.0),
            Core::S(a, b) => (mul(add(a, b), 0.5), len(sub(b, a)) * 0.5),
            Core::B { c, h, .. } => (c, len(h)),
        }
    }
}

fn point_segment(p: V, a: V, b: V) -> f64 {
    let d = sub(b, a);
    let dd = dot(d, d);
    let t = if dd == 0.0 {
        0.0
    } else {
        (dot(sub(p, a), d) / dd).clamp(0.0, 1.0)
    };
    len(sub(p, lerp(a, b, t)))
}

fn point_box(p: V, c: V, u: &[V; 3], h: V) -> f64 {
    let r = sub(p, c);
    let outside = (0..3).map(|i| (dot(r, u[i]).abs() - h[i]).max(0.0));
    outside.map(|x| x * x).sum::<f64>().sqrt()
}

/// The least of a convex function on `[lo, hi]`, and where it is.
pub fn golden(f: impl Fn(f64) -> f64, lo: f64, hi: f64, steps: u32) -> (f64, f64) {
    let k = (5f64.sqrt() - 1.0) * 0.5;
    let (mut a, mut b) = (lo, hi);
    let (mut x1, mut x2) = (b - k * (b - a), a + k * (b - a));
    let (mut f1, mut f2) = (f(x1), f(x2));
    for _ in 0..steps {
        if f1 <= f2 {
            b = x2;
            (x2, f2) = (x1, f1);
            x1 = b - k * (b - a);
            f1 = f(x1);
        } else {
            a = x1;
            (x1, f1) = (x2, f2);
            x2 = a + k * (b - a);
            f2 = f(x2);
        }
    }
    let mut best = if f1 <= f2 { (x1, f1) } else { (x2, f2) };
    for x in [lo, hi] {
        let fx = f(x);
        if fx < best.1 {
            best = (x, fx);
        }
    }
    best
}

const STEPS: u32 = 64;

/// The greatest gap between two boxes along their fifteen separating axes: below
/// zero when they overlap, then minus how deep they are.
pub fn separation(a: &Core, b: &Core) -> f64 {
    let (
        Core::B {
            c: ca,
            u: ua,
            h: ha,
        },
        Core::B {
            c: cb,
            u: ub,
            h: hb,
        },
    ) = (*a, *b)
    else {
        unreachable!()
    };
    let mut axes: Vec<V> = ua.iter().chain(&ub).copied().collect();
    for x in ua {
        for y in ub {
            let n = cross(x, y);
            if len(n) > 1e-9 {
                axes.push(mul(n, 1.0 / len(n)));
            }
        }
    }
    let radius = |u: &[V; 3], h: V, n: V| (0..3).map(|i| h[i] * dot(u[i], n).abs()).sum::<f64>();
    axes.iter()
        .map(|&n| dot(sub(cb, ca), n).abs() - radius(&ua, ha, n) - radius(&ub, hb, n))
        .fold(f64::MIN, f64::max)
}

fn box_edges(c: V, u: &[V; 3], h: V) -> Vec<(V, V)> {
    let mut out = Vec::new();
    for i in 0..3 {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        for sj in [-1.0, 1.0] {
            for sk in [-1.0, 1.0] {
                let m = add(c, add(mul(u[j], h[j] * sj), mul(u[k], h[k] * sk)));
                out.push((sub(m, mul(u[i], h[i])), add(m, mul(u[i], h[i]))));
            }
        }
    }
    out
}

/// The distance between two cores.
pub fn distance(a: &Core, b: &Core) -> f64 {
    match (*a, *b) {
        (Core::P(p), Core::P(q)) => len(sub(p, q)),
        (Core::P(p), Core::S(s, e)) | (Core::S(s, e), Core::P(p)) => point_segment(p, s, e),
        (Core::P(p), Core::B { c, u, h }) | (Core::B { c, u, h }, Core::P(p)) => {
            point_box(p, c, &u, h)
        }
        (Core::S(p, q), Core::S(s, e)) => {
            golden(|t| point_segment(lerp(p, q, t), s, e), 0.0, 1.0, STEPS).1
        }
        (Core::S(p, q), Core::B { c, u, h }) | (Core::B { c, u, h }, Core::S(p, q)) => {
            golden(|t| point_box(lerp(p, q, t), c, &u, h), 0.0, 1.0, STEPS).1
        }
        (Core::B { c, u, h }, Core::B { c: d, u: v, h: k }) => {
            if separation(a, b) <= 0.0 {
                return 0.0;
            }
            let near = |(s, e): (V, V), c: V, u: &[V; 3], h: V| {
                golden(|t| point_box(lerp(s, e, t), c, u, h), 0.0, 1.0, STEPS).1
            };
            let one = box_edges(c, &u, h).into_iter().map(|e| near(e, d, &v, k));
            let two = box_edges(d, &v, k).into_iter().map(|e| near(e, c, &u, h));
            one.chain(two).fold(f64::MAX, f64::min)
        }
    }
}

/// The greatest of a core's points along `n`.
fn support(core: &Core, n: V) -> f64 {
    match *core {
        Core::P(p) => dot(p, n),
        Core::S(a, b) => dot(a, n).max(dot(b, n)),
        Core::B { c, u, h } => dot(c, n) + (0..3).map(|i| h[i] * dot(u[i], n).abs()).sum::<f64>(),
    }
}

/// The directions a core spans: none for a point, its own for a segment, the
/// three axes for a box.
fn spans(core: &Core) -> Vec<V> {
    match *core {
        Core::P(_) => Vec::new(),
        Core::S(a, b) if len(sub(b, a)) > 0.0 => vec![sub(b, a)],
        Core::S(..) => Vec::new(),
        Core::B { u, .. } => u.to_vec(),
    }
}

/// How far `a` must move, the shortest way, to leave `b`, for two that overlap.
///
/// With the cores apart by `d`, it is the sum of the radii less `d`. With them
/// meeting, it is that sum plus the distance from the origin to the surface of
/// `C`, the set of differences of a point of `b`'s core and one of `a`'s: `C`
/// is the sum of the cores' segments, a zonotope, whose faces are at right
/// angles to the cross products of pairs of those segments' directions, and the
/// distance from a point inside a convex body to its surface is the least, over
/// its faces' normals `n`, of how far the body reaches along `n`. Where the
/// directions span less than space, `C` is flat and a normal of its plane is
/// among them, or it is a segment or a point, and reaches nothing across.
pub fn depth(a: &Ref, b: &Ref) -> f64 {
    let r = a.r + b.r;
    let d = distance(&a.core, &b.core);
    if d > 0.0 {
        return r - d;
    }
    let dirs: Vec<V> = spans(&a.core).into_iter().chain(spans(&b.core)).collect();
    let mut normals = Vec::new();
    for (i, x) in dirs.iter().enumerate() {
        for y in &dirs[i + 1..] {
            let n = cross(*x, *y);
            if len(n) > 1e-12 * len(*x) * len(*y) {
                normals.push(mul(n, 1.0 / len(n)));
            }
        }
    }
    if normals.is_empty() {
        return r;
    }
    let reach = |n: V| support(&b.core, n) + support(&a.core, mul(n, -1.0));
    let least = normals
        .iter()
        .flat_map(|&n| [reach(n), reach(mul(n, -1.0))])
        .fold(f64::MAX, f64::min);
    r + least.max(0.0)
}

/// The signed distance from a point to a shape's surface: below zero inside.
pub fn signed(p: V, x: &Ref) -> f64 {
    match x.core {
        Core::B { c, u, h } => {
            let l = sub(p, c);
            let out = (0..3)
                .map(|i| dot(l, u[i]).abs() - h[i])
                .fold(f64::MIN, f64::max);
            match out > 0.0 {
                true => point_box(p, c, &u, h),
                false => out,
            }
        }
        core => distance(&Core::P(p), &core) - x.r,
    }
}

/// The gap between two shapes: below zero when they overlap.
pub fn gap(a: &Ref, b: &Ref) -> f64 {
    distance(&a.core, &b.core) - a.r - b.r
}

/// The first contact of `a` moved along the unit direction `dir` up to `length`
/// with `b`: where, or none, and the least gap along the way.
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub at: Option<f64>,
    pub least: f64,
}

/// A first contact of two shapes whose gap at the start is above zero. Between
/// two balls it is the root of a quadratic; otherwise the gap along the motion is
/// convex, so its least is found by golden-section search and its first root
/// before that by bisection.
pub fn first(a: &Ref, dir: V, length: f64, b: &Ref) -> Contact {
    if let (Core::P(p), Core::P(q)) = (a.core, b.core) {
        let (r, d) = (a.r + b.r, sub(p, q));
        let (bb, cc) = (dot(d, dir), dot(d, d) - r * r);
        let disc = bb * bb - cc;
        let least = match bb < 0.0 {
            true => len(add(d, mul(dir, (-bb).min(length)))) - r,
            false => len(d) - r,
        };
        let at = (disc >= 0.0 && bb < 0.0)
            .then(|| -bb - disc.sqrt())
            .filter(|t| *t <= length);
        return Contact { at, least };
    }
    let g = |t: f64| {
        gap(
            &Ref {
                core: a.core.shifted(mul(dir, t)),
                r: a.r,
            },
            b,
        )
    };
    let (tmin, least) = golden(g, 0.0, length, STEPS);
    if least > 0.0 {
        return Contact { at: None, least };
    }
    let (mut lo, mut hi) = (0.0, tmin);
    for _ in 0..STEPS {
        let mid = (lo + hi) * 0.5;
        if g(mid) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Contact {
        at: Some(hi),
        least,
    }
}

/// Where a box moved along `dir` from zero to `length` first meets another box,
/// with the slabs of their Minkowski difference widened by `grow` (below zero to
/// narrow them): none where it never does.
pub fn boxes_first(a: &Core, dir: V, length: f64, b: &Core, grow: f64) -> Option<f64> {
    let (
        Core::B {
            c: ca,
            u: ua,
            h: ha,
        },
        Core::B {
            c: cb,
            u: ub,
            h: hb,
        },
    ) = (*a, *b)
    else {
        unreachable!()
    };
    let mut axes: Vec<V> = ua.iter().chain(&ub).copied().collect();
    for x in ua {
        for y in ub {
            let n = cross(x, y);
            if len(n) > 1e-9 {
                axes.push(mul(n, 1.0 / len(n)));
            }
        }
    }
    let radius = |u: &[V; 3], h: V, n: V| (0..3).map(|i| h[i] * dot(u[i], n).abs()).sum::<f64>();
    let (mut enter, mut exit) = (f64::MIN, f64::MAX);
    for n in axes {
        let (m, rho, k) = (
            dot(sub(cb, ca), n),
            radius(&ua, ha, n) + radius(&ub, hb, n) + grow,
            dot(dir, n),
        );
        if k == 0.0 {
            if m.abs() > rho {
                return None;
            }
            continue;
        }
        let (t0, t1) = ((m - rho) / k, (m + rho) / k);
        enter = enter.max(t0.min(t1));
        exit = exit.min(t0.max(t1));
    }
    (enter <= exit && exit >= 0.0 && enter <= length).then_some(enter.max(0.0))
}
