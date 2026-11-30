//! The exact tests between two placed shapes: whether they overlap, how far one
//! moves before it touches the other, and where a ray enters one.
//!
//! # Tolerances
//!
//! - **Overlap** compares the distance between the cores with the sum of the
//!   radii, both in `f64`, with no tolerance: shapes that touch overlap. Rounding
//!   moves the distance by a few parts in 2^52 of the coordinates it is made from.
//! - **A sweep** finds the first contact to within a gap of `tol`, which is 2^-32
//!   of the local scale (the distance between the shapes' centres, their sizes and
//!   the motion's length) plus 2^-48 of their distance from the world's origin.
//!   The local part is far above the rounding of the arithmetic, so the search
//!   stops on it; the far part is above the rounding of coordinates that large.
//!   It never passes the contact: the distance is the convex distance between the
//!   cores, so each step along its tangent stops short of where it falls to the
//!   radii (half a tolerance short, so the gap stays above zero under rounding).
//!   The distance reported is the `f32` at or below the one found, so the shapes
//!   there are apart by at least zero and at most `tol` plus one `f32` step of the
//!   distance. At a graze, where the gap falls to `tol` without closing, the stop
//!   is short of the tangency by up to `sqrt(2 r tol)` for a curve of radius `r`.
//! - **A search that runs out of steps** answers the last distance it found
//!   clear, as a hit that says so ([`Touch::exact`] is false): short of any
//!   contact, never past it, so a caller that moves there is not moved through
//!   anything. A development build counts such exits ([`crate::Work::exhausted`]).
//! - **A ray** is a sweep of a point.

use crate::near::{depth, near, Core, Near};
use crate::placed::Placed;
use crate::wide::{below, W};
use crate::{has, Seed};
use exact_game_core::math::Vec3;

/// Where a moving shape or a ray first touches another: the distance along the
/// motion (in world units, from zero to the motion's length), the point of the
/// other shape's surface there, the normal there (from the other shape toward
/// the mover), how deep the two are inside each other (zero unless the motion
/// starts inside), and whether the distance is exact. It can gain fields: read
/// it by name.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Touch {
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub depth: f32,
    /// Whether the shapes touch at the distance, within the sweep's tolerance;
    /// not where the search ran out of steps, and the distance is only known
    /// clear: the contact, if any, is farther along, and the point and normal
    /// are those of the nearest points there.
    pub exact: bool,
}

/// Steps of the search for a first contact at most, after the start. Each moves
/// along the distance's tangent, so a contact head on is found in a few, and one
/// that grazes halves what is left each step.
#[doc(hidden)]
pub const STEPS: u32 = 64;

/// The seeds a test between two shapes honours.
fn seeds(a: &Placed, b: &Placed) -> u32 {
    a.seeds() | b.seeds()
}

/// Whether two shapes overlap; shapes that touch do.
pub fn overlaps(a: &Placed, b: &Placed) -> bool {
    near(&a.core, &b.core, seeds(a, b)).d <= a.radius + b.radius
}

/// The tolerance a sweep stops within (see the module's documentation).
pub(crate) fn tolerance(a: &Placed, b: &Placed, motion: W) -> f64 {
    let ((ca, ra), (cb, rb)) = (a.core.reach(), b.core.reach());
    let local = (ca - cb).most() + ra + rb + a.radius + b.radius + motion.most();
    let far = ca.most().max(cb.most());
    (local + far * (1.0 / 65_536.0)) * (1.0 / 4_294_967_296.0)
}

/// What a sweep found, in `f64`; whether its search ran out of steps, and
/// whether it says its distance is exact (which it does not then, but under a
/// seed).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Found {
    pub t: f64,
    pub point: W,
    pub normal: W,
    pub depth: f64,
    pub exhausted: bool,
    pub exact: bool,
}

