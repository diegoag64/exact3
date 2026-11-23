//! Shapes, and a shape placed by a pose.

use crate::near::Core;
use crate::wide::W;
use crate::Seed;
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::Data;
use std::fmt;

/// A collider's shape, about the entity's origin before its offset and pose.
/// Every length is finite and at least zero. It can gain kinds (a mesh, tiles, a
/// heightfield): a match outside this crate has a wildcard arm.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "exact.collide.shape")]
#[non_exhaustive]
pub enum Shape {
    /// A ball. Its entity's scale is the same on every axis.
    #[data(tag = 0)]
    Sphere { radius: f32 },
    /// A segment along the entity's up axis (its `y`), from `-half_height` to
    /// `half_height`, and a radius about it. Its entity's scale is the same on
    /// every axis.
    #[data(tag = 1)]
    Capsule { radius: f32, half_height: f32 },
    /// A box along the entity's axes. Its entity's scale may differ by axis.
    #[data(tag = 2)]
    Box { half: Vec3 },
}

/// Why a shape cannot be placed. Each names what to give instead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unplaced {
    /// A radius, a half height or a half extent is below zero or not finite.
    Size(Shape),
    /// The pose's translation, rotation or scale is not finite, its rotation has
    /// no length, or its scale is not above zero on every axis.
    Pose(Pose),
    /// A sphere or a capsule under a scale that differs by axis.
    Stretched { shape: Shape, scale: Vec3 },
    /// The offset is not finite.
    Offset(Vec3),
}

impl fmt::Display for Unplaced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unplaced::Size(shape) => write!(
                f,
                "the shape {shape:?} has a length below zero or not finite; give every \
                 radius, half height and half extent a finite length of at least zero"
            ),
            Unplaced::Pose(pose) => write!(
                f,
                "the pose {pose:?} cannot place a shape; give it a finite translation, a \
                 rotation of nonzero length and a scale above zero on every axis"
            ),
            Unplaced::Stretched { shape, scale } => write!(
                f,
                "the shape {shape:?} is a sphere or a capsule under the scale {scale:?}, \
                 which differs by axis; scale it the same on every axis, or use a box"
            ),
            Unplaced::Offset(offset) => {
                write!(
                    f,
                    "the offset {offset:?} is not finite; give a finite offset"
                )
            }
        }
    }
}

/// A shape placed in the world: its core and its radius about the core, in `f64`
/// from the `f32` it was placed with. It is `Clone` and not `Copy`: a shape that
/// holds geometry of its own (a mesh, tiles) may share it.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub(crate) core: Core,
    pub(crate) radius: f64,
    /// The seeds its placement was given, which every test it enters honours.
    #[cfg(debug_assertions)]
    seeds: u32,
}

/// A quaternion's rotation as three columns, at length one, in `f64`.
fn columns(q: Quat) -> [W; 3] {
    let (x, y, z, w) = (
        f64::from(q.x),
        f64::from(q.y),
        f64::from(q.z),
        f64::from(q.w),
    );
    let n = (x * x + y * y + z * z + w * w).sqrt();
    let (x, y, z, w) = (x / n, y / n, z / n, w / n);
    [
        W::new(
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
        ),
        W::new(
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
        ),
        W::new(
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ),
    ]
}

