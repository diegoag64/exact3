//! An independent reference for every query kind against every shape kind.
//! It reads each shape from its definition (a point set swelled by a radius,
//! or a union of such pieces), measures distance by Gilbert's algorithm in
//! binary64 and finds first contact by conservative advancement; nothing of
//! the tiers' narrow geometry is called. A binary32 answer agrees when it is
//! within [`TOLERANCE`] of the reference.
use super::*;
use crate::query_test_shapes as shim;
use exact_game_core::{Game, Identity, Input, Sim};
use exact_game_math::Quat;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[path = "candidate_answers.rs"]
mod candidate_answers;

type P = [f64; 3];

/// The part of a coordinate's magnitude a binary32 answer may differ by,
/// beside 1e-5 of the distance: 2^-36, a sixteen-thousandth of a binary32 unit.
const TOLERANCE: f64 = 1.0 / (1u64 << 36) as f64;

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: P, s: f64) -> P {
    a.map(|x| x * s)
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: P) -> f64 {
    dot(a, a).sqrt()
}

/// The convex hull of points swelled by a radius.
#[derive(Clone, Debug)]
struct Piece {
    points: Vec<P>,
    radius: f64,
    cylinder: Option<Cylinder>,
}

#[derive(Clone, Copy, Debug)]
struct Cylinder {
    axis: P,
    half_height: f64,
    radius: f64,
}

impl Piece {
    fn hull(points: Vec<P>, radius: f64) -> Self {
        Self {
            points,
            radius,
            cylinder: None,
        }
    }

    fn support(&self, d: P) -> P {
        if let Some(c) = self.cylinder {
            let along = dot(c.axis, d);
            let radial = sub(d, scale(c.axis, along));
            let radial_length = norm(radial);
            let cap = scale(c.axis, c.half_height.copysign(along));
            let rim = if radial_length > 0. {
                scale(radial, c.radius / radial_length)
            } else {
                [0.; 3]
            };
            add(self.points[0], add(cap, rim))
        } else {
            support(&self.points, d)
        }
    }

    fn scale_bound(&self) -> f64 {
        let points = self.points.iter().map(|p| norm(*p)).fold(1., f64::max);
        points + self.cylinder.map_or(0., |c| c.radius + c.half_height)
    }
}

fn support(points: &[P], d: P) -> P {
    *points
        .iter()
        .max_by(|a, b| dot(**a, d).total_cmp(&dot(**b, d)))
        .unwrap()
}

/// The point of the hull of `s` nearest the origin, by every face of the
/// simplex, and the indices that span it.
fn nearest_on_simplex(s: &[P]) -> (P, Vec<usize>) {
    let mut best: Option<(f64, P, Vec<usize>)> = None;
    for mask in 1u32..(1 << s.len()) {
        let ids: Vec<usize> = (0..s.len()).filter(|i| mask & (1 << i) != 0).collect();
        let o = s[ids[0]];
        let e: Vec<P> = ids[1..].iter().map(|&i| sub(s[i], o)).collect();
        let k = e.len();
        let mut m = vec![vec![0.; k + 1]; k];
        for r in 0..k {
            for c in 0..k {
                m[r][c] = dot(e[r], e[c]);
            }
            m[r][k] = -dot(e[r], o);
        }
        let mut ok = true;
        for c in 0..k {
            let pivot = (c..k)
                .max_by(|&a, &b| m[a][c].abs().total_cmp(&m[b][c].abs()))
                .unwrap();
            m.swap(c, pivot);
            let size = m[c][c].abs();
            let reference = (0..k).map(|i| m[i][i].abs()).fold(0., f64::max);
            if size <= 1e-24 * reference.max(1e-300) {
                ok = false;
                break;
            }
            let pivot = m[c].clone();
            for (r, row) in m.iter_mut().enumerate() {
                if r != c {
                    let f = row[c] / pivot[c];
                    for (value, pivot) in row[c..].iter_mut().zip(&pivot[c..]) {
                        *value -= f * pivot;
                    }
                }
            }
        }
        if !ok {
            continue;
        }
        let mu: Vec<f64> = (0..k).map(|r| m[r][k] / m[r][r]).collect();
        let first = 1. - mu.iter().sum::<f64>();
        if first < 0. || mu.iter().any(|&x| x < 0.) {
            continue;
        }
        let mut x = o;
        for (i, &u) in mu.iter().enumerate() {
            x = add(x, scale(e[i], u));
        }
        let d = norm(x);
        if best.as_ref().is_none_or(|b| d < b.0) {
            best = Some((d, x, ids));
        }
    }
    let (_, x, ids) = best.unwrap_or((norm(s[0]), s[0], vec![0]));
    (x, ids)
}

