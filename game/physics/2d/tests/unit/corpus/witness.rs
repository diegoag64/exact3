//! Separation of authored convex parts, computed apart from the runtime's
//! geometry: every face normal, every crossed edge pair and every closest
//! feature pair is a candidate axis, so the largest gap is the true one.
use exact_game_math::{Pose, Quat, Vec3};

#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub points: Vec<Vec3>,
    pub edges: Vec<[usize; 2]>,
    pub faces: Vec<Vec3>,
    pub radius: f32,
}

impl Part {
    /// A point or a segment, rounded by `radius`.
    pub fn rounded(points: Vec<Vec3>, radius: f32) -> Self {
        let edges = if points.len() == 2 {
            vec![[0, 1]]
        } else {
            vec![]
        };
        Self {
            points,
            edges,
            faces: vec![],
            radius,
        }
    }

    /// A box with half extents `half`, placed by `local` in its body.
    pub fn cuboid(half: Vec3, local: Pose) -> Self {
        let points = (0..8)
            .map(|i: usize| {
                let s = |bit: usize| if i & bit == 0 { -1. } else { 1. };
                local.transform(Vec3::new(s(1) * half.x, s(2) * half.y, s(4) * half.z))
            })
            .collect();
        let mut edges = vec![];
        for i in 0..8usize {
            for bit in [1, 2, 4] {
                if i & bit == 0 {
                    edges.push([i, i | bit]);
                }
            }
        }
        let faces = [Vec3::X, Vec3::Y, Vec3::Z]
            .map(|v| local.rotation.rotate(v))
            .to_vec();
        Self {
            points,
            edges,
            faces,
            radius: 0.,
        }
    }

    /// A flat convex polygon or a one-sided segment in the XY plane.
    pub fn planar(points: Vec<Vec3>) -> Self {
        let n = points.len();
        let edges: Vec<[usize; 2]> = if n == 2 {
            vec![[0, 1]]
        } else {
            (0..n).map(|i| [i, (i + 1) % n]).collect()
        };
        let faces = edges
            .iter()
            .map(|&[a, b]| {
                let d = points[b] - points[a];
                Vec3::new(-d.y, d.x, 0.).normalize_or_zero()
            })
            .collect();
        Self {
            points,
            edges,
            faces,
            radius: 0.,
        }
    }

    /// A triangle, front face counterclockwise.
    pub fn triangle(points: [Vec3; 3]) -> Self {
        let [a, b, c] = points;
        Self {
            points: points.to_vec(),
            edges: vec![[0, 1], [1, 2], [2, 0]],
            faces: vec![(b - a).cross(c - a).normalize_or_zero()],
            radius: 0.,
        }
    }

    pub fn placed(&self, pose: Pose) -> Self {
        Self {
            points: self.points.iter().map(|&p| pose.transform(p)).collect(),
            edges: self.edges.clone(),
            faces: self
                .faces
                .iter()
                .map(|&n| pose.rotation.rotate(n))
                .collect(),
            radius: self.radius,
        }
    }

    fn interval(&self, n: Vec3) -> (f32, f32) {
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for p in &self.points {
            let d = p.dot(n);
            lo = lo.min(d);
            hi = hi.max(d);
        }
        (lo - self.radius, hi + self.radius)
    }

    fn features(&self) -> impl Iterator<Item = [Vec3; 2]> + '_ {
        let vertices = self.points.iter().map(|&p| [p, p]);
        let edges = self
            .edges
            .iter()
            .map(|&[a, b]| [self.points[a], self.points[b]]);
        vertices.chain(edges)
    }

    /// The centre of the part's points.
    pub fn centre(&self) -> Vec3 {
        self.points.iter().fold(Vec3::ZERO, |s, &p| s + p) / self.points.len() as f32
    }

    /// Whether `p`, projected along the face normal, lies within this flat surface.
    pub fn covers(&self, p: Vec3) -> bool {
        let n = self.faces[0];
        let q = p - n * (p - self.points[0]).dot(n);
        if self.points.len() == 2 {
            let d = self.points[1] - self.points[0];
            let t = (q - self.points[0]).dot(d) / d.length_squared();
            return (0. ..=1.).contains(&t);
        }
        (0..self.points.len()).all(|i| {
            let a = self.points[i];
            let b = self.points[(i + 1) % self.points.len()];
            (b - a).cross(q - a).dot(n) >= 0.
        })
    }
}

fn closest_on(p: Vec3, [a, b]: [Vec3; 2]) -> Vec3 {
    let d = b - a;
    let l = d.length_squared();
    if l == 0. {
        return a;
    }
    a + d * ((p - a).dot(d) / l).clamp(0., 1.)
}

