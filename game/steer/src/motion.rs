//! Turning-first motion kernel, overflow-free `f64` geometry, exact planar projection,
//! and swept guards.

use crate::{is_fault, Limits, Plane, Steer};
use exact_game_math::{asin, atan2, cos, floor, sin_cos, Pose, Quat, Vec3};

const FWD_3D: Vec3 = Vec3::new(0.0, 0.0, -1.0);

/// Maximum deviation of an input rotation quaternion's length from `1.0`.
pub const UNIT_TOLERANCE: f32 = 1e-4;

/// Vector widened to `f64` so differences, squares, and lengths of finite `f32` never overflow.
pub(crate) type Wide = [f64; 3];

#[rustfmt::skip]
pub(crate) fn wide(v: Vec3) -> Wide { [v.x as f64, v.y as f64, v.z as f64] }
#[rustfmt::skip]
pub(crate) fn wp(v: Vec3, pl: Option<Plane>) -> Wide {
    match pl { Some(Plane::Xy) => [v.x as f64, v.y as f64, 0.0], Some(Plane::Xz) => [v.x as f64, 0.0, v.z as f64], None => wide(v) }
}
#[rustfmt::skip]
pub(crate) fn w_sub(a: Wide, b: Wide) -> Wide { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
#[rustfmt::skip]
pub(crate) fn w_scale(a: Wide, k: f64) -> Wide { [a[0] * k, a[1] * k, a[2] * k] }
#[rustfmt::skip]
pub(crate) fn w_dot(a: Wide, b: Wide) -> f64 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
#[rustfmt::skip]
pub(crate) fn w_len(a: Wide) -> f64 { w_dot(a, a).sqrt() }
#[rustfmt::skip]
pub(crate) fn w_add(dst: &mut Wide, src: Wide, k: f64) { dst[0] += src[0] * k; dst[1] += src[1] * k; dst[2] += src[2] * k; }
pub(crate) fn w_unit_v(v: Wide, len: f64, pl: Option<Plane>) -> Vec3 {
    if !(len > 0.0 && len.is_finite()) {
        return Vec3::ZERO;
    }
    proj(
        Vec3::new(
            (v[0] / len) as f32,
            (v[1] / len) as f32,
            (v[2] / len) as f32,
        ),
        pl,
    )
}
pub(crate) fn is_finite_v(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}
pub(crate) fn is_unit_q(q: Quat) -> bool {
    let (x, y, z, w) = (q.x as f64, q.y as f64, q.z as f64, q.w as f64);
    let l = (x * x + y * y + z * z + w * w).sqrt();
    x.is_finite()
        && y.is_finite()
        && z.is_finite()
        && w.is_finite()
        && (l - 1.0).abs() <= UNIT_TOLERANCE as f64
}
pub(crate) use exact_game_core::data::refusal::{clamp_f32, clamp_f64 as clamp};
#[track_caller]
pub(crate) fn check_v(name: &'static str, v: Vec3) {
    if !is_finite_v(v) {
        crate::refusal::non_finite_vec(name, v.x, v.y, v.z);
    }
}
#[track_caller]
pub(crate) fn check_ge0(name: &'static str, x: f32) {
    if !(x.is_finite() && x >= 0.0) {
        crate::refusal::negative_scalar(name, x);
    }
}
#[track_caller]
pub(crate) fn check_pose(name: &'static str, p: Pose) {
    if !is_finite_v(p.translation) {
        let t = p.translation;
        crate::refusal::non_finite_translation(name, t.x, t.y, t.z);
    }
    if !is_unit_q(p.rotation) {
        crate::refusal::bad_rot(name, p.rotation);
    }
}
pub(crate) fn turns_from(base: Quat, facing: Quat) -> bool {
    let (ax, ay, az, aw) = (base.x as f64, base.y as f64, base.z as f64, base.w as f64);
    let (bx, by, bz, bw) = (
        facing.x as f64,
        facing.y as f64,
        facing.z as f64,
        facing.w as f64,
    );
    let r = [
        (aw * bx - ax * bw) + (az * by - ay * bz),
        (aw * by - ay * bw) + (ax * bz - az * bx),
        (aw * bz - az * bw) + (ay * bx - ax * by),
    ];
    w_dot(r, r) > 1e-12
}
pub(crate) fn unit_or(v: Vec3, fallback: Vec3) -> Vec3 {
    let w = wide(v);
    let len = w_len(w);
    if len <= 1e-6 {
        return fallback;
    }
    w_unit_v(w, len, None)
}
pub(crate) fn wrap_angle(a: f32) -> f32 {
    let (pi, tau) = (core::f32::consts::PI, core::f32::consts::TAU);
    let r = a - floor((a + pi) / tau) * tau;
    r + f32::from(r <= -pi) * tau
}

impl Plane {
    pub(crate) fn project(self, v: Vec3) -> Vec3 {
        match self {
            Plane::Xy => Vec3::new(v.x, v.y, 0.0),
            Plane::Xz => Vec3::new(v.x, 0.0, v.z),
        }
    }
    pub(crate) fn angle(self, d: Vec3) -> f32 {
        let (u, v) = match self {
            Plane::Xy => (d.x, d.y),
            Plane::Xz => (-d.z, -d.x),
        };
        atan2(v + 0.0, u + 0.0)
    }
    pub(crate) fn dir(self, a: f32) -> Vec3 {
        let (s, c) = sin_cos(a);
        match self {
            Plane::Xy => Vec3::new(c, s, 0.0),
            Plane::Xz => Vec3::new(-s, 0.0, -c),
        }
    }
    pub(crate) fn facing(self, a: f32) -> Quat {
        let (s, c) = sin_cos(a * 0.5);
        let (sf, cf) = (f64::from(s), f64::from(c));
        let k = 1.0 / (sf * sf + cf * cf).sqrt();
        let (s, c) = ((sf * k) as f32, (cf * k) as f32);
        match self {
            Plane::Xy => Quat {
                x: 0.0,
                y: 0.0,
                z: s,
                w: c,
            },
            Plane::Xz => Quat {
                x: 0.0,
                y: s,
                z: 0.0,
                w: c,
            },
        }
    }
    pub(crate) fn in_plane(self, q: Quat) -> bool {
        q.x == 0.0 && (if self == Plane::Xy { q.y } else { q.z }) == 0.0
    }
    fn proj_fwd(self, q: Quat) -> Option<Vec3> {
        let pr = self.project(q.unit().rotate(self.forward()));
        (w_dot(wide(pr), wide(pr)) > 1e-12).then_some(pr)
    }
    pub(crate) fn heading(self, q: Quat) -> f32 {
        if let Some(pr) = self.proj_fwd(q) {
            return self.angle(pr);
        }
        let s = if self == Plane::Xy { q.z } else { q.y };
        wrap_angle(2.0 * atan2(s + 0.0, q.w + 0.0))
    }
}

pub(crate) fn proj(v: Vec3, p: Option<Plane>) -> Vec3 {
    p.map_or(v, |pl| pl.project(v))
}
pub(crate) fn forward_of(q: Quat, plane: Option<Plane>) -> Vec3 {
    let Some(p) = plane else {
        return unit_or(q.unit().rotate(FWD_3D), FWD_3D);
    };
    p.proj_fwd(q).map_or_else(
        || p.dir(p.heading(q)),
        |pr| w_unit_v(wide(pr), w_len(wide(pr)), Some(p)),
    )
}
pub(crate) fn side_left(ahead: Vec3, plane: Option<Plane>) -> Vec3 {
    match plane {
        Some(Plane::Xy) => Vec3::new(-ahead.y, ahead.x, 0.0).normalize_or_zero(),
        Some(Plane::Xz) => Vec3::new(ahead.z, 0.0, -ahead.x).normalize_or_zero(),
        None => unit_or(
            Vec3::Y.cross(ahead),
            Vec3::X.cross(ahead).normalize_or_zero(),
        ),
    }
}
pub(crate) fn still(from: Pose, plane: Option<Plane>) -> Steer {
    let facing = match plane {
        Some(p) if !p.in_plane(from.rotation) => p.facing(p.heading(from.rotation)),
        _ => from.rotation,
    };
    Steer::new(Vec3::ZERO, facing)
}
pub(crate) fn look_3d(ahead: Vec3, prev: Vec3) -> Quat {
    let y = |v: Vec3| (v.x * v.x + v.z * v.z > 1e-12).then(|| atan2(-v.x, -v.z));
    let yaw = y(ahead).or_else(|| y(prev)).unwrap_or(0.0);
    let pitch = asin(clamp_f32(ahead.y, -1.0, 1.0));
    (Quat::from_axis_angle(Vec3::Y, yaw) * Quat::from_axis_angle(Vec3::X, pitch)).normalize()
}
pub(crate) fn maybe_pitch(facing: Quat, lim: Limits) -> Quat {
    if is_fault!(lim, PitchInPlane) && lim.plane().is_some() {
        return (facing * Quat::from_axis_angle(Vec3::X, 0.05)).normalize();
    }
    facing
}
pub(crate) fn turn_limit(lim: Limits) -> f32 {
    (f64::from(lim.turn_rate()) * f64::from(lim.dt())).min(core::f64::consts::PI) as f32
}
pub(crate) fn clamp_speed(vel: Vec3, max: f32, pl: Option<Plane>) -> Vec3 {
    let v = proj(vel, pl);
    let (w, mut s) = (wide(v), max);
    let len = w_len(w);
    if len <= f64::from(max) {
        return v;
    }
    let dir = w_unit_v(w, len, pl);
    while w_len(wide(proj(dir * s, pl))) > f64::from(max) && s > 0.0 {
        s = f32::from_bits(s.to_bits() - 1);
    }
    proj(dir * s, pl)
}

pub(crate) fn turn_toward(from: Pose, dir: Vec3, lim: Limits) -> (Quat, Vec3, f32) {
    let (limit, plane) = (turn_limit(lim), lim.effective_plane());
    if let Some(p) = plane {
        let cur = p.heading(from.rotation);
        let delta = wrap_angle(p.angle(dir) - cur);
        let step = clamp_f32(delta, -limit, limit);
        let st = still(from, Some(p)).facing;
        let (facing, turned) = if step == 0.0 && delta == 0.0 {
            (st, dir)
        } else if step == 0.0 {
            (st, forward_of(from.rotation, Some(p)))
        } else if delta.abs() <= limit {
            (p.facing(p.angle(dir)), dir)
        } else {
            let next = wrap_angle(cur + step);
            (p.facing(next), p.dir(next))
        };
        return (facing, turned, delta.abs() - step.abs());
    }
    let ahead = forward_of(from.rotation, None);
    let cos_a = ahead.dot(dir);
    let left = atan2(ahead.cross(dir).length(), cos_a);
    let (facing, turned, rem) = if left == 0.0 || limit == 0.0 {
        (from.rotation, ahead, left)
    } else if left <= limit {
        (look_3d(dir, ahead), dir, 0.0)
    } else {
        let side = unit_or(dir - ahead * cos_a, side_left(ahead, None));
        let (s, c) = sin_cos(limit);
        let t = unit_or(ahead * c + side * s, ahead);
        (look_3d(t, ahead), t, left - limit)
    };
    (maybe_pitch(facing, lim), turned, rem)
}

pub(crate) fn motion(from: Pose, want_dir: Vec3, speed: f32, lim: Limits) -> Steer {
    let plane = lim.effective_plane();
    let wd = wp(want_dir, plane);
    let dir = w_unit_v(wd, w_len(wd), plane);
    if dir == Vec3::ZERO {
        return still(from, plane);
    }
    let cap = speed.min(lim.max_speed());
    let (facing, turned, rem) = turn_toward(from, dir, lim);
    let scale = f32::from(rem < core::f32::consts::FRAC_PI_2) * cos(rem).max(0.0);
    Steer::new(clamp_speed(turned * (cap * scale), cap, plane), facing)
}

fn bisect_vel(dir: Vec3, mut hi: f32, lim: Limits, bad: &dyn Fn(Vec3) -> bool) -> Vec3 {
    let (pl, mut lo) = (lim.effective_plane(), 0.0f32);
    let vel = |k: f32| clamp_speed(dir * k, lim.max_speed(), pl);
    for _ in 0..25 {
        let mid = lo + (hi - lo) * 0.5;
        *(if bad(vel(mid)) { &mut hi } else { &mut lo }) = mid;
    }
    vel(lo)
}

pub(crate) fn guard_no_overshoot(from: Pose, to: Vec3, away: Wide, s: &mut Steer, lim: Limits) {
    let (dt, pl) = (lim.dt(), lim.effective_plane());
    let tp = wp(to, pl);
    let passes = |v: Vec3| {
        let next = from.translation + v * dt;
        !is_finite_v(next) || w_dot(w_sub(tp, wp(next, pl)), away) < 0.0
    };
    if s.velocity == Vec3::ZERO || !passes(s.velocity) {
        return;
    }
    let vw = wide(s.velocity);
    let len = w_len(vw);
    let hi = len.min(f64::from(lim.max_speed())) as f32;
    s.velocity = bisect_vel(w_unit_v(vw, len, pl), hi, lim, &passes);
}

/// Caps `s.velocity` at first contact of the swept step with circle/sphere `(obs, radius)`.
pub(crate) fn cap_avoid_contact(from: Pose, obs: Vec3, radius: f32, s: &mut Steer, lim: Limits) {
    if s.velocity == Vec3::ZERO {
        return;
    }
    let (dt, pl, max_s) = (lim.dt(), lim.effective_plane(), lim.max_speed());
    let (p0, c, vw) = (wp(from.translation, pl), wp(obs, pl), wp(s.velocity, pl));
    let (r2, m) = (f64::from(radius) * f64::from(radius), w_sub(p0, c));
    let (m2, d) = (w_dot(m, m), w_scale(vw, f64::from(dt)));
    if m2 < r2 {
        if w_dot(m, d) < 0.0 {
            s.velocity = Vec3::ZERO;
        }
        return;
    }
    let enters = |v: Vec3| {
        let next = from.translation + v * dt;
        if !is_finite_v(next) {
            return true;
        }
        let ab = w_sub(wp(next, pl), p0);
        let ab2 = w_dot(ab, ab);
        let mut t = 0.0;
        if ab2 > 0.0 {
            t = clamp(w_dot(w_sub(c, p0), ab) / ab2, 0.0, 1.0);
        }
        let k = [
            p0[0] + ab[0] * t - c[0],
            p0[1] + ab[1] * t - c[1],
            p0[2] + ab[2] * t - c[2],
        ];
        w_dot(k, k) < r2
    };
    if !enters(s.velocity) {
        return;
    }
    let (a, b, cc) = (w_dot(d, d), w_dot(m, d), m2 - r2);
    let mut t_hit = 0.0;
    if a > 0.0 && b < 0.0 {
        t_hit = clamp(cc / (-b + (b * b - a * cc).max(0.0).sqrt()), 0.0, 1.0);
    }
    let len = w_len(vw);
    let dir = w_unit_v(vw, len, pl);
    let hi = (len * t_hit).min(f64::from(max_s)) as f32;
    let cand = clamp_speed(dir * hi, max_s, pl);
    s.velocity = cand;
    if enters(cand) {
        s.velocity = bisect_vel(dir, hi, lim, &enters);
    }
}