/// Distance between two hulls, and a nearest point of each.
fn distance(a: &Piece, b: &Piece) -> (f64, P, P) {
    let (pa, pb) = (a.points[0], b.points[0]);
    let mut simplex = vec![(pa, pb, sub(pa, pb))];
    let size = a.scale_bound().max(b.scale_bound());
    let mut last = f64::INFINITY;
    for _ in 0..96 {
        let points: Vec<P> = simplex.iter().map(|s| s.2).collect();
        let (v, ids) = nearest_on_simplex(&points);
        simplex = ids.iter().map(|&i| simplex[i]).collect();
        let vv = dot(v, v);
        if vv.sqrt() <= 1e-13 * size {
            return (0., [0.; 3], [0.; 3]);
        }
        // Four points spanning a v away from the origin add nothing more.
        if simplex.len() == 4 {
            break;
        }
        let (sa, sb) = (a.support(scale(v, -1.)), b.support(v));
        let w = sub(sa, sb);
        if vv - dot(v, w) <= 1e-13 * vv.max(1e-300) || vv >= last {
            break;
        }
        last = vv;
        if simplex.iter().any(|s| s.2 == w) {
            break;
        }
        simplex.push((sa, sb, w));
    }
    let points: Vec<P> = simplex.iter().map(|s| s.2).collect();
    let (v, _) = nearest_on_simplex(&points);
    // Barycentric weights of v recover each hull's witness.
    let (mut pa, mut pb) = ([0.; 3], [0.; 3]);
    let weights = weights(&points, v);
    for (w, s) in weights.iter().zip(&simplex) {
        pa = add(pa, scale(s.0, *w));
        pb = add(pb, scale(s.1, *w));
    }
    (norm(v), pa, pb)
}

fn weights(s: &[P], v: P) -> Vec<f64> {
    if s.len() == 1 {
        return vec![1.];
    }
    // Least squares on the affine hull, as in `nearest_on_simplex`.
    let o = s[0];
    let e: Vec<P> = s[1..].iter().map(|&p| sub(p, o)).collect();
    let k = e.len();
    let mut m = vec![vec![0.; k + 1]; k];
    for r in 0..k {
        for c in 0..k {
            m[r][c] = dot(e[r], e[c]);
        }
        m[r][k] = dot(e[r], sub(v, o));
    }
    for c in 0..k {
        let pivot = m[c].clone();
        for (r, row) in m.iter_mut().enumerate() {
            if r != c && pivot[c] != 0. {
                let f = row[c] / pivot[c];
                for (value, pivot) in row[c..].iter_mut().zip(&pivot[c..]) {
                    *value -= f * pivot;
                }
            }
        }
    }
    let mu: Vec<f64> = (0..k)
        .map(|r| if m[r][r] == 0. { 0. } else { m[r][k] / m[r][r] })
        .collect();
    std::iter::once(1. - mu.iter().sum::<f64>())
        .chain(mu)
        .collect()
}

/// Gap between two pieces, never below zero.
fn gap(a: &Piece, b: &Piece) -> (f64, P) {
    let (d, pa, pb) = distance(a, b);
    let g = d - a.radius - b.radius;
    let toward = if d > 0. {
        scale(sub(pa, pb), 1. / d)
    } else {
        [0.; 3]
    };
    (g.max(0.), add(pb, scale(toward, b.radius)))
}

fn moved(a: &Piece, delta: P, t: f64) -> Piece {
    Piece {
        points: a.points.iter().map(|&p| add(p, scale(delta, t))).collect(),
        radius: a.radius,
        cylinder: a.cylinder,
    }
}

/// First contact fraction of `a` translated by `delta` against `b`.
enum Contact {
    /// The fraction, and how far along the path the reference may sit early:
    /// its threshold over the rate the gap closed at, the sine of incidence.
    At(f64, f64),
    Miss,
    Unsure,
}

