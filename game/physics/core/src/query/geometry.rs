use exact_game_math::{Quat, Vec3};
use std::ops::{Add, Div, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point(pub [f64; 3]);

impl From<Vec3> for Point {
    fn from(v: Vec3) -> Self {
        Self([v.x.into(), v.y.into(), v.z.into()])
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + other.0[i]))
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] - other.0[i]))
    }
}

impl Neg for Point {
    type Output = Self;

    fn neg(self) -> Self {
        Self(self.0.map(|x| -x))
    }
}

impl Mul<f64> for Point {
    type Output = Self;

    fn mul(self, scalar: f64) -> Self {
        Self(self.0.map(|x| x * scalar))
    }
}

impl Div<f64> for Point {
    type Output = Self;

    fn div(self, scalar: f64) -> Self {
        Self(self.0.map(|x| x / scalar))
    }
}

/// A binary32 rotation applied in binary64, so that a translation added
/// afterwards loses nothing of the turned point.
pub fn turn(q: Quat, v: Point) -> Point {
    let u = Point([q.x, q.y, q.z].map(f64::from));
    let t = u.cross(v) * 2.;
    v + t * f64::from(q.w) + u.cross(t)
}

impl Point {
    pub const ZERO: Self = Self([0.; 3]);

    pub fn dot(self, other: Self) -> f64 {
        let [x, y, z] = self.0;
        let [a, b, c] = other.0;
        x * a + y * b + z * c
    }

    fn cross(self, other: Self) -> Self {
        let [x, y, z] = self.0;
        let [a, b, c] = other.0;
        Self([y * c - z * b, z * a - x * c, x * b - y * a])
    }

    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }

    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }

    pub fn unit(self) -> Self {
        let length = self.length();
        if length == 0. {
            Self::ZERO
        } else {
            self / length
        }
    }

    pub fn to_vec(self) -> Vec3 {
        let [x, y, z] = self.0.map(|x| crate::norm_zero(x as f32));
        Vec3::new(x, y, z)
    }
}

struct Face {
    indices: Vec<usize>,
    outward: Point,
}

pub struct Convex {
    pub vertices: Vec<Point>,
    edges: Vec<[usize; 2]>,
    faces: Vec<Face>,
    solid: bool,
    pub radius: f64,
}

impl Convex {
    fn empty(vertices: Vec<Point>, radius: f64) -> Self {
        Self {
            vertices,
            edges: Vec::new(),
            faces: Vec::new(),
            solid: false,
            radius,
        }
    }

    pub fn rounded(vertices: Vec<Point>, radius: f64) -> Self {
        let mut core = Self::empty(vertices, radius);
        if core.vertices.len() == 2 && core.vertices[0] != core.vertices[1] {
            core.edges.push([0, 1]);
        }
        core
    }

    pub fn planar(vertices: Vec<Point>, radius: f64) -> Self {
        if vertices.len() < 3 {
            let mut core = Self::rounded(vertices, radius);
            // A planar segment has two sides; a path meets either one where it
            // crosses the segment, whatever the rounding of the crossing.
            if let [[i, j]] = core.edges[..] {
                let Point([x, y, _]) = core.vertices[j] - core.vertices[i];
                let outward = Point([y, -x, 0.]).unit();
                core.faces.push(Face {
                    indices: vec![i, j],
                    outward,
                });
                core.faces.push(Face {
                    indices: vec![j, i],
                    outward: -outward,
                });
            }
            return core;
        }
        let mut core = Self::empty(vertices, radius);
        let len = core.vertices.len();
        for i in 0..len {
            let j = (i + 1) % len;
            let Point([x, y, _]) = core.vertices[j] - core.vertices[i];
            core.faces.push(Face {
                indices: vec![i, j],
                outward: Point([y, -x, 0.]).unit(),
            });
            core.edges.push([i, j]);
        }
        core.solid = true;
        core
    }

