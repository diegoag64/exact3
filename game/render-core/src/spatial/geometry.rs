//! World bounds of a rigid mesh throughout one displayed tick.
use exact_game_core::math::{Pose, Vec3};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Box3 {
    pub lo: Vec3,
    pub hi: Vec3,
}

pub(super) fn map(v: Vec3, f: impl Fn(f32) -> f32) -> Vec3 {
    Vec3::new(f(v.x), f(v.y), f(v.z))
}

pub(super) fn largest(v: Vec3) -> f32 {
    v.x.abs().max(v.y.abs()).max(v.z.abs())
}

pub(super) fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

impl Box3 {
    pub fn union(&mut self, b: Self) {
        self.lo = Vec3::new(
            self.lo.x.min(b.lo.x),
            self.lo.y.min(b.lo.y),
            self.lo.z.min(b.lo.z),
        );
        self.hi = Vec3::new(
            self.hi.x.max(b.hi.x),
            self.hi.y.max(b.hi.y),
            self.hi.z.max(b.hi.z),
        );
    }
    pub(super) fn valid(self) -> bool {
        finite(self.lo)
            && finite(self.hi)
            && self.lo.x <= self.hi.x
            && self.lo.y <= self.hi.y
            && self.lo.z <= self.hi.z
    }
}

pub(crate) const OVERFLOW: u32 = 1 << 31;

pub(super) fn morton(p: Vec3, radius: f32, cell: f32) -> u32 {
    let v = map(p / cell, f32::floor);
    if radius > cell * 0.5
        || !(-1024.0..1024.0).contains(&v.x)
        || !(-1024.0..1024.0).contains(&v.z)
        || !(-256.0..256.0).contains(&v.y)
    {
        return OVERFLOW;
    }
    let spread = |mut a: u32| {
        a = (a | (a << 16)) & 0x0300_00ff;
        a = (a | (a << 8)) & 0x0300_f00f;
        a = (a | (a << 4)) & 0x030c_30c3;
        (a | (a << 2)) & 0x0924_9249
    };
    let (x, z, y) = (
        (v.x as i32 + 1024) as u32,
        (v.z as i32 + 1024) as u32,
        (v.y as i32 + 256) as u32,
    );
    spread(x & 511)
        | spread(z & 511) << 1
        | spread(y) << 2
        | (x & 512) << 18
        | (z & 512) << 19
        | (x & 1024) << 19
        | (z & 1024) << 20
}

pub(super) fn world(b: Box3, (mut a, mut z): (Pose, Pose)) -> Option<Box3> {
    if !b.valid()
        || ![a, z].into_iter().all(|p| {
            finite(p.translation) && finite(p.scale) && p.rotation.dot(p.rotation).is_finite()
        })
    {
        return None;
    }
    let c = b.lo * 0.5 + b.hi * 0.5;
    let h = b.hi * 0.5 - b.lo * 0.5;
    let still = a == z;
    // The shader normalizes the interpolant even at a still endpoint.
    z.rotation = z.rotation.normalize();
    let centre = z.translation + z.rotation.rotate(z.scale * c);
    let mirror = |s: Vec3| (s.x < 0.0) ^ (s.y < 0.0) ^ (s.z < 0.0);
    let (centre, half) = if still {
        let axis = |v| map(z.rotation.rotate(z.scale * h * v), f32::abs);
        (centre, axis(Vec3::X) + axis(Vec3::Y) + axis(Vec3::Z))
    } else {
        a.rotation = a.rotation.normalize();
        if mirror(a.scale) != mirror(z.scale) {
            // Producers can interpolate scale or snap it across a reflection.
            return None;
        }
        let (u, v) = (a.scale * c, z.scale * c);
        let mid = u * 0.5 + v * 0.5;
        let (e, f) = (a.rotation.rotate(mid), z.rotation.rotate(mid));
        let radius = 0.5
            * ((z.translation - a.translation).length() + (f - e).length() + (v - u).length())
            + largest(a.scale).max(largest(z.scale)) * h.length();
        (
            a.translation * 0.5 + z.translation * 0.5 + e * 0.5 + f * 0.5,
            Vec3::splat(radius),
        )
    };
    // Include the operands before translation: an off-centre mesh can cancel a large origin.
    let magnitude = largest(a.translation)
        .max(largest(z.translation))
        .max(largest(centre))
        .max(largest(c) * largest(a.scale).max(largest(z.scale)));
    let half = half * 1.0001 + Vec3::splat(0.0001 + magnitude * 0.000002);
    let b = Box3 {
        lo: centre - half,
        hi: centre + half,
    };
    b.valid().then_some(b)
}

/// Inside-positive planes of a column-major world-to-clip matrix.
pub(crate) struct Planes([Plane; 6]);

struct Plane {
    flushable: bool,
    inward: [f64; 4],
    operands: [f64; 4],
}

impl Planes {
    pub fn new(m: &[f32; 16]) -> Self {
        Self(std::array::from_fn(|n| {
            let row = [0, 0, 1, 1, 2, 2][n];
            let terms = |c: usize| {
                let v = f64::from(m[4 * c + row]);
                let w = if n == 5 { 0. } else { f64::from(m[4 * c + 3]) };
                (w, if matches!(n, 1 | 3 | 4) { -v } else { v })
            };
            Plane {
                flushable: (0..4).any(|c| {
                    m[4 * c + row].is_subnormal() || (n != 5 && m[4 * c + 3].is_subnormal())
                }),
                inward: std::array::from_fn(|c| {
                    let (w, v) = terms(c);
                    w + v
                }),
                operands: std::array::from_fn(|c| {
                    let (w, v) = terms(c);
                    w.abs() + v.abs()
                }),
            }
        }))
    }
    pub fn outside(&self, b: Box3) -> bool {
        let lo = [b.lo.x, b.lo.y, b.lo.z, 1.].map(f64::from);
        let hi = [b.hi.x, b.hi.y, b.hi.z, 1.].map(f64::from);
        self.0.iter().filter(|p| !p.flushable).any(|p| {
            let mut best = 0.;
            let mut magnitude = 0.;
            for c in 0..4 {
                let n = p.inward[c];
                best += n * if n >= 0. { hi[c] } else { lo[c] };
                magnitude += p.operands[c] * lo[c].abs().max(hi[c].abs());
            }
            // Each clip dot rounds four products and three sums in binary32. Bound
            // both original dots, including underflow, before their common terms cancel.
            let error = 8. * (f64::from(f32::EPSILON) * magnitude + f64::from(f32::MIN_POSITIVE));
            magnitude < f64::from(f32::MAX) && best < -error
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/cull_geometry.rs"]
mod tests;