/// Closest points of two segments, either of which may be a point.
fn closest(s: [Vec3; 2], t: [Vec3; 2]) -> (Vec3, Vec3) {
    let (d1, d2, r) = (s[1] - s[0], t[1] - t[0], s[0] - t[0]);
    let (a, e, f) = (d1.dot(d1), d2.dot(d2), d2.dot(r));
    let (u, v) = if a == 0. && e == 0. {
        (0., 0.)
    } else if a == 0. {
        (0., (f / e).clamp(0., 1.))
    } else {
        let c = d1.dot(r);
        if e == 0. {
            ((-c / a).clamp(0., 1.), 0.)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut u = if denom > 0. {
                ((b * f - c * e) / denom).clamp(0., 1.)
            } else {
                0.
            };
            let mut v = (b * u + f) / e;
            if v < 0. {
                v = 0.;
                u = (-c / a).clamp(0., 1.);
            } else if v > 1. {
                v = 1.;
                u = ((b - c) / a).clamp(0., 1.);
            }
            (u, v)
        }
    };
    let p = s[0] + d1 * u;
    let _ = v;
    (p, closest_on(p, t))
}

/// The largest gap between two placed parts over every candidate axis, and that
/// axis pointing from `a` to `b`. Negative is the least overlap. `planar` keeps
/// axes in the XY plane.
pub(crate) fn separation(a: &Part, b: &Part, planar: bool) -> (f32, Vec3) {
    let mut best = (f32::NEG_INFINITY, Vec3::Y);
    let mut test = |axis: Vec3| {
        let axis = if planar {
            Vec3::new(axis.x, axis.y, 0.)
        } else {
            axis
        };
        let n = axis.normalize_or_zero();
        if n == Vec3::ZERO || !n.x.is_finite() {
            return;
        }
        let (a0, a1) = a.interval(n);
        let (b0, b1) = b.interval(n);
        let (forward, backward) = (b0 - a1, a0 - b1);
        let candidate = if forward >= backward {
            (forward, n)
        } else {
            (backward, -n)
        };
        if candidate.0 > best.0 {
            best = candidate;
        }
    };
    for &n in a.faces.iter().chain(&b.faces) {
        test(n);
    }
    if !planar {
        for &[i, j] in &a.edges {
            for &[k, l] in &b.edges {
                test((a.points[j] - a.points[i]).cross(b.points[l] - b.points[k]));
            }
        }
    }
    if a.faces.is_empty() || b.faces.is_empty() || a.radius + b.radius > 0. {
        for s in a.features() {
            for t in b.features() {
                let (p, q) = closest(s, t);
                test(q - p);
            }
        }
    }
    if planar && a.faces.is_empty() && b.faces.is_empty() {
        // Two points or segments in the plane also separate along an edge's normal.
        for &[i, j] in a.edges.iter() {
            let d = a.points[j] - a.points[i];
            test(Vec3::new(-d.y, d.x, 0.));
        }
        for &[i, j] in b.edges.iter() {
            let d = b.points[j] - b.points[i];
            test(Vec3::new(-d.y, d.x, 0.));
        }
    }
    best
}

/// A body's authored parts in its own frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct Solid {
    pub parts: Vec<Part>,
    /// A one-sided surface: its first part's first face is the front.
    pub surface: bool,
}

impl Solid {
    pub fn placed(&self, pose: Pose) -> Vec<Part> {
        self.parts.iter().map(|p| p.placed(pose)).collect()
    }
}

/// The least separation over all part pairs, with its axis, from `a` to `b`.
pub(crate) fn solid_separation(a: &[Part], b: &[Part], planar: bool) -> (f32, Vec3) {
    let mut least = (f32::INFINITY, Vec3::Y);
    for p in a {
        for q in b {
            let s = separation(p, q, planar);
            if s.0 < least.0 {
                least = s;
            }
        }
    }
    least
}

/// Interval of all parts along `n`.
pub(crate) fn extent(parts: &[Part], n: Vec3) -> (f32, f32) {
    parts
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            let (a, b) = p.interval(n);
            (lo.min(a), hi.max(b))
        })
}

/// A free trajectory over one step: constant velocity of the centre of mass
/// and constant angular velocity about it, or a prescribed end pose.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Free {
    pub pose: Pose,
    pub centre: Vec3,
    pub linear: Vec3,
    pub angular: Vec3,
    pub target: Option<Pose>,
}

impl Free {
    pub fn at(&self, t: f32, h: f32) -> Pose {
        if let Some(end) = self.target {
            let s = t / h;
            let c0 = self.pose.transform(self.centre);
            let c1 = end.transform(self.centre);
            let q = Quat::lerp_short(self.pose.rotation, end.rotation, s);
            let c = c0 + (c1 - c0) * s;
            return Pose {
                translation: c - q.rotate(self.centre),
                rotation: q,
                ..self.pose
            };
        }
        let speed = self.angular.length();
        let q = if speed > 0. {
            (Quat::from_axis_angle(self.angular / speed, speed * t) * self.pose.rotation)
                .normalize()
        } else {
            self.pose.rotation
        };
        let c = self.pose.transform(self.centre) + self.linear * t;
        Pose {
            translation: c - q.rotate(self.centre),
            rotation: q,
            ..self.pose
        }
    }
}

trait Short {
    fn lerp_short(a: Self, b: Self, t: f32) -> Self;
}
impl Short for Quat {
    fn lerp_short(a: Quat, b: Quat, t: f32) -> Quat {
        use exact_game_math::Lerp;
        a.lerp(b, t)
    }
}