impl Found {
    pub fn touch(&self) -> Touch {
        Touch {
            distance: below(self.t),
            point: self.point.narrow(),
            normal: self.normal.narrow(),
            depth: below(self.depth.max(0.0)),
            exact: self.exact,
        }
    }
}

/// The unit direction from the second core to the first at their nearest points;
/// where those are too near to give one, the separating axis's.
fn normal(n: &Near, a: &Core, b: &Core, tol: f64, seeds: u32) -> W {
    match n.d > tol * (1.0 / 256.0) {
        true => (n.a - n.b) * (1.0 / n.d),
        false => depth(a, b, seeds).1,
    }
}

/// A sweep's motion in wide coordinates, after refusing one that is not finite.
#[track_caller]
pub(crate) fn check_motion(motion: Vec3) -> W {
    if !(motion.x.is_finite() && motion.y.is_finite() && motion.z.is_finite()) {
        crate::refusal::sweep_motion(motion.x, motion.y, motion.z);
    }
    W::of(motion)
}

/// How far `a` moves along `motion` before it touches `b`.
///
/// A sweep that starts with the two inside each other reports distance zero, how
/// deep they are, the direction that moves `a` out the shortest way, whatever
/// the motion, and the point of `b`'s surface that `a` touches once moved out.
/// One that starts touching reports distance zero if the motion closes the gap,
/// and nothing if it does not; so a motion of length zero reports a start
/// inside, and nothing else.
///
/// # Panics
/// When `motion` has a component that is not finite.
#[track_caller]
pub fn sweep(a: &Placed, motion: Vec3, b: &Placed) -> Option<Touch> {
    swept(a, check_motion(motion), b, STEPS).map(|f| f.touch())
}

/// [`sweep`] with the search given `steps` at most, and whether it ran out of
/// them, for a check of what it answers then.
#[track_caller]
#[doc(hidden)]
pub fn sweep_traced(a: &Placed, motion: Vec3, b: &Placed, steps: u32) -> (Option<Touch>, bool) {
    let found = search(a, check_motion(motion), b, steps);
    let out = found.is_some_and(|f| f.exhausted);
    (found.map(|f| f.touch()), out)
}

pub(crate) fn swept(a: &Placed, motion: W, b: &Placed, steps: u32) -> Option<Found> {
    search(a, motion, b, steps)
}

fn search(a: &Placed, motion: W, b: &Placed, steps: u32) -> Option<Found> {
    let seeds = seeds(a, b);
    let r = a.radius + b.radius;
    let tol = tolerance(a, b, motion);
    let length = motion.length();
    let dir = motion.unit().unwrap_or(W::ZERO);
    let first = near(&a.core, &b.core, seeds);
    let hit = |t, point, normal, depth, exhausted| Found {
        t,
        point,
        normal,
        depth,
        exhausted,
        exact: !exhausted || has(seeds, Seed::ClearAsExact),
    };
    if first.d - r <= tol {
        // Cores nearer than the tolerance meet, up to rounding: a point inside a
        // box is found a part in 2^52 from where it is.
        let (deep, n) = match first.d > tol {
            true => (r - first.d, (first.a - first.b) * (1.0 / first.d)),
            false => {
                let (k, n) = depth(&a.core, &b.core, seeds);
                (k + r, n)
            }
        };
        if deep <= tol && -dir.dot(n) <= 0.0 {
            return None;
        }
        let point = match has(seeds, Seed::WitnessInside) {
            true => first.b + n * b.radius,
            false => surface(a, b, n, deep.max(0.0), seeds),
        };
        return Some(hit(0.0, point, n, deep.max(0.0), false));
    }
    if length == 0.0 {
        return None;
    }
    // `n` is the nearest points at `t`, which is known clear: its gap is above
    // the tolerance.
    let (mut t, mut n) = (0.0, first);
    for _ in 0..steps {
        let normal = (n.a - n.b) * (1.0 / n.d);
        let closing = -dir.dot(normal);
        if closing <= 0.0 {
            return None;
        }
        let next = t + (n.d - r - tol * 0.5) / closing;
        if next > length {
            return None;
        }
        let at = a.core.shifted(dir * next);
        let m = near(&at, &b.core, seeds);
        if m.d - r <= tol {
            let normal = self::normal(&m, &at, &b.core, tol, seeds);
            if has(seeds, Seed::TangentMisses) && -dir.dot(normal) < 1.0 / 64.0 {
                return None;
            }
            return Some(hit(next, m.b + normal * b.radius, normal, 0.0, false));
        }
        (t, n) = (next, m);
    }
    if has(seeds, Seed::ExhaustedMisses) {
        return None;
    }
    let normal = (n.a - n.b) * (1.0 / n.d);
    Some(hit(t, n.b + normal * b.radius, normal, 0.0, true))
}