fn first_contact(a: &Piece, b: &Piece, delta: P, eps: f64) -> Contact {
    let length = norm(delta);
    let mut t = 0.;
    let mut before: Option<(f64, f64)> = None;
    for _ in 0..400 {
        let (g, _) = gap(&moved(a, delta, t), b);
        if g <= eps {
            let rate = before.map_or(1., |(t0, g0)| (g0 - g) / ((t - t0) * length).max(1e-300));
            return Contact::At(t, eps / rate.clamp(1e-6, 1.));
        }
        before = Some((t, g));
        if length == 0. {
            return Contact::Miss;
        }
        t += g / length;
        if t > 1. {
            return Contact::Miss;
        }
    }
    Contact::Unsure
}

fn turn(q: Quat, v: P) -> P {
    let u = [q.x, q.y, q.z].map(f64::from);
    let cross = |a: P, b: P| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = scale(cross(u, v), 2.);
    add(add(v, scale(t, f64::from(q.w))), cross(u, t))
}

fn place(pose: Pose, local: [f32; 3]) -> P {
    place_wide(pose, local.map(f64::from))
}

fn place_wide(pose: Pose, local: P) -> P {
    let t = [pose.translation.x, pose.translation.y, pose.translation.z].map(f64::from);
    let mut p = add(t, turn(pose.rotation, local));
    if PLANAR_QUERY {
        p[2] = 0.;
    }
    p
}

/// The pieces of one shape at a pose, from the shape's own definition.
fn pieces(w: &World, source: ShapeSource, pose: Pose) -> Vec<Piece> {
    let (hull, extra) = shim::table_geometry(w);
    let swell = |points: Vec<[f32; 3]>, radius: f32| {
        Piece::hull(
            points.into_iter().map(|p| place(pose, p)).collect(),
            radius.into(),
        )
    };
    match source {
        ShapeSource::Primitive(Shape::Sphere { radius }) => vec![swell(vec![[0.; 3]], radius)],
        ShapeSource::Primitive(Shape::Capsule {
            radius,
            half_height,
        }) => vec![swell(
            vec![[0., -half_height, 0.], [0., half_height, 0.]],
            radius,
        )],
        ShapeSource::Primitive(Shape::Box { half }) => {
            let z = if PLANAR_QUERY { 0. } else { half.z };
            let corners = (0..8)
                .map(|i| {
                    [
                        if i & 1 == 0 { -half.x } else { half.x },
                        if i & 2 == 0 { -half.y } else { half.y },
                        if i & 4 == 0 { -z } else { z },
                    ]
                })
                .collect();
            vec![swell(corners, 0.)]
        }
        ShapeSource::Sealed(r) if !PLANAR_QUERY && r.table_kind == 1 && r.ordinal == 1 => {
            candidate_answers::prism_at(pose)
        }
        ShapeSource::Sealed(r) if !PLANAR_QUERY && r.table_kind == 1 && r.ordinal == 2 => {
            candidate_answers::point_hull_at(pose)
        }
        ShapeSource::Sealed(r) if r.table_kind == 1 => vec![swell(hull, 0.)],
        ShapeSource::Sealed(_) => extra.into_iter().map(|p| swell(p, 0.)).collect(),
        ShapeSource::Primitive(_) => Vec::new(),
    }
}

const KINDS: [&str; 9] = [
    "sphere",
    "capsule",
    "box",
    "hull",
    "chain or mesh",
    "compound",
    "tiny",
    "prism",
    "point hull",
];
const QUERIES: [&str; 6] = ["ray", "sweep", "point", "shape", "region", "nearest"];

fn source(kind: usize) -> ShapeSource {
    match kind {
        0 => ShapeSource::Primitive(Shape::Sphere { radius: 0.5 }),
        1 => ShapeSource::Primitive(Shape::Capsule {
            radius: 0.25,
            half_height: 0.5,
        }),
        2 | 5 => ShapeSource::Primitive(Shape::Box {
            half: Vec3::new(0.5, 0.25, 0.375),
        }),
        3 => ShapeSource::Sealed(ShapeRef {
            table_kind: 1,
            ordinal: 0,
        }),
        4 => ShapeSource::Sealed(ShapeRef {
            table_kind: 2,
            ordinal: 0,
        }),
        7 => ShapeSource::convex(1),
        8 => ShapeSource::convex(2),
        _ => ShapeSource::Primitive(Shape::Sphere { radius: 1e-3 }),
    }
}

