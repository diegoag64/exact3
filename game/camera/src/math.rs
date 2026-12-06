//! Deterministic math helpers built strictly on `exact-game-math` (LLP 1183 §1).

use crate::{RigTick, Shot};
use exact_game_core::{
    Camera, Curve, Insets, Lens, Read, Rect, Revision, Size, Tick, WorldInstance,
};
use exact_game_math::{acos, floor, powf, sin, tan, Lerp, Pose, Quat, Vec2, Vec3};

/// The world a cached read was made in, at its tick and revision: a rig given
/// another world whose tick and revision are equal reads that world again.
#[derive(Clone, PartialEq)]
pub(crate) struct Sample {
    world: WorldInstance,
    tick: Tick,
    revision: Revision,
}

impl Sample {
    pub(crate) fn of(w: &Read, tick: Tick) -> Sample {
        Sample {
            world: w.world_instance().clone(),
            tick,
            revision: w.revision(),
        }
    }

    /// Whether `w` at `tick` is the world state this sample read.
    pub(crate) fn is(&self, w: &Read, tick: Tick) -> bool {
        self.world == *w.world_instance() && self.tick == tick && self.revision == w.revision()
    }

    pub(crate) fn tick(&self) -> Tick {
        self.tick
    }
}

/// Returns the safe rectangle inside a view of `size`, inset by `insets`.
/// Refuses non-finite or negative view dimensions or insets.
pub fn safe_rect(s: Size, i: Insets) -> Rect {
    check_ge0(&[s.width, s.height], "view size");
    check_ge0(&[i.top, i.right, i.bottom, i.left], "safe insets");
    Rect {
        x: i.left,
        y: i.top,
        width: (s.width - i.left - i.right).max(0.0),
        height: (s.height - i.top - i.bottom).max(0.0),
    }
}

/// Right-handed camera rotation looking along `direction` with world `up`, each of
/// any finite length. Refuses zero, non-finite, or parallel vectors.
pub fn look_rotation(d: Vec3, up: Vec3) -> Quat {
    check_finite(&[d.x, d.y, d.z, up.x, up.y, up.z], "look_rotation");
    let back = tame(-d).normalize_or_zero();
    if back.length_squared() <= 0.0 {
        crate::refusal::zero_dir();
    }
    let right = tame(tame(up).cross(back)).normalize_or_zero();
    if right.length_squared() <= 0.0 {
        crate::refusal::parallel_up();
    }
    Quat::from_columns(right, back.cross(right), back)
}

pub(crate) use exact_game_core::data::refusal::clamp_f32;

/// A finite vector as it is when its squared length is a normal finite `f32`, and
/// otherwise over its largest component: the same direction, at a length a square
/// holds. Zero stays zero.
fn tame(v: Vec3) -> Vec3 {
    let squared = v.length_squared();
    let largest = v.x.abs().max(v.y.abs()).max(v.z.abs());
    match (squared.is_finite() && squared >= f32::MIN_POSITIVE) || largest == 0.0 {
        true => v,
        false => v / largest,
    }
}

/// The middle of two finite numbers, finite: `0.5 * (a + b)`, and the sum of
/// their halves where that sum overflows.
pub(crate) fn middle(a: f32, b: f32) -> f32 {
    let sum = a + b;
    match sum.is_finite() {
        true => 0.5 * sum,
        false => 0.5 * a + 0.5 * b,
    }
}

pub(crate) fn pose(translation: Vec3, rotation: Quat) -> Pose {
    Pose {
        translation,
        rotation,
        scale: Vec3::ONE,
    }
}

pub(crate) fn basis(q: Quat) -> (Vec3, Vec3, Vec3) {
    (q.rotate(Vec3::X), q.rotate(Vec3::Y), q.rotate(Vec3::Z))
}

pub(crate) fn check_finite(xs: &[f32], what: &'static str) {
    if !xs.iter().all(|v| v.is_finite()) {
        crate::refusal::not_finite(what);
    }
}