    /// A closed convex volume or a single planar facet. Faces wind outward.
    pub fn spatial(
        vertices: Vec<Point>,
        faces: impl IntoIterator<Item = Vec<usize>>,
        edges: Vec<[usize; 2]>,
        solid: bool,
    ) -> Self {
        let mut core = Self::empty(vertices, 0.);
        core.edges = edges;
        core.solid = solid;
        for indices in faces {
            let [a, b, c] = [indices[0], indices[1], indices[2]].map(|i| core.vertices[i]);
            let outward = (b - a).cross(c - a).unit();
            if outward != Point::ZERO {
                if !solid {
                    core.faces.push(Face {
                        indices: indices.iter().copied().rev().collect(),
                        outward: -outward,
                    });
                }
                core.faces.push(Face { indices, outward });
            }
        }
        core
    }

    fn segment(&self, edge: [usize; 2]) -> [Point; 2] {
        edge.map(|i| self.vertices[i])
    }

    fn contains(&self, p: Point, work: &mut Work) -> bool {
        self.solid
            && self.faces.iter().all(|face| {
                work.feature();
                (p - self.vertices[face.indices[0]]).dot(face.outward) <= 0.
            })
    }

    fn closest_core(&self, p: Point, work: &mut Work) -> Point {
        if self.contains(p, work) {
            return p;
        }
        let mut best = self.vertices[0];
        let mut distance = (p - best).length_squared();
        let mut choose = |point: Point| {
            let squared = (p - point).length_squared();
            if squared < distance {
                best = point;
                distance = squared;
            }
        };
        for &v in &self.vertices[1..] {
            work.feature();
            choose(v);
        }
        for &edge in &self.edges {
            work.feature();
            let [a, b] = self.segment(edge);
            let axis = b - a;
            let len = axis.length_squared();
            if len > 0. {
                choose(a + axis * ((p - a).dot(axis) / len).clamp(0., 1.));
            }
        }
        for face in &self.faces {
            work.feature();
            let projected =
                p - face.outward * (p - self.vertices[face.indices[0]]).dot(face.outward);
            if face.has(self, projected, work) {
                choose(projected);
            }
        }
        best
    }

    pub fn nearest(&self, point: Point, work: &mut Work) -> Witness {
        let core = self.closest_core(point, work);
        let direction = point - core;
        let length = direction.length();
        if length <= self.radius {
            Witness {
                travel: 0.,
                point,
                normal: Point::ZERO,
            }
        } else {
            let normal = direction / length;
            Witness {
                travel: length - self.radius,
                point: core + normal * self.radius,
                normal,
            }
        }
    }
}

impl Face {
    fn has(&self, core: &Convex, p: Point, work: &mut Work) -> bool {
        let face = &self.indices;
        if let &[i, j] = face.as_slice() {
            let a = core.vertices[i];
            let axis = core.vertices[j] - a;
            let projection = (p - a).dot(axis);
            return 0. <= projection && projection <= axis.length_squared();
        }
        (0..face.len()).all(|i| {
            work.feature();
            let a = core.vertices[face[i]];
            let b = core.vertices[face[(i + 1) % face.len()]];
            let edge = b - a;
            let relative = p - a;
            let side = edge.cross(relative).dot(self.outward);
            side >= -8. * f64::EPSILON * edge.length() * relative.length()
        })
    }
}

#[derive(Default)]
pub struct Work {
    #[cfg(debug_assertions)]
    pub counts: super::QueryWork,
}

impl Work {
    #[inline]
    pub fn feature(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counts.feature_tests += 1;
        }
    }
}

#[derive(Clone, Copy)]
pub struct Witness {
    /// Segment fraction for a sweep, distance for nearest point.
    pub travel: f64,
    pub point: Point,
    pub normal: Point,
}

struct Closest {
    squared: f64,
    a: Point,
    b: Point,
}

impl Closest {
    fn choose(&mut self, a: Point, b: Point) {
        let squared = (a - b).length_squared();
        if squared < self.squared {
            *self = Self { squared, a, b };
        }
    }
}