struct Oracle;
impl Game for Oracle {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, None);
        shim::install_shapes(w);
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f32 {
        (lo + (hi - lo) * self.next()) as f32
    }
}

fn pose_at(x: f32, y: f32, z: f32, angle: f32, axis: Vec3) -> Pose {
    Pose {
        translation: Vec3::new(x, y, if PLANAR_QUERY { 0. } else { z }),
        rotation: Quat::from_axis_angle(if PLANAR_QUERY { Vec3::Z } else { axis }, angle),
        ..Pose::IDENTITY
    }
}

#[derive(Default, Clone, Copy)]
struct Cell {
    /// The largest `1 - cos` between a hit normal and the reference's
    /// direction between nearest points just before contact.
    turn: f64,
    requests: u64,
    compared: u64,
    unsure: u64,
    wrong: u64,
    worst: f64,
}

/// Generated requests against one body each; returns the coverage table and
/// every wrong answer.
/// A wrong answer the survey must refuse, planted in every first hit.
#[derive(Clone, Copy, PartialEq)]
enum Plant {
    None,
    ReversedNormal,
    OtherCollider,
    NanDistance,
}

fn survey(
    worlds: u64,
    shape: Option<usize>,
    plant: Plant,
) -> ([[Cell; 6]; KINDS.len()], Vec<String>) {
    let mut table = [[Cell::default(); 6]; KINDS.len()];
    let mut wrong = Vec::new();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for n in 0..worlds {
        let kind = shape.unwrap_or((n % 7) as usize);
        let far = match n % 5 {
            0 => 0.,
            1 => 1e3,
            2 => 33_554_432.,
            3 => 1e-3,
            _ => 1e6,
        };
        let axis = Vec3::new(rng.range(-1., 1.), rng.range(-1., 1.), rng.range(-1., 1.))
            .normalize_or_zero();
        let axis = if axis == Vec3::ZERO { Vec3::Z } else { axis };
        let pose = pose_at(
            far as f32,
            rng.range(-1., 1.),
            rng.range(-1., 1.),
            rng.range(-3., 3.),
            axis,
        );
        let mut sim = Sim::new::<Oracle>((), n, Identity::default()).unwrap();
        let shapes: Vec<BodyShape> = if kind == 5 {
            let child = |x: f32, turn: f32, s: usize| BodyShape {
                pose: pose_at(x, 0.25, 0.125, turn, Vec3::Y),
                ..BodyShape::new(source(s))
            };
            vec![child(-0.75, 0.5, 2), child(0.75, -0.25, 1)]
        } else {
            vec![BodyShape::new(source(kind))]
        };
        let built = sim.edit(|w| spawn_body(w, BodyDef::new(Motion::Static, pose), &shapes));
        let entity = match built {
            Ok(entity) => entity,
            Err(reason) => {
                wrong.push(format!("{} body refused: {reason:?}", KINDS[kind]));
                continue;
            }
        };
        let colliders: Vec<EntityKey> =
            sim.edit(|w| body_parts(w, entity).map(EntityKey::from_entity).collect());
        if n % 2 == 0 {
            let _ = sim.edit(step);
        }
        let reference: Vec<Piece> = sim.edit(|w| {
            shapes
                .iter()
                .flat_map(|s| {
                    let local = s.pose;
                    let at = Pose {
                        translation: pose.translation + pose.rotation.rotate(local.translation),
                        rotation: pose.rotation * local.rotation,
                        ..Pose::IDENTITY
                    };
                    // Composition in binary32 is the tier's input; place again in binary64.
                    let mut out = pieces(w, s.source, local);
                    for piece in &mut out {
                        for p in &mut piece.points {
                            *p = if kind < 7 {
                                place(pose, p.map(|x| x as f32))
                            } else {
                                place_wide(pose, *p)
                            };
                            let _ = at;
                        }
                    }
                    out
                })
                .collect()
        });
        let centre = [pose.translation.x, pose.translation.y, pose.translation.z].map(f64::from);
        let size = norm(centre) + 2.;
        for q in 0..6 {
            for _ in 0..4 {
                let around = |rng: &mut Rng, r: f64| {
                    Vec3::new(
                        (centre[0] + r * (2. * rng.next() - 1.)) as f32,
                        (centre[1] + r * (2. * rng.next() - 1.)) as f32,
                        if PLANAR_QUERY {
                            0.
                        } else {
                            (centre[2] + r * (2. * rng.next() - 1.)) as f32
                        },
                    )
                };
                let reach = if rng.next() < 0.3 { 0.4 } else { 4. };
                let start = around(&mut rng, reach);
                let toward = around(&mut rng, 0.6);
                let direction = toward - start;
                // Spheres and boxes move, and in the spatial tier the prism and
                // the point hull too.
                let casts: &[usize] = if PLANAR_QUERY { &[0, 2] } else { &[0, 2, 7, 8] };
                let cast = source(casts[(rng.next() * casts.len() as f64) as usize]);
                let cast_pose = pose_at(start.x, start.y, start.z, rng.range(-1., 1.), Vec3::Z);
                let request = match q {
                    0 => Query::Ray {
                        origin: start,
                        direction,
                        max_distance: rng.range(0., 8.),
                    },
                    1 => Query::Sweep {
                        shape: cast,
                        pose: cast_pose,
                        delta: if rng.next() < 0.1 {
                            Vec3::ZERO
                        } else {
                            direction * 2.
                        },
                    },
                    2 => Query::OverlapPoint(if rng.next() < 0.5 { toward } else { start }),
                    3 => Query::OverlapShape {
                        shape: cast,
                        pose: cast_pose,
                    },
                    4 => {
                        let r = Vec3::splat(rng.range(0., 0.6));
                        Query::OverlapRegion {
                            min: start - r,
                            max: start + r,
                        }
                    }
                    _ => Query::Nearest {
                        point: start,
                        max_distance: rng.range(0., 6.),
                    },
                };
                let cell = &mut table[kind][q];
                cell.requests += 1;
                let answer = sim.edit(|w| query(w, request, QueryFilter::ALL, 4));
                let Ok(mut answer) = answer else {
                    wrong.push(format!(
                        "{} {} refused {answer:?} {request:?}",
                        KINDS[kind], QUERIES[q]
                    ));
                    cell.wrong += 1;
                    continue;
                };
                if let Some(hit) = answer.first_mut() {
                    match plant {
                        Plant::None => {}
                        Plant::ReversedNormal => hit.normal = -hit.normal,
                        Plant::OtherCollider => hit.collider = EntityKey::default(),
                        Plant::NanDistance => hit.distance = f32::NAN,
                    }
                }
                // Every hit names this body and one of its colliders, and
                // every number in it is finite, whatever the reference says.
                let named = answer.iter().all(|h| {
                    let v = |p: Vec3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
                    h.body == EntityKey::from_entity(entity)
                        && colliders.contains(&h.collider)
                        && h.distance.is_finite()
                        && h.fraction.is_finite()
                        && v(h.point)
                        && v(h.normal)
                });
                if !named {
                    cell.wrong += 1;
                    wrong.push(format!(
                        "{} {} answered another collider or a non-finite value {answer:?} {request:?}",
                        KINDS[kind], QUERIES[q]
                    ));
                    continue;
                }
                let mut early = 0.;
                let mut normal = None;
                let expected =
                    sim.edit(|w| expect(w, request, &reference, size, &mut early, &mut normal));
                let Some(expected) = expected else {
                    cell.unsure += 1;
                    continue;
                };
                cell.compared += 1;
                let got = answer.first().map(|h| f64::from(h.distance));
                let tolerance = 1e-5 * (1. + expected.unwrap_or(0.)) + size * TOLERANCE + early;
                let mut error = match (got, expected) {
                    (Some(a), Some(b)) => (a - b).abs() / tolerance,
                    (None, None) => 0.,
                    _ => f64::INFINITY,
                };
                let witnessed = matches!(q, 0 | 1 | 5);
                if let (Some(hit), Some(d), true) = (answer.first(), expected, witnessed) {
                    // A ray's, sweep's or nearest answer's point is on the
                    // body, and a ray's or sweep's normal is the reference's
                    // contact normal where the reference has one.
                    let _ = d;
                    let at = Piece::hull(
                        vec![[hit.point.x, hit.point.y, hit.point.z].map(f64::from)],
                        0.,
                    );
                    let off = reference
                        .iter()
                        .map(|b| gap(&at, b).0)
                        .fold(f64::INFINITY, f64::min);
                    // A binary32 point is within half a unit in the last place
                    // of each coordinate.
                    let largest = hit
                        .point
                        .x
                        .abs()
                        .max(hit.point.y.abs())
                        .max(hit.point.z.abs());
                    let spacing = f64::from(largest) * 2f64.powi(-24) * 3f64.sqrt();
                    error = error.max(off / (tolerance + spacing));
                    if let Some(n) = normal {
                        // The normal faces the mover and supports a piece the
                        // point is on: at an edge or a corner any normal of a
                        // supporting plane there is right, not only the
                        // reference's.
                        let got = [hit.normal.x, hit.normal.y, hit.normal.z].map(f64::from);
                        let got = scale(got, 1. / norm(got).max(1e-300));
                        let p = at.points[0];
                        let ptol = tolerance + spacing;
                        let supports = reference.iter().any(|b| {
                            let reach = b.points.iter().map(|q| norm(sub(*q, b.points[0])));
                            let width = reach.fold(0., f64::max) + b.radius;
                            gap(&at, b).0 <= ptol
                                && dot(got, sub(b.support(got), p)) + b.radius
                                    <= ptol + 1e-5 * (1. + width)
                        });
                        cell.turn = cell.turn.max(1. - dot(got, n));
                        if !(dot(got, n) > 0. && supports) {
                            error = f64::INFINITY;
                        }
                    }
                }
                if !error.is_finite() {
                    error = f64::INFINITY;
                }
                cell.worst = cell.worst.max(error.min(1e9));
                if !(error <= 1.) {
                    cell.wrong += 1;
                    wrong.push(format!(
                        "{} {} got {got:?} expected {expected:?} hit {:?} reference normal {normal:?} {request:?} body {pose:?}",
                        KINDS[kind], QUERIES[q], answer.first()
                    ));
                }
            }
        }
    }
    (table, wrong)
}