pub(crate) fn check_ge0(xs: &[f32], what: &'static str) {
    if !xs.iter().all(|v| *v >= 0.0 && v.is_finite()) {
        crate::refusal::not_ge0(what);
    }
}

pub(crate) fn check_pos(v: f32, what: &'static str) {
    if !(v > 0.0 && v.is_finite()) {
        crate::refusal::not_pos(what, v);
    }
}

pub(crate) fn check_quat(q: Quat, what: &'static str) -> Quat {
    check_finite(&[q.x, q.y, q.z, q.w], what);
    // A length a square cannot hold is brought near one first, as `tame` does.
    let squared = q.dot(q);
    let largest = [q.y, q.z, q.w]
        .iter()
        .fold(q.x.abs(), |m, c| m.max(c.abs()));
    let q = match (squared.is_finite() && squared >= f32::MIN_POSITIVE) || largest == 0.0 {
        true => q,
        false => Quat {
            x: q.x / largest,
            y: q.y / largest,
            z: q.z / largest,
            w: q.w / largest,
        },
    };
    if q.length() <= 0.0 {
        crate::refusal::zero_quat(what);
    }
    q.unit()
}

pub(crate) fn check_lens(lens: Lens) {
    lens.validate();
}

/// Validates `at`, refusing negative or non-finite values by name; returns `Some(held_shot)`
/// when the view or safe rectangle has zero room, caching the first fallback camera in `last`
/// and marking `empty = true`.
pub(crate) fn hold_if_empty(
    at: &RigTick,
    last: &mut Option<Camera>,
    empty: &mut bool,
    fb: impl FnOnce() -> Camera,
) -> Option<Shot> {
    if can_frame(at) {
        return None;
    }
    *empty = true;
    Some(Shot::new(*last.get_or_insert_with(fb), false, false))
}

pub(crate) fn can_frame(at: &RigTick) -> bool {
    let (s, r) = (at.size, at.safe);
    check_ge0(&[s.width, s.height], "view size");
    check_finite(&[r.x, r.y], "safe rect");
    check_ge0(&[r.width, r.height], "safe rect");
    s.width > 0.0 && s.height > 0.0 && r.width > 0.0 && r.height > 0.0
}

/// Returns `[x0, x1, y0, y1]` in NDC (`[-1, 1]`, `+y` up, matching `ViewMath`).
pub(crate) fn ndc_box(s: Size, r: Rect, m: f32) -> [f32; 4] {
    let (dx, dy) = (r.width * m, r.height * m);
    [
        2.0 * ((r.x + dx) / s.width) - 1.0,
        2.0 * ((r.x + r.width - dx) / s.width) - 1.0,
        1.0 - 2.0 * ((r.y + r.height - dy) / s.height),
        1.0 - 2.0 * ((r.y + dy) / s.height),
    ]
}

/// Frames the safe rectangle with a depth-independent optical offset.
pub(crate) fn safe_lens(lens: Lens, s: Size, safe: Rect) -> Lens {
    lens.with_shift(lens.shift() + safe_shift(s, safe))
}

pub(crate) fn safe_shift(s: Size, safe: Rect) -> Vec2 {
    let [x0, x1, y0, y1] = ndc_box(s, safe, 0.0);
    Vec2::new(0.5 * (x0 + x1), 0.5 * (y0 + y1))
}

/// Projects `world` to NDC (`[-1, 1]`, `+y` up); `None` if behind perspective near plane.
pub(crate) fn project_ndc(cam: &Camera, s: Size, world: Vec3) -> Option<Vec2> {
    let (d, asp) = (world - cam.pose.translation, s.width / s.height);
    let (r, u, b) = basis(cam.pose.rotation);
    let (dx, dy) = (r.dot(d), u.dot(d));
    let shift = cam.lens.shift();
    match cam.lens {
        Lens::Orthographic { height: h, .. } => {
            Some(Vec2::new(dx / (h * 0.5 * asp), dy / (h * 0.5)) + shift)
        }
        Lens::Perspective { fov_y, near, .. } => {
            let (depth, f) = (-b.dot(d), 1.0 / tan(fov_y * 0.5));
            (depth > near).then(|| Vec2::new(dx * (f / asp) / depth, dy * f / depth) + shift)
        }
        _ => None,
    }
}