fn closest_cores(a: &Convex, b: &Convex, work: &mut Work) -> Closest {
    let mut best = Closest {
        squared: f64::INFINITY,
        a: Point::ZERO,
        b: Point::ZERO,
    };
    for &point in &a.vertices {
        work.feature();
        best.choose(point, b.closest_core(point, work));
    }
    for &point in &b.vertices {
        work.feature();
        best.choose(a.closest_core(point, work), point);
    }
    for &a_edge in &a.edges {
        let a = a.segment(a_edge);
        for &b_edge in &b.edges {
            work.feature();
            let b = b.segment(b_edge);
            if let Some(pair) = EdgePair::new(a, b) {
                if let Some((p, q)) = pair.closest(Point::ZERO) {
                    best.choose(p, q);
                }
            }
        }
    }
    // Edges can pierce a face while every vertex is outside both cores.
    for (one, other) in [(a, b), (b, a)] {
        for &edge in &one.edges {
            let [p, q] = one.segment(edge);
            for face in &other.faces {
                work.feature();
                let d = q - p;
                let speed = face.outward.dot(d);
                if speed == 0. {
                    continue;
                }
                let t = (other.vertices[face.indices[0]] - p).dot(face.outward) / speed;
                if (0. ..=1.).contains(&t) {
                    let point = p + d * t;
                    if face.has(other, point, work) {
                        best.choose(point, point);
                    }
                }
            }
        }
    }
    best
}

struct EdgePair {
    a: Point,
    b: Point,
    u: Point,
    v: Point,
    n: Point,
    uu: f64,
    vv: f64,
    uv: f64,
    denominator: f64,
}

impl EdgePair {
    fn new([a, end_a]: [Point; 2], [b, end_b]: [Point; 2]) -> Option<Self> {
        let (u, v) = (end_a - a, end_b - b);
        let n = u.cross(v);
        let denominator = n.length_squared();
        (denominator != 0.).then(|| Self {
            a,
            b,
            u,
            v,
            n: n / denominator.sqrt(),
            uu: u.length_squared(),
            vv: v.length_squared(),
            uv: u.dot(v),
            denominator,
        })
    }

    fn closest(&self, delta: Point) -> Option<(Point, Point)> {
        let a = self.a + delta;
        let gap = a - self.b;
        let d = self.u.dot(gap);
        let e = self.v.dot(gap);
        let t = (self.uv * e - self.vv * d) / self.denominator;
        let s = (self.uu * e - self.uv * d) / self.denominator;
        ((0. ..=1.).contains(&t) && (0. ..=1.).contains(&s))
            .then(|| (a + self.u * t, self.b + self.v * s))
    }
}

fn quadratic(p: Point, velocity: Point, radius: f64) -> Option<[f64; 2]> {
    let speed = velocity.length_squared();
    if speed == 0. {
        return None;
    }
    let midpoint = -p.dot(velocity) / speed;
    let at = p + velocity * midpoint;
    let radial = radius * radius - at.length_squared();
    if radial < 0. {
        return None;
    }
    let reach = (radial / speed).sqrt();
    Some([midpoint - reach, midpoint + reach])
}

struct Sweep {
    delta: Point,
    radius: f64,
    target_radius: f64,
    best: Option<Witness>,
}

impl Sweep {
    fn valid_time(&self, t: f64) -> bool {
        (0. ..=1.).contains(&t) && self.best.is_none_or(|hit| t < hit.travel)
    }

    fn hit(&mut self, t: f64, a: Point, b: Point, normal: Point) {
        // The normal points from the target toward the cast.
        let normal = if normal == Point::ZERO {
            (a - b).unit()
        } else {
            normal
        };
        let normal = if normal == Point::ZERO {
            -self.delta.unit()
        } else {
            normal
        };
        self.best = Some(Witness {
            travel: t,
            point: b + normal * self.target_radius,
            normal,
        });
    }