/// The reference distance of the nearest hit, `Some(None)` for none, or
/// `None` where the request grazes within the tolerance and either is right.
fn expect(
    w: &World,
    request: Query,
    body: &[Piece],
    size: f64,
    early: &mut f64,
    normal: &mut Option<P>,
) -> Option<Option<f64>> {
    let eps = 1e-13 * size + 1e-12;
    let v = |p: Vec3| {
        let mut out = [p.x, p.y, p.z].map(f64::from);
        if PLANAR_QUERY {
            out[2] = 0.;
        }
        out
    };
    let point = |p: P| Piece::hull(vec![p], 0.);
    let cast = |source, pose| {
        let mut out = pieces(w, source, pose);
        out.pop().unwrap()
    };
    let (a, delta) = match request {
        Query::Ray {
            origin,
            direction,
            max_distance,
        } => {
            let d = v(direction);
            let d = scale(d, f64::from(max_distance) / norm(d));
            (point(v(origin)), d)
        }
        Query::Sweep { shape, pose, delta } => (cast(shape, pose), v(delta)),
        Query::OverlapPoint(p) => (point(v(p)), [0.; 3]),
        Query::OverlapShape { shape, pose } => (cast(shape, pose), [0.; 3]),
        Query::OverlapRegion { min, max } => {
            let (lo, hi) = (v(min), v(max));
            let points = (0..8)
                .map(|i| [0, 1, 2].map(|k| if i & (1 << k) == 0 { lo[k] } else { hi[k] }))
                .collect();
            (Piece::hull(points, 0.), [0.; 3])
        }
        Query::Nearest {
            point: p,
            max_distance,
        } => {
            let g = body
                .iter()
                .map(|b| gap(&point(v(p)), b).0)
                .fold(f64::INFINITY, f64::min);
            let max = f64::from(max_distance);
            let tolerance = 1e-5 * (1. + max) + 1e-12 * size;
            if (g - max).abs() <= tolerance {
                return None;
            }
            return Some((g <= max).then_some(g));
        }
    };
    let length = norm(delta);
    let mut best: Option<f64> = None;
    for b in body {
        match first_contact(&a, b, delta, eps) {
            Contact::At(t, u) => {
                if best.is_none_or(|x| t * length < x) {
                    best = Some(t * length);
                    *early = u;
                    // The direction from the body to the mover a little before
                    // they meet; none for a start already touching.
                    *normal = (t > 0. && length > 0.)
                        .then(|| {
                            // A thousandth of a unit of travel back: far above
                            // the binary64 spacing at 2^25, near enough that the
                            // nearest features are those that meet.
                            let back = (t - 1e-3 / length).max(0.);
                            let (d, pa, pb) = distance(&moved(&a, delta, back), b);
                            (d > 0.).then(|| scale(sub(pa, pb), 1. / d))
                        })
                        .flatten();
                }
            }
            Contact::Miss => {
                // A near miss is a graze either answer may take.
                let near = (0..=64)
                    .map(|i| gap(&moved(&a, delta, f64::from(i) / 64.), b).0)
                    .fold(f64::INFINITY, f64::min);
                if near <= 1e-5 * (1. + length) + 1e-12 * size {
                    return None;
                }
            }
            Contact::Unsure => return None,
        }
    }
    Some(best)
}