/// The fraction of the way a half-life of `hl` ticks moves in one, `1 − 0.5^(1/hl)`.
/// Past 64 ticks the power rounds away its digits (all of them past about 2.4e7
/// ticks, where nothing would move), so there it is the series of `1 − e^−x` at
/// `x = ln 2/hl`, below 0.011, to an `f32`'s precision.
fn alpha(hl: f32) -> f32 {
    if hl <= 64.0 {
        return 1.0 - powf(0.5, 1.0 / hl);
    }
    let x = core::f32::consts::LN_2 / hl;
    x * (1.0 - x * (0.5 - x * (1.0 / 6.0 - x / 24.0)))
}

pub(crate) fn smooth_f32(cur: f32, tgt: f32, hl: f32, snap: f32) -> f32 {
    smooth_vec3(Vec3::new(cur, 0.0, 0.0), Vec3::new(tgt, 0.0, 0.0), hl, snap).x
}

/// The next float from `cur` toward `tgt`, or `cur` where it is `tgt`.
fn onward(cur: f32, tgt: f32) -> f32 {
    match (tgt > cur, tgt < cur) {
        (true, _) => cur.next_up(),
        (_, true) => cur.next_down(),
        _ => cur,
    }
}

/// `cur` a tick of half-life `hl` toward `tgt`, and `tgt` once within
/// `max(snap, |tgt|·1e-4)` of it. Where the tick's step rounds to no movement
/// outside that, each component moves to the next float toward its target: below a
/// float's resolution the value moves at that resolution a tick, never past its
/// target, and never jumps to it.
pub(crate) fn smooth_vec3(cur: Vec3, tgt: Vec3, hl: f32, snap: f32) -> Vec3 {
    if cur == tgt || hl <= 0.0 {
        return tgt;
    }
    let e = snap.max(tgt.length() * 1e-4);
    let next = cur + (tgt - cur) * alpha(hl);
    if (tgt - cur).length_squared() <= e * e || (tgt - next).length_squared() <= e * e {
        return tgt;
    }
    match next == cur {
        true => Vec3::new(
            onward(cur.x, tgt.x),
            onward(cur.y, tgt.y),
            onward(cur.z, tgt.z),
        ),
        false => next,
    }
}

/// Whether a tick's step from `cur` toward `tgt` rounds to no movement: where the
/// seeded snap jumps to its target.
#[cfg(debug_assertions)]
pub(crate) fn stalls(cur: Vec3, tgt: Vec3, hl: f32) -> bool {
    hl > 0.0 && cur + (tgt - cur) * alpha(hl) == cur
}

/// `a` as the angle in (−π, π] a whole number of turns from it.
fn wrap(a: f32) -> f32 {
    let (pi, tau) = (core::f32::consts::PI, core::f32::consts::TAU);
    let r = a - floor((a + pi) / tau) * tau;
    r + if r <= -pi { tau } else { 0.0 }
}

/// An angle a tick of half-life `hl` along the shorter way to `tgt`, as
/// [`smooth_vec3`] moves a value: `tgt` within `snap`, and the next float that way
/// where the step rounds to none. Where that float lies past the nearer turn of
/// `tgt` (the spacing of floats at `cur` is wider than what is left of the way), the
/// angle cannot come closer and is `tgt`, a whole number of turns away and the same
/// direction: it rests there, where stepping on would pass it each tick for ever.
/// `past` is the seed that steps on.
pub(crate) fn smooth_angle(cur: f32, tgt: f32, hl: f32, snap: f32, past: bool) -> f32 {
    if cur == tgt || hl <= 0.0 {
        return tgt;
    }
    let d = wrap(tgt - cur);
    let next = cur + d * alpha(hl);
    if d.abs() <= snap || wrap(tgt - next).abs() <= snap {
        return tgt;
    }
    let next = match (next == cur, d > 0.0) {
        (true, true) => cur.next_up(),
        (true, false) => cur.next_down(),
        (false, _) => next,
    };
    let left = wrap(tgt - next);
    match !past && (left.abs() <= snap || (left > 0.0) != (d > 0.0)) {
        true => tgt,
        false => next,
    }
}