/// The point of `b`'s surface that `a` touches once moved out along `n` by
/// `deep`: the nearest point of `b`'s core to the moved core, out by `b`'s
/// radius toward it.
fn surface(a: &Placed, b: &Placed, n: W, deep: f64, seeds: u32) -> W {
    let out = near(&a.core.shifted(n * deep), &b.core, seeds);
    let toward = match out.d > 0.0 {
        true => (out.a - out.b) * (1.0 / out.d),
        false => n,
    };
    out.b + toward * b.radius
}

/// Where a ray from `origin` along `direction` (of any length but zero) first
/// enters `b` within `max` of the origin. A ray that starts inside reports
/// distance zero, the origin and a zero normal.
///
/// # Panics
/// On a direction that is zero or not finite, an origin that is not finite, or a
/// `max` that is not finite or below zero.
pub fn ray(origin: Vec3, direction: Vec3, max: f32, b: &Placed) -> Option<Touch> {
    let d = check_ray(origin, direction, max);
    cast(origin, d, max, b, STEPS).map(|f| f.touch())
}

/// Validates a ray through the collision rules and returns its unit direction in wide coordinates.
/// Refuses nonfinite origins, zero or nonfinite directions, and negative or nonfinite lengths.
pub fn ray_direction(origin: Vec3, direction: Vec3, max: f32) -> [f64; 3] {
    let d = check_ray(origin, direction, max);
    [d.x, d.y, d.z]
}

/// A ray's direction at length one, after refusing a ray that is not one.
#[track_caller]
pub(crate) fn check_ray(origin: Vec3, direction: Vec3, max: f32) -> W {
    let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
    if !finite(origin) {
        crate::refusal::ray_origin(origin.x, origin.y, origin.z);
    }
    if !(max.is_finite() && max >= 0.0) {
        crate::refusal::ray_max(max);
    }
    let unit = finite(direction).then(|| W::of(direction).unit()).flatten();
    unit.unwrap_or_else(|| crate::refusal::ray_direction(direction.x, direction.y, direction.z))
}

pub(crate) fn cast(origin: Vec3, dir: W, max: f32, b: &Placed, steps: u32) -> Option<Found> {
    let point = Placed::of(Core::Point(W::of(origin)), 0.0, b.seeds());
    let found = swept(&point, dir * f64::from(max), b, steps)?;
    Some(match found.t == 0.0 && overlaps(&point, b) {
        true => Found {
            t: 0.0,
            point: W::of(origin),
            normal: W::ZERO,
            depth: 0.0,
            exhausted: false,
            exact: true,
        },
        false => Found {
            depth: 0.0,
            ..found
        },
    })
}

impl Placed {
    /// The shape moved by `motion` as a whole, for a sweep's candidates: the box
    /// that holds it at both ends of the motion.
    pub(crate) fn swept_bounds(&self, motion: W) -> (W, W) {
        let (lo, hi) = self.bounds();
        let (elo, ehi) = self.shifted(motion).bounds();
        (lo.min(elo), hi.max(ehi))
    }
}