#[test]
#[ignore = "the generated oracle runs hourly"]
fn every_query_kind_meets_the_independent_reference() {
    let (table, wrong) = survey(700, None, Plant::None);
    println!("kind | {}", QUERIES.join(" | "));
    for (k, row) in table.iter().take(7).enumerate() {
        let cells: Vec<String> = row
            .iter()
            .map(|c| {
                format!(
                    "{}/{} unsure {} wrong {} worst {:.3} turn {:.1e}",
                    c.compared, c.requests, c.unsure, c.wrong, c.worst, c.turn
                )
            })
            .collect();
        println!("{} | {}", KINDS[k], cells.join(" | "));
    }
    for line in wrong.iter().take(60) {
        println!("{line}");
    }
    let compared: u64 = table.iter().flatten().map(|c| c.compared).sum();
    println!("{compared} compared, {} wrong", wrong.len());
    assert!(
        compared >= 10_000 / 4,
        "the reference compared only {compared}"
    );
    assert!(wrong.is_empty(), "{} wrong answers", wrong.len());
}

#[test]
#[ignore = "the generated prism answers run hourly"]
fn prism_queries_meet_the_independent_reference() {
    check_added_shape(7);
}

#[test]
#[ignore = "the generated point hull answers run hourly"]
fn point_hull_queries_meet_the_independent_reference() {
    check_added_shape(8);
}

