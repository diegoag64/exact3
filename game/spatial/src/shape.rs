//! Boxes, and the arithmetic every query does with them.
//!
//! A box is placed in `f32`, as poses are. Every distance, comparison and ray is
//! computed in `f64` from the `f32` inputs: a product of two `f32` values is exact
//! there, a square of any finite `f32` neither overflows nor underflows, and IEEE
//! addition, multiplication, division and comparison give the same bits on
//! arm64, x86-64 and wasm32. The square root is computed in integers, and is
//! the one IEEE rounding gives ([`root`]).

use exact_game_core::math::{Pose, Vec3};

/// An axis-aligned box, by its least and its greatest corner. A point is a box
/// whose corners are equal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

/// A point or a direction in `f64`.
pub(crate) type Wide = [f64; 3];

/// A vector's component on an axis, counted from zero.
pub(crate) fn axis(v: Vec3, i: usize) -> f32 {
    [v.x, v.y, v.z][i]
}

/// A vector in `f64`, exactly.
pub(crate) fn wide(v: Vec3) -> Wide {
    [v.x, v.y, v.z].map(f64::from)
}

/// The largest magnitude among a vector's coordinates.
pub(crate) fn magnitude(v: Wide) -> f64 {
    v[0].abs().max(v[1].abs()).max(v[2].abs())
}

/// Whether every coordinate is finite.
pub(crate) fn finite(v: Vec3) -> bool {
    (0..3).all(|i| axis(v, i).is_finite())
}

/// The square root of a finite `x` of at least zero, correctly rounded as IEEE
/// rounds it: the root of `x`'s significand, scaled to 106 bits, in integers,
/// rounded to the nearest, and scaled back by half `x`'s exponent.
pub(crate) fn root(x: f64) -> f64 {
    if x == 0.0 {
        return 0.0;
    }
    let bits = x.to_bits();
    let (exponent, significand) = (
        ((bits >> 52) & 0x7ff) as i32 - 1075,
        bits & ((1 << 52) - 1) | 1 << 52,
    );
    let shift = 52 + (exponent & 1);
    let n = u128::from(significand) << shift;
    let mut r = n.isqrt();
    if n - r * r > r {
        r += 1;
    }
    let half = (exponent - shift) / 2;
    r as f64 * f64::from_bits(((half + 1023) as u64) << 52)
}

/// A direction at length one, divided by its largest component first so that
/// no square of it overflows or underflows; `None` for a zero direction.
pub(crate) fn unit(direction: Vec3) -> Option<Wide> {
    let d = wide(direction);
    let big = magnitude(d);
    if big == 0.0 {
        return None;
    }
    let s = d.map(|x| x / big);
    let length = root(s[0] * s[0] + s[1] * s[1] + s[2] * s[2]);
    Some(s.map(|x| x / length))
}

/// Where a ray along `d` is inside the box from `lo` to `hi` within `max` of
/// its origin: from, to, and the axis of the face it enters through, if it
/// starts outside.
pub(crate) fn clip(
    lo: Wide,
    hi: Wide,
    o: Wide,
    d: Wide,
    max: f64,
) -> Option<(f64, f64, Option<usize>)> {
    let (mut enter, mut exit, mut face) = (0.0f64, max, None);
    for i in 0..3 {
        if d[i] == 0.0 {
            if o[i] < lo[i] || o[i] > hi[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[i] - o[i]) / d[i], (hi[i] - o[i]) / d[i]);
        let (near, far) = if a <= b { (a, b) } else { (b, a) };
        if near > enter {
            (enter, face) = (near, Some(i));
        }
        exit = exit.min(far);
        if enter > exit {
            return None;
        }
    }
    Some((enter, exit, face))
}

impl Aabb {
    /// The smallest box that contains the box of half extents `half` about an
    /// entity's origin, placed by its world pose: by `matrix` where the pose step
    /// keeps one (a chain whose product shears), else by `pose`. Each half extent
    /// is reached along the images of the three axes, so a rotated box's box
    /// contains all eight of its corners.
    pub fn of(pose: &Pose, matrix: Option<&[[f32; 4]; 4]>, half: Vec3) -> Aabb {
        let (columns, at) = match matrix {
            Some(m) => {
                let column = |j: usize| Vec3::new(m[j][0], m[j][1], m[j][2]);
                ([column(0), column(1), column(2)], column(3))
            }
            None => {
                let column = |unit: Vec3, scale: f32| pose.rotation.rotate(unit) * scale;
                let s = pose.scale;
                let columns = [
                    column(Vec3::X, s.x),
                    column(Vec3::Y, s.y),
                    column(Vec3::Z, s.z),
                ];
                (columns, pose.translation)
            }
        };
        let h = [half.x, half.y, half.z];
        let reach = |i: usize| {
            let part = |j: usize| axis(columns[j], i).abs() * h[j];
            part(0) + part(1) + part(2)
        };
        let reach = Vec3::new(reach(0), reach(1), reach(2));
        Aabb {
            min: at - reach,
            max: at + reach,
        }
    }

    /// Whether the two boxes share a point; touching faces share one.
    pub fn intersects(&self, other: &Aabb) -> bool {
        (0..3).all(|i| {
            axis(self.min, i) <= axis(other.max, i) && axis(other.min, i) <= axis(self.max, i)
        })
    }

    /// The squares of the distances from a point to the nearest point of the box
    /// (zero inside it) and to its farthest point. In `f32` under its seed, which
    /// overflows and underflows.
    pub(crate) fn reach(&self, p: Wide, narrow: bool) -> (f64, f64) {
        let (mut near, mut far) = (0.0f64, 0.0f64);
        for (i, &p) in p.iter().enumerate() {
            let (lo, hi) = (axis(self.min, i), axis(self.max, i));
            if narrow {
                let q = p as f32;
                let gap = if q < lo { lo - q } else { (q - hi).max(0.0) };
                let span = (q - lo).abs().max((hi - q).abs());
                near = (near as f32 + gap * gap) as f64;
                far = (far as f32 + span * span) as f64;
                continue;
            }
            let (lo, hi) = (f64::from(lo), f64::from(hi));
            let gap = if p < lo { lo - p } else { (p - hi).max(0.0) };
            let span = (p - lo).abs().max((hi - p).abs());
            near += gap * gap;
            far += span * span;
        }
        (near, far)
    }

    /// The box's corners in `f64`.
    pub(crate) fn wide(&self) -> (Wide, Wide) {
        (wide(self.min), wide(self.max))
    }

    /// Whether every coordinate is finite.
    pub(crate) fn finite(&self) -> bool {
        finite(self.min) && finite(self.max)
    }

    /// The box's six coordinates as bits, which a comparison of two indexes uses.
    pub(crate) fn bits(&self) -> [u32; 6] {
        let (a, b) = (self.min, self.max);
        [a.x, a.y, a.z, b.x, b.y, b.z].map(f32::to_bits)
    }
}
