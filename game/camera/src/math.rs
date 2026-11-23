//! Deterministic math helpers built strictly on `exact-game-math` (LLP 1183 §1).

use crate::{RigTick, Shot};
use exact_game_core::{Camera, Curve, Insets, Lens, Rect, Size};
use exact_game_math::{acos, floor, powf, sin, tan, Lerp, Pose, Quat, Vec2, Vec3};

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

/// Right-handed camera rotation looking along `direction` with world `up`.
/// Refuses zero, non-finite, or parallel vectors.
pub fn look_rotation(d: Vec3, up: Vec3) -> Quat {
    check_finite(&[d.x, d.y, d.z, up.x, up.y, up.z], "look_rotation");
    let back = (-d).normalize_or_zero();
    assert!(back.length_squared() > 0.0, "direction must be non-zero");
    let right = up.cross(back).normalize_or_zero();
    assert!(right.length_squared() > 0.0, "direction is parallel to up");
    Quat::from_columns(right, back.cross(right), back)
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

pub(crate) fn check_finite(xs: &[f32], what: &str) {
    assert!(xs.iter().all(|v| v.is_finite()), "{what} must be finite");
}

pub(crate) fn check_ge0(xs: &[f32], what: &str) {
    assert!(
        xs.iter().all(|v| *v >= 0.0 && v.is_finite()),
        "{what} must be >= 0"
    );
}

pub(crate) fn check_pos(v: f32, what: &str) {
    assert!(v > 0.0 && v.is_finite(), "{what} must be > 0, got {v}");
}

pub(crate) fn check_quat(q: Quat, what: &str) -> Quat {
    check_finite(&[q.x, q.y, q.z, q.w], what);
    assert!(q.length() > 0.0, "{what} must be non-zero");
    q.unit()
}

pub(crate) fn check_lens(lens: Lens) {
    match lens {
        Lens::Orthographic { height, .. } => check_pos(height, "orthographic height"),
        Lens::Perspective { fov_y, near, .. } => {
            assert!(fov_y > 0.0 && fov_y < core::f32::consts::PI, "bad fov_y");
            check_pos(near, "perspective near");
        }
        other => panic!("unsupported lens: {other:?}"),
    }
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
    let (s, r) = (at.size, at.safe);
    check_ge0(&[s.width, s.height], "view size");
    check_finite(&[r.x, r.y], "safe rect");
    check_ge0(&[r.width, r.height], "safe rect");
    if s.width > 0.0 && s.height > 0.0 && r.width > 0.0 && r.height > 0.0 {
        return None;
    }
    *empty = true;
    Some(Shot::new(*last.get_or_insert_with(fb), false, false))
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

/// Translation shifting camera centre to `safe`'s centre while `Lens` lacks shift.
pub(crate) fn safe_shift(rot: Quat, lens: Lens, s: Size, safe: Rect, depth: f32) -> Vec3 {
    let [x0, x1, y0, y1] = ndc_box(s, safe, 0.0);
    let (cx, cy) = (0.5 * (x0 + x1), 0.5 * (y0 + y1));
    if cx == 0.0 && cy == 0.0 {
        return Vec3::ZERO;
    }
    let hh = match lens {
        Lens::Orthographic { height, .. } => height * 0.5,
        Lens::Perspective { fov_y, .. } => depth.max(0.0) * tan(fov_y * 0.5),
        _ => 0.0,
    };
    let (r, u, _) = basis(rot);
    -(r * (cx * hh * (s.width / s.height)) + u * (cy * hh))
}

/// Projects `world` to NDC (`[-1, 1]`, `+y` up); `None` if behind perspective near plane.
pub(crate) fn project_ndc(cam: &Camera, s: Size, world: Vec3) -> Option<Vec2> {
    let (d, asp) = (world - cam.pose.translation, s.width / s.height);
    let (r, u, b) = basis(cam.pose.rotation);
    let (dx, dy) = (r.dot(d), u.dot(d));
    match cam.lens {
        Lens::Orthographic { height: h, .. } => {
            Some(Vec2::new(dx / (h * 0.5 * asp), dy / (h * 0.5)))
        }
        Lens::Perspective { fov_y, near, .. } => {
            let (depth, f) = (-b.dot(d), 1.0 / tan(fov_y * 0.5));
            (depth > near).then(|| Vec2::new(dx * (f / asp) / depth, dy * f / depth))
        }
        _ => None,
    }
}

fn alpha(hl: f32) -> f32 {
    1.0 - powf(0.5, 1.0 / hl)
}

pub(crate) fn smooth_f32(cur: f32, tgt: f32, hl: f32, snap: f32) -> f32 {
    smooth_vec3(Vec3::new(cur, 0.0, 0.0), Vec3::new(tgt, 0.0, 0.0), hl, snap).x
}

pub(crate) fn smooth_vec3(cur: Vec3, tgt: Vec3, hl: f32, snap: f32) -> Vec3 {
    if cur == tgt || hl <= 0.0 {
        return tgt;
    }
    let e = snap.max(tgt.length() * 1e-4);
    let next = cur + (tgt - cur) * alpha(hl);
    let done = (tgt - cur).length_squared() <= e * e || (tgt - next).length_squared() <= e * e;
    if done || next == cur {
        tgt
    } else {
        next
    }
}

pub(crate) fn smooth_angle(cur: f32, tgt: f32, hl: f32, snap: f32) -> f32 {
    if cur == tgt || hl <= 0.0 {
        return tgt;
    }
    let (pi, tau) = (core::f32::consts::PI, core::f32::consts::TAU);
    let wrap = |a: f32| {
        let r = a - floor((a + pi) / tau) * tau;
        r + if r <= -pi { tau } else { 0.0 }
    };
    let d = wrap(tgt - cur);
    let next = cur + d * alpha(hl);
    if d.abs() <= snap || wrap(tgt - next).abs() <= snap || next == cur {
        return tgt;
    }
    next
}

pub(crate) fn blend_camera(a: Camera, b: Camera, curve: Curve, t: f32, short_arc: bool) -> Camera {
    use Lens::*;
    let w = match curve {
        Curve::Linear => t,
        Curve::EaseIn => t * t,
        Curve::EaseOut => t * (2.0 - t),
        Curve::EaseInOut => t * t * (3.0 - 2.0 * t),
        Curve::Step => (t >= 1.0) as u8 as f32,
    };
    let (qa, mut qb) = (a.pose.rotation.unit(), b.pose.rotation.unit());
    let mut dot = qa.dot(qb);
    if short_arc && dot < 0.0 {
        (qb.x, qb.y, qb.z, qb.w, dot) = (-qb.x, -qb.y, -qb.z, -qb.w, -dot);
    }
    let th = acos(dot.clamp(-1.0, 1.0));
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
            Lens::orthographic(x.lerp(y, w))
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
        ) => Lens::perspective(fa.lerp(fb, w), na.lerp(nb, w)),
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