fn check_added_shape(kind: usize) {
    if PLANAR_QUERY {
        return;
    }
    let (table, wrong) = survey(100, Some(kind), Plant::None);
    println!("{}:", KINDS[kind]);
    for (name, cell) in QUERIES.into_iter().zip(table[kind]) {
        println!(
            "{name}: {}/{} compared, {} unsure, {} wrong, worst {:.4} of tolerance, normal turn {:.1e}",
            cell.compared, cell.requests, cell.unsure, cell.wrong, cell.worst, cell.turn
        );
        assert_eq!(cell.requests, 400);
        assert!(cell.compared >= 320);
    }
    for line in wrong.iter().take(30) {
        println!("{line}");
    }
    assert!(
        wrong.is_empty(),
        "{} wrong {} answers",
        wrong.len(),
        KINDS[kind]
    );
}

/// A reversed normal, another collider and a non-finite distance, each
/// planted in every first hit, are refused, on the earlier kinds and the
/// added hulls.
#[test]
#[ignore = "negative controls for the hourly reference"]
fn planted_wrong_answers_are_refused() {
    let kinds: &[usize] = if PLANAR_QUERY { &[3] } else { &[3, 7, 8] };
    for &kind in kinds {
        for plant in [
            Plant::ReversedNormal,
            Plant::OtherCollider,
            Plant::NanDistance,
        ] {
            let (table, wrong) = survey(10, Some(kind), plant);
            let compared: u64 = table[kind].iter().map(|c| c.compared).sum();
            let hits = wrong.len();
            println!("{} planted answer refused {hits} times", KINDS[kind]);
            assert!(
                hits > 0 && compared > 0,
                "{} passes a planted answer",
                KINDS[kind]
            );
        }
    }
}