/// The columns the spatial index places a box with: each axis turned by
/// [`Quat::rotate`]'s arithmetic, at the length the quaternion has, then scaled.
fn index_columns(pose: &Pose) -> [W; 3] {
    let q = pose.rotation;
    let (v, w) = (
        W::new(f64::from(q.x), f64::from(q.y), f64::from(q.z)),
        f64::from(q.w),
    );
    let s = W::of(pose.scale);
    let turn = |e: W| {
        let t = v.cross(e) * 2.0;
        e + t * w + v.cross(t)
    };
    [turn(W::X) * s.x, turn(W::Y) * s.y, turn(W::Z) * s.z]
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

fn length(x: f32) -> bool {
    x.is_finite() && x >= 0.0
}

impl Placed {
    pub(crate) fn of(core: Core, radius: f64, _seeds: u32) -> Placed {
        Placed {
            core,
            radius,
            #[cfg(debug_assertions)]
            seeds: _seeds,
        }
    }

    /// The seeds a test between this shape and another honours.
    #[inline]
    pub(crate) fn seeds(&self) -> u32 {
        #[cfg(debug_assertions)]
        return self.seeds;
        #[cfg(not(debug_assertions))]
        0
    }

    /// A shape at an offset in its entity's space, placed by the entity's pose:
    /// the offset is scaled and turned with the entity.
    pub fn new(shape: &Shape, offset: Vec3, pose: &Pose) -> Result<Placed, Unplaced> {
        place(shape, offset, pose, 0)
    }

    /// The least and greatest corners of the box that holds the shape.
    pub fn bounds(&self) -> (W, W) {
        let (lo, hi) = self.core.bounds();
        let r = W::new(self.radius, self.radius, self.radius);
        (lo - r, hi + r)
    }

    /// The shape moved by `v`.
    pub(crate) fn shifted(&self, v: W) -> Placed {
        Placed::of(self.core.shifted(v), self.radius, self.seeds())
    }
}

/// [`Placed::new`] with seeds broken on purpose (LLP 1177.010 W1); a seed is
/// honoured in a development build only.
#[doc(hidden)]
pub fn place_seeded(
    shape: &Shape,
    offset: Vec3,
    pose: &Pose,
    seeds: &[Seed],
) -> Result<Placed, Unplaced> {
    place(shape, offset, pose, crate::bits(seeds))
}

pub(crate) fn place(
    shape: &Shape,
    offset: Vec3,
    pose: &Pose,
    seeds: u32,
) -> Result<Placed, Unplaced> {
    let sized = match *shape {
        Shape::Sphere { radius } => length(radius),
        Shape::Capsule {
            radius,
            half_height,
        } => length(radius) && length(half_height),
        Shape::Box { half } => length(half.x) && length(half.y) && length(half.z),
    };
    if !sized {
        return Err(Unplaced::Size(*shape));
    }
    let (q, s) = (pose.rotation, pose.scale);
    let turned = q.x.is_finite() && q.y.is_finite() && q.z.is_finite() && q.w.is_finite();
    let posed = finite(pose.translation) && turned && q.dot(q) > 0.0 && finite(s);
    if !(posed && s.x > 0.0 && s.y > 0.0 && s.z > 0.0) {
        return Err(Unplaced::Pose(*pose));
    }
    if !finite(offset) {
        return Err(Unplaced::Offset(offset));
    }
    let uniform = s.x == s.y && s.y == s.z;
    if !uniform && !matches!(shape, Shape::Box { .. }) {
        return Err(Unplaced::Stretched {
            shape: *shape,
            scale: s,
        });
    }
    let axes = columns(q);
    let sw = W::of(s);
    let local = W::of(offset);
    let c = W::of(pose.translation)
        + axes[0] * (local.x * sw.x)
        + axes[1] * (local.y * sw.y)
        + axes[2] * (local.z * sw.z);
    let k = sw.x;
    let (core, radius) = match *shape {
        Shape::Sphere { radius } => (Core::Point(c), f64::from(radius) * k),
        Shape::Capsule {
            radius,
            half_height,
        } if crate::has(seeds, Seed::CapsuleAsSphere) => (
            Core::Point(c),
            (f64::from(radius) + f64::from(half_height)) * k,
        ),
        Shape::Capsule {
            radius,
            half_height,
        } => {
            let up = axes[1] * (f64::from(half_height) * k);
            (Core::Segment(c - up, c + up), f64::from(radius) * k)
        }
        Shape::Box { half } => {
            let half = W::new(
                f64::from(half.x) * sw.x,
                f64::from(half.y) * sw.y,
                f64::from(half.z) * sw.z,
            );
            (Core::Box { c, axes, half }, 0.0)
        }
    };
    let placed = Placed::of(core, radius, seeds);
    Ok(placed)
}

/// The smallest power of two at least `x`, for an `x` at least zero.
fn ceiling_power(x: f64) -> f64 {
    f64::from_bits(((x.to_bits() >> 52) + 1) << 52)
}

/// The half extents the spatial index is given for a shape placed by `pose`: the
/// index places them by the pose's rotation and scale, as the box about the
/// entity's origin that holds the turned box of those half extents. Here `b` is
/// how far the shape reaches from the origin along each world axis, and each half
/// extent is the largest of `b_i |C_ij| / |row i of C|^2`, where `C` is the matrix
/// the index turns and scales by; so each world axis's reach, `sum_j |C_ij| h_j`,
/// is at least `b_i`, and is exactly `b_i` for an unturned shape.
///
/// Each is then padded for the index's `f32` arithmetic: by 2^-13 of the largest,
/// which covers its rounding of the turned axes, and by 2^-22 of the power of two
/// above how far the shape reaches from the world's origin, which covers its
/// rounding of the box's corners. The pad changes only when the shape crosses a
/// power of two, so a shape that moves keeps its extent.
pub(crate) fn extent(placed: &Placed, pose: &Pose, seeds: u32) -> Vec3 {
    let t = W::of(pose.translation);
    #[cfg(debug_assertions)]
    let (lo, hi) = match crate::has(seeds, Seed::ExtentIgnoresRotation) {
        true => {
            let unturned = Pose {
                rotation: Quat::IDENTITY,
                ..*pose
            };
            let mut shape = placed.clone();
            if let Core::Box { axes, .. } = &mut shape.core {
                *axes = columns(unturned.rotation);
            }
            unturned_bounds(&shape, placed)
        }
        false => placed.bounds(),
    };
    #[cfg(not(debug_assertions))]
    let (lo, hi) = {
        let _ = seeds;
        placed.bounds()
    };
    let b = (hi - t).max(t - lo);
    let m = index_columns(pose);
    let rows = [
        W::new(m[0].x, m[1].x, m[2].x),
        W::new(m[0].y, m[1].y, m[2].y),
        W::new(m[0].z, m[1].z, m[2].z),
    ];
    let (mut hx, mut hy, mut hz) = (0.0f64, 0.0f64, 0.0f64);
    for (i, row) in rows.iter().enumerate() {
        let (bi, d) = (b.at(i), row.dot(*row));
        hx = hx.max(bi * row.x.abs() / d);
        hy = hy.max(bi * row.y.abs() / d);
        hz = hz.max(bi * row.z.abs() / d);
    }
    let h = W::new(hx, hy, hz);
    let scale = W::of(pose.scale);
    let least = scale.x.min(scale.y).min(scale.z);
    let far = ceiling_power(t.most() + b.most()) * (1.0 / 4_194_304.0) / least;
    let pad = h.most() * (1.0 / 8192.0) + far;
    let padded = h * (1.0 + 1.0 / 8192.0) + W::new(pad, pad, pad);
    crate::wide::outward(W::ZERO, padded).1
}

/// The bounds of a shape whose seeded placement forgot its rotation: a box's own
/// axes, a capsule's segment along the world's up axis, a ball as it was.
#[cfg(debug_assertions)]
fn unturned_bounds(boxed: &Placed, placed: &Placed) -> (W, W) {
    match placed.core {
        Core::Segment(p, q) => {
            let (c, up) = ((p + q) * 0.5, W::Y * ((q - p).length() * 0.5));
            let r = W::new(placed.radius, placed.radius, placed.radius);
            ((c - up) - r, (c + up) + r)
        }
        _ => boxed.bounds(),
    }
}