/// The camera `elapsed` ticks into a blend of `duration` from `a` to `b`, before its
/// end (`elapsed < duration`): a step holds `a` until then, by the counts, which an
/// `f32` fraction past 2^24 would round to one first.
pub(crate) fn blend_camera(
    a: Camera,
    b: Camera,
    curve: Curve,
    (elapsed, duration): (u32, u32),
    short_arc: bool,
) -> Camera {
    use Lens::*;
    a.lens.validate();
    b.lens.validate();
    let t = elapsed as f32 / duration as f32;
    let w = match curve {
        Curve::Linear => t,
        Curve::EaseIn => t * t,
        Curve::EaseOut => t * (2.0 - t),
        Curve::EaseInOut => t * t * (3.0 - 2.0 * t),
        Curve::Step => (elapsed >= duration) as u8 as f32,
    };
    let (qa, mut qb) = (a.pose.rotation.unit(), b.pose.rotation.unit());
    let mut dot = qa.dot(qb);
    if short_arc && dot < 0.0 {
        (qb.x, qb.y, qb.z, qb.w, dot) = (-qb.x, -qb.y, -qb.z, -qb.w, -dot);
    }
    let th = acos(clamp_f32(dot, -1.0, 1.0));
    let st = sin(th);
    let rot = if dot > 0.9995 || st.abs() <= 1e-6 {
        qa.lerp(qb, w)
    } else {
        let (wa, wb) = (sin((1.0 - w) * th) / st, sin(w * th) / st);
        let q = |u: f32, v: f32| u * wa + v * wb;
        Quat {
            x: q(qa.x, qb.x),
            y: q(qa.y, qb.y),
            z: q(qa.z, qb.z),
            w: q(qa.w, qb.w),
        }
        .normalize()
    };
    let lens = match (a.lens, b.lens) {
        (Orthographic { height: x, .. }, Orthographic { height: y, .. }) => {
            Lens::orthographic(x.lerp(y, w)).with_shift(a.lens.shift().lerp(b.lens.shift(), w))
        }
        (
            Perspective {
                fov_y: fa,
                near: na,
                ..
            },
            Perspective {
                fov_y: fb,
                near: nb,
                ..
            },
        ) => Lens::perspective(fa.lerp(fb, w), na.lerp(nb, w))
            .with_shift(a.lens.shift().lerp(b.lens.shift(), w)),
        _ if w >= 0.5 => b.lens,
        _ => a.lens,
    };
    let p = Pose {
        translation: a.pose.translation.lerp(b.pose.translation, w),
        rotation: rot,
        scale: a.pose.scale.lerp(b.pose.scale, w),
    };
    Camera::new(p, lens)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step blend's count past 2^24, where `elapsed / duration` rounds to one a
    /// tick early: it holds its first camera until its last tick.
    #[test]
    fn a_long_step_blend_holds_its_first_camera_by_its_counts() {
        let at = |x: f32| {
            let pose = pose(Vec3::new(x, 0.0, 0.0), Quat::IDENTITY);
            Camera::new(pose, Lens::orthographic(10.0))
        };
        let long = (1u32 << 24) + 1;
        for elapsed in [long - 2, long - 1] {
            let cam = blend_camera(at(0.0), at(1.0), Curve::Step, (elapsed, long), true);
            assert_eq!(cam.pose.translation.x, 0.0, "{elapsed} of {long}");
        }
    }
}