/// Four answers once wrong (a ray across a diagonal segment, a vertex at its
/// node bound, a box far from the origin, a start inside), and enormous or
/// non-finite requests, which are refused by name and never panic.
#[test]
fn the_named_answers_are_right_and_enormous_requests_are_refused() {
    let mut sim = Sim::new::<Oracle>((), 5, Identity::default()).unwrap();
    let close = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "{a} differs from {b}");
    // A ray across the middle of a diagonal chain segment.
    if sim.edit(shim::install_diagonal_chain) {
        sim.edit(|w| {
            spawn_body(
                w,
                BodyDef::new(Motion::Static, Pose::IDENTITY),
                &[BodyShape::new(source(4))],
            )
            .unwrap();
            let ray = Query::Ray {
                origin: Vec3::new(0., 1., 0.),
                direction: Vec3::X,
                max_distance: 4.,
            };
            let hit = query(w, ray, QueryFilter::ALL, 1).unwrap();
            assert_eq!(hit.len(), 1, "the ray crosses the segment at (1, 1)");
            close(hit[0].distance, 1.);
            assert!(hit[0].normal.x < 0., "the normal faces the incident ray");
        });
    }
    // A triangle vertex just above its node's rounded midpoint.
    let mut sim = Sim::new::<Oracle>((), 5, Identity::default()).unwrap();
    if sim.edit(shim::install_sliver_mesh) {
        sim.edit(|w| {
            spawn_body(
                w,
                BodyDef::new(Motion::Static, Pose::IDENTITY),
                &[BodyShape::new(source(4))],
            )
            .unwrap();
            let vertex = Vec3::new(1f32.next_up(), 1., 0.);
            let hit = query(w, Query::OverlapPoint(vertex), QueryFilter::ALL, 1).unwrap();
            assert_eq!(hit.len(), 1, "the point at the vertex meets the triangle");
        });
    }
    // A box far from the origin, and a ray that starts inside a sphere.
    let mut sim = Sim::new::<Oracle>((), 5, Identity::default()).unwrap();
    sim.edit(|w| {
        let far = pose_at(33_554_432., 0., 0., 0., Vec3::Z);
        let half = Vec3::new(0.5, 0.5, 0.5);
        spawn_body(
            w,
            BodyDef::new(Motion::Static, far),
            &[BodyShape::new(Shape::Box { half })],
        )
        .unwrap();
        let near = Query::Nearest {
            point: Vec3::new(33_554_432., 4., 0.),
            max_distance: 5.,
        };
        let hit = query(w, near, QueryFilter::ALL, 1).unwrap();
        assert_eq!(hit.len(), 1);
        close(hit[0].distance, 3.5);
        spawn_body(
            w,
            BodyDef::new(Motion::Static, Pose::IDENTITY),
            &[BodyShape::new(Shape::Sphere { radius: 1. })],
        )
        .unwrap();
        let ray = Query::Ray {
            origin: Vec3::new(0.5, 0., 0.),
            direction: -Vec3::X,
            max_distance: 0.25,
        };
        let hit = query(w, ray, QueryFilter::ALL, 1).unwrap();
        assert_eq!(hit[0].distance, 0.);
        assert_eq!(
            hit[0].point,
            Vec3::new(0.5, 0., 0.),
            "a start inside answers its origin"
        );
    });
    // Enormous and non-finite requests: a named refusal or an answer, no panic.
    let values = [
        f32::NAN,
        f32::INFINITY,
        -f32::INFINITY,
        f32::MAX,
        -f32::MAX,
        1e38,
        3e38,
    ];
    let mut answered = 0;
    for &x in &values {
        for request in [
            Query::Ray {
                origin: Vec3::new(x, 0., 0.),
                direction: Vec3::X,
                max_distance: 1.,
            },
            Query::Ray {
                origin: Vec3::ZERO,
                direction: Vec3::new(x, 1., 0.),
                max_distance: x,
            },
            Query::Sweep {
                shape: source(0),
                pose: pose_at(x, 0., 0., 0., Vec3::Z),
                delta: Vec3::new(x, 0., 0.),
            },
            Query::OverlapPoint(Vec3::splat(x)),
            Query::OverlapShape {
                shape: source(2),
                pose: pose_at(0., x, 0., 0., Vec3::Z),
            },
            Query::OverlapRegion {
                min: Vec3::splat(-x.abs()),
                max: Vec3::splat(x.abs()),
            },
            Query::Nearest {
                point: Vec3::new(0., x, 0.),
                max_distance: x,
            },
        ] {
            let result = catch_unwind(AssertUnwindSafe(|| {
                sim.edit(|w| query(w, request, QueryFilter::ALL, 2))
            }));
            match result {
                Ok(Ok(_)) => answered += 1,
                Ok(Err(StepError::Invalid(_))) => {}
                Ok(Err(other)) => panic!("{request:?} refused without a name: {other:?}"),
                Err(_) => panic!("{request:?} panicked"),
            }
        }
    }
    println!("{answered} enormous requests answered, the rest refused by name");
}