    fn vertex_faces(&mut self, vertices: &Convex, other: &Convex, reverse: bool, work: &mut Work) {
        let delta = if reverse { -self.delta } else { self.delta };
        for &v in &vertices.vertices {
            for face in &other.faces {
                work.feature();
                let speed = delta.dot(face.outward);
                if speed >= 0. {
                    continue;
                }
                let d = (v - other.vertices[face.indices[0]]).dot(face.outward);
                let t = (self.radius - d) / speed;
                if !self.valid_time(t) {
                    continue;
                }
                let a = v + delta * t;
                let b = a - face.outward * self.radius;
                if face.has(other, b, work) {
                    if reverse {
                        self.hit(t, b - delta * t, v, -face.outward);
                    } else {
                        self.hit(t, a, b, face.outward);
                    }
                }
            }
        }
    }

    fn vertex_edges(&mut self, vertices: &Convex, other: &Convex, reverse: bool, work: &mut Work) {
        let delta = if reverse { -self.delta } else { self.delta };
        for &v in &vertices.vertices {
            for &edge in &other.edges {
                work.feature();
                let [p, q] = other.segment(edge);
                let axis = (q - p).unit();
                let perpendicular = |v: Point| v - axis * v.dot(axis);
                if let Some(times) =
                    quadratic(perpendicular(v - p), perpendicular(delta), self.radius)
                {
                    for t in times {
                        if !self.valid_time(t) {
                            continue;
                        }
                        let a = v + delta * t;
                        let d = (a - p).dot(axis);
                        if 0. <= d && d <= (q - p).length() {
                            let b = p + axis * d;
                            // A caster with no radius meets the edge at a point:
                            // the difference of two equal points has no direction,
                            // so the normal faces back along the motion.
                            let normal = match self.radius > 0. {
                                true => Point::ZERO,
                                false => -perpendicular(delta).unit(),
                            };
                            if reverse {
                                self.hit(t, b - delta * t, v, -normal);
                            } else {
                                self.hit(t, a, b, normal);
                            }
                        }
                    }
                }
            }
        }
    }

    fn edge_edges(&mut self, a: &Convex, b: &Convex, work: &mut Work) {
        for &edge_a in &a.edges {
            for &edge_b in &b.edges {
                work.feature();
                let Some(pair) = EdgePair::new(a.segment(edge_a), b.segment(edge_b)) else {
                    continue;
                };
                let speed = self.delta.dot(pair.n);
                if speed == 0. {
                    continue;
                }
                let normal = if speed < 0. { pair.n } else { -pair.n };
                let t = (self.radius - (pair.a - pair.b).dot(normal)) / self.delta.dot(normal);
                if self.valid_time(t) {
                    if let Some((p, q)) = pair.closest(self.delta * t) {
                        self.hit(t, p, q, normal);
                    }
                }
            }
        }
    }
}

/// The first contact after a translation, including contact at either end.
pub fn sweep(a: &Convex, b: &Convex, delta: Point, work: &mut Work) -> Option<Witness> {
    let radius = a.radius + b.radius;
    let closest = closest_cores(a, b, work);
    if closest.squared <= radius * radius {
        let normal = (closest.a - closest.b).unit();
        // A ray or a point that starts inside answers its own origin.
        let point = match a.vertices[..] {
            [origin] if a.radius == 0. => origin,
            _ => closest.b + normal * b.radius,
        };
        return Some(Witness {
            travel: 0.,
            point,
            normal,
        });
    }
    if delta == Point::ZERO {
        return None;
    }
    let mut sweep = Sweep {
        delta,
        radius,
        target_radius: b.radius,
        best: None,
    };
    sweep.vertex_faces(a, b, false, work);
    sweep.vertex_faces(b, a, true, work);
    sweep.edge_edges(a, b, work);
    sweep.vertex_edges(a, b, false, work);
    sweep.vertex_edges(b, a, true, work);
    for &p in &a.vertices {
        for &q in &b.vertices {
            work.feature();
            if let Some([t, _]) = quadratic(p - q, delta, radius) {
                if sweep.valid_time(t) {
                    sweep.hit(t, p + delta * t, q, Point::ZERO);
                }
            }
        }
    }
    sweep.best
}
