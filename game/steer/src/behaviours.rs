//! Pure steering behaviours and blends over [`Steer`]s.

use crate::motion::{
    cap_avoid_contact, check_ge0, check_pose, check_v, clamp_speed, forward_of, guard_no_overshoot,
    is_finite_v, is_unit_q, look_3d, maybe_pitch, motion, proj, side_left, still, turn_limit,
    turn_toward, turns_from, unit_or, w_add, w_dot, w_len, w_sub, w_unit_v, wide, wp, wrap_angle,
    Wide, UNIT_TOLERANCE,
};
use crate::{is_fault, Limits, Steer};
use exact_game_math::{sin_cos, Pose, Vec3};

macro_rules! refuse {
    ($ok:expr, $bare:expr, $short:literal, $($msg:tt)+) => {
        if !bool::from($ok) { assert!(!$bare, $short); panic!($($msg)+); }
    };
}

fn check_inputs(from: Pose, vs: &[(&str, Vec3)], xs: &[(&str, f32)]) {
    check_pose("from", from);
    vs.iter().for_each(|&(n, v)| check_v(n, v));
    xs.iter().for_each(|&(n, x)| check_ge0(n, x));
}

fn check_cand(op: &str, i: usize, s: Steer, bare: bool) {
    refuse!(is_finite_v(s.velocity), bare, "blend_priority: vel not finite",
        "{op}: `steers[{i}].velocity` is non-finite ({:?}); replace NaN or infinite components with finite numbers", s.velocity);
    refuse!(is_unit_q(s.facing), bare, "blend_priority: not unit",
        "{op}: `steers[{i}].facing` is not a unit quaternion ({:?}, tolerance {UNIT_TOLERANCE}); normalize the candidate's facing", s.facing);
}

fn clamp_lead_finite(to: Wide, v: Wide, mut lead: f64) -> (f64, Vec3) {
    let max_f = f64::from(f32::MAX);
    for i in 0..3 {
        if v[i] != 0.0 {
            let b = max_f + if v[i] > 0.0 { -to[i] } else { to[i] };
            lead = lead.min((b / v[i].abs()).max(0.0));
        }
    }
    let [x, y, z] = [0, 1, 2].map(|i| (to[i] + v[i] * lead).clamp(-max_f, max_f) as f32);
    (lead, Vec3::new(x, y, z))
}

fn seek_impl(from: Pose, to: Vec3, slow: Option<f32>, reached: f32, lim: Limits) -> Steer {
    let sr = slow.unwrap_or(0.0);
    check_inputs(
        from,
        &[("target", to)],
        &[("reached", reached), ("slow_radius", sr)],
    );
    let pl = lim.effective_plane();
    #[cfg(debug_assertions)]
    if is_fault!(lim, NarrowDistance) {
        let d = proj(to - from.translation, pl).length();
        if !d.is_finite() || d <= reached || d == 0.0 {
            return still(from, pl);
        }
    }
    let away = w_sub(wp(to, pl), wp(from.translation, pl));
    let dist = w_len(away);
    if dist <= f64::from(reached) || dist == 0.0 {
        return still(from, pl);
    }
    let max_s = f64::from(lim.max_speed());
    let mut spd = match slow {
        Some(sr) if sr > 0.0 && dist < f64::from(sr) => max_s * (dist / f64::from(sr)),
        _ => max_s,
    };
    let over = is_fault!(lim, Overshoot);
    if !over {
        spd = spd.min(dist / f64::from(lim.dt()));
    }
    let mut s = motion(from, w_unit_v(away, dist, pl), spd.min(max_s) as f32, lim);
    if !over {
        guard_no_overshoot(from, to, away, &mut s, lim);
    }
    s
}

/// Head for `target`, turning first; never passes `target`, stops within `reached`.
/// Refuses non-finite inputs, non-unit pose rotation, or negative `reached`.
pub fn seek(from: Pose, target: Vec3, reached: f32, lim: Limits) -> Steer {
    seek_impl(from, target, None, reached, lim)
}

/// As [`seek`], slowing linearly inside `slow_radius` (`0.0` behaves as [`seek`]).
/// Refuses non-finite inputs, non-unit rotation, negative radii, or `0 < slow_radius <= reached`.
pub fn arrive(from: Pose, target: Vec3, slow_radius: f32, reached: f32, lim: Limits) -> Steer {
    check_ge0("slow_radius", slow_radius);
    check_ge0("reached", reached);
    assert!(
        slow_radius == 0.0 || slow_radius > reached,
        "arrive: `slow_radius` ({slow_radius}) must be 0 or greater than `reached` ({reached}); set `slow_radius` above `reached` or to 0.0"
    );
    seek_impl(from, target, Some(slow_radius), reached, lim)
}

/// Run directly away from `threat` within `radius` (inclusive); unchanged outside.
/// Refuses non-finite inputs, non-unit pose rotation, or negative `radius`.
pub fn flee(from: Pose, threat: Vec3, radius: f32, lim: Limits) -> Steer {
    check_ge0("radius", radius);
    evade(from, threat, Vec3::ZERO, radius, 0, lim)
}

/// Intercept `to` moving at `vel`, leading at most `lead_t` ticks while keeping the aim point
/// representable. Refuses non-finite inputs, non-unit pose rotation, or negative `stop`.
pub fn pursue(from: Pose, to: Vec3, vel: Vec3, lead_t: u32, stop: f32, lim: Limits) -> Steer {
    check_inputs(from, &[("to", to), ("vel", vel)], &[("stop", stop)]);
    let pl = lim.effective_plane();
    let rel = w_sub(wp(to, pl), wp(from.translation, pl));
    let dist = w_len(rel);
    if dist <= f64::from(stop) || dist == 0.0 {
        return still(from, pl);
    }
    let (v, s) = (wp(vel, pl), f64::from(lim.max_speed()));
    let (cap, v2) = (f64::from(lead_t) * f64::from(lim.dt()), w_dot(v, v));
    let fb = if s > 0.0 { (dist / s).min(cap) } else { 0.0 };
    let (a, b, c) = (v2 - s * s, 2.0 * w_dot(rel, v), dist * dist);
    let disc = b * b - 4.0 * a * c;
    let lead = if is_fault!(lim, NoLead) || cap == 0.0 {
        0.0
    } else if a.abs() <= 1e-12 * v2.max(s * s).max(1e-30) {
        if b < -1e-12 * (dist * v2.sqrt()).max(1e-30) {
            (-c / b).clamp(0.0, cap)
        } else {
            fb
        }
    } else if disc < 0.0 {
        fb
    } else {
        let r = disc.sqrt();
        [(-b - r) / (2.0 * a), (-b + r) / (2.0 * a)]
            .into_iter()
            .filter(|&x| x.is_finite() && x >= 0.0)
            .reduce(f64::min)
            .unwrap_or(fb)
            .clamp(0.0, cap)
    };
    let (_, aim) = clamp_lead_finite(wide(to), v, lead);
    seek_impl(from, aim, None, stop, lim)
}

/// Evade `threat` moving at `vel` while current or led threat lies within `r` (up to `lead_t`
/// ticks). Refuses non-finite inputs, non-unit pose rotation, or negative `r`.
pub fn evade(from: Pose, threat: Vec3, vel: Vec3, r: f32, lead_t: u32, lim: Limits) -> Steer {
    check_inputs(from, &[("threat", threat), ("vel", vel)], &[("r", r)]);
    let pl = lim.effective_plane();
    let away = w_sub(wp(from.translation, pl), wp(threat, pl));
    let (dist, v) = (w_len(away), wp(vel, pl));
    let (cap, v2) = (f64::from(lead_t) * f64::from(lim.dt()), w_dot(v, v));
    let raw = match is_fault!(lim, NoLead) || cap == 0.0 || v2 <= 1e-24 {
        true => 0.0,
        false => (0.85 * w_dot(away, v) / v2).clamp(0.0, cap),
    };
    let (lead, _) = clamp_lead_finite(wide(threat), v, raw);
    let ev = w_sub(away, v.map(|x| x * lead));
    let (ev_len, rf) = (w_len(ev), f64::from(r));
    if dist > rf && ev_len > rf {
        return still(from, pl);
    }
    let dir = if ev_len > 1e-4 * dist.max(1e-2) {
        w_unit_v(ev, ev_len, pl)
    } else if dist > 0.0 {
        w_unit_v(away, dist, pl)
    } else {
        forward_of(from.rotation, pl)
    };
    motion(from, dir, lim.max_speed(), lim)
}

fn unit_roll(roll: u64) -> f32 {
    (((roll >> 41) as i32) * 2 - (1 << 23) + 1) as f32 / (1u32 << 23) as f32
}

/// Stateless bounded heading drift driven by `roll(i)`.
///
/// `roll` must be the world's chance for this entity and nothing else, e.g.
/// `|i| w.roll_n(entity, "exact.steer.wander", i)`. Keeping external state in `roll` breaks
/// replay and save/load determinism. Refuses non-finite poses or non-unit rotations.
pub fn wander(from: Pose, roll: impl Fn(u32) -> u64, lim: Limits) -> Steer {
    check_pose("from", from);
    let (r0, r1) = (roll(0), roll(1));
    let (limit, max_s) = (turn_limit(lim), lim.max_speed());
    if let Some(p) = lim.effective_plane() {
        let cur = p.heading(from.rotation);
        let (next, facing) = if limit > 0.0 {
            let n = wrap_angle(cur + unit_roll(r0) * limit);
            (n, p.facing(n))
        } else {
            (cur, still(from, Some(p)).facing)
        };
        return Steer::new(clamp_speed(p.dir(next) * max_s, max_s, Some(p)), facing);
    }
    let ahead = forward_of(from.rotation, None);
    let t1 = side_left(ahead, None);
    let (sp, cp) = sin_cos(unit_roll(r1) * core::f32::consts::PI);
    let (sa, ca) = sin_cos(unit_roll(r0) * limit);
    let side = unit_or(t1 * cp + unit_or(ahead.cross(t1), t1) * sp, t1);
    let turned = unit_or(ahead * ca + side * sa, ahead);
    let mut facing = from.rotation;
    if limit > 0.0 {
        facing = look_3d(turned, ahead);
    }
    let vel = clamp_speed(turned * max_s, max_s, None);
    Steer::new(vel, maybe_pitch(facing, lim))
}

fn check_wp(i: usize, p: Vec3) {
    assert!(is_finite_v(p), "follow: `path[{i}]` is non-finite ({p:?}); replace NaN or infinite components with finite numbers");
}

/// Follow `path` from `idx`, advancing within `wp_r`; returns `(steer, next_index)`.
/// Refuses empty `path`, `idx >= path.len()`, non-finite inputs, non-unit rotation, or radii < 0.
pub fn follow(
    from: Pose,
    path: &[Vec3],
    idx: usize,
    wp_r: f32,
    stop: f32,
    lim: Limits,
) -> (Steer, usize) {
    check_inputs(from, &[], &[("wp_r", wp_r), ("stop", stop)]);
    assert!(
        !path.is_empty(),
        "follow: `path` is empty (len 0); pass at least one waypoint"
    );
    let n = path.len();
    assert!(idx < n, "follow: `idx` ({idx}) is out of range for `path` of len {n}; pass an index below `path.len()`");
    let (pl, mut cur, wp64) = (lim.effective_plane(), idx, f64::from(wp_r));
    let fw = wp(from.translation, pl);
    while cur + 1 < n {
        check_wp(cur, path[cur]);
        if w_len(w_sub(wp(path[cur], pl), fw)) > wp64 || is_fault!(lim, FollowStuck) {
            break;
        }
        cur += 1;
    }
    check_wp(cur, path[cur]);
    let r = if cur + 1 == n { stop } else { 0.0 };
    (seek_impl(from, path[cur], None, r, lim), cur)
}

/// Turn away from an obstacle ahead within `horizon` ticks; the step's travel is cut only where
/// the swept step would enter the obstacle.
///
/// Outside (`dist > radius`), returns still outside the `horizon`-tick corridor of radius
/// `radius + max_speed * dt`; otherwise turns away at `lim.max_speed()` and caps travel at first
/// contact only if the step would enter. Touching (`dist == radius`), turns toward the outward
/// normal at `lim.max_speed()`, cutting travel only if the post-turn step enters. Inside
/// (`dist < radius`), turns toward the outward normal (or keeps its heading at the exact centre)
/// and moves at `lim.max_speed()` once the post-turn heading is tangent or outward
/// (`dot(pos - obs, dir) >= 0`), making outward progress every tick until outside; while facing
/// strictly inward it holds zero velocity and turns in place (a zero-turn-rate mover stays still).
/// Refuses non-finite inputs, non-unit pose rotation, or negative `radius`.
pub fn avoid(from: Pose, obs: Vec3, radius: f32, horizon: u32, lim: Limits) -> Steer {
    check_inputs(from, &[("obs", obs)], &[("radius", radius)]);
    let pl = lim.effective_plane();
    if is_fault!(lim, AvoidIgnored) || radius == 0.0 {
        return still(from, pl);
    }
    let to_obs = w_sub(wp(obs, pl), wp(from.translation, pl));
    let (dist, r, max_s) = (w_len(to_obs), f64::from(radius), lim.max_speed());
    let (ahead, step) = (
        forward_of(from.rotation, pl),
        f64::from(max_s) * f64::from(lim.dt()),
    );
    let (ahead_w, slow_fault) = (wp(ahead, pl), is_fault!(lim, AvoidSlowsClear));
    let (want_dir, slow_spd) = if dist <= r {
        let away = if dist > 0.0 {
            w_unit_v(to_obs.map(|x| -x), dist, pl)
        } else if slow_fault {
            side_left(ahead, pl)
        } else {
            ahead
        };
        (away, max_s)
    } else {
        let (safe_r, look, p) = (r + step, step * f64::from(horizon), w_dot(to_obs, ahead_w));
        let lateral = w_sub(to_obs, ahead_w.map(|x| x * p));
        let lat = w_len(lateral);
        if look <= 0.0 || p <= 0.0 || lat >= safe_r {
            return still(from, pl);
        }
        let hit = (p - (safe_r * safe_r - lat * lat).max(0.0).sqrt()).max(0.0);
        if hit >= look {
            return still(from, pl);
        }
        let u = (1.0 - hit / look).clamp(0.0, 1.0);
        let side = if lat > 1e-6 * dist.max(1.0) {
            w_unit_v(lateral.map(|x| -x), lat, pl)
        } else {
            side_left(ahead, pl)
        };
        let (sd, cd) = sin_cos((u as f32) * (core::f32::consts::FRAC_PI_2 * 0.55));
        let wd = wp(ahead * cd + side * sd, pl);
        (w_unit_v(wd, w_len(wd), pl), (f64::from(max_s) * u) as f32)
    };
    let mut s = if slow_fault {
        motion(from, want_dir, slow_spd, lim)
    } else {
        let (facing, turned, _) = turn_toward(from, want_dir, lim);
        Steer::new(clamp_speed(turned * max_s, max_s, pl), facing)
    };
    if !is_fault!(lim, AvoidUncapped) {
        cap_avoid_contact(from, obs, radius, &mut s, lim);
    }
    s
}

/// Combine weighted [`Steer`]s by normalized weights, bounded by `lim.max_speed()`.
///
/// With exactly one positive weight, returns that candidate unchanged bit for bit whenever it
/// satisfies `lim`; an out-of-limits lone candidate is projected and clamped. With multiple
/// positive weights, the result is bounded by the mover's greatest speed (`lim.max_speed()`) and
/// not by any single behaviour's own cap (a [`seek`] capped at `0.25X` and a [`flee`] at `1X`,
/// equal weights, give `0.625X`). Refuses non-finite inputs, non-unit rotations, or weights < 0.
pub fn blend_weighted(from: Pose, steers: &[(Steer, f32)], lim: Limits) -> Steer {
    check_pose("from", from);
    let pl = lim.effective_plane();
    let base = still(from, pl).facing;
    let (mut vel, mut face, mut w_sum, mut turned) = ([0.0f64; 3], [0.0f64; 3], 0.0f64, false);
    let (mut pos_count, mut lone) = (0usize, Steer::ZERO);
    for (i, &(s, w)) in steers.iter().enumerate() {
        check_cand("blend_weighted", i, s, false);
        assert!(
            w.is_finite() && w >= 0.0,
            "blend_weighted: `steers[{i}].1` (weight) is {w}; pass a finite weight >= 0"
        );
        if w > 0.0 {
            (pos_count, lone) = (pos_count + 1, s);
            let wf = f64::from(w);
            w_sum += wf;
            w_add(&mut vel, wp(s.velocity, pl), wf);
            w_add(&mut face, wp(forward_of(s.facing, pl), pl), wf);
            turned |= turns_from(base, s.facing);
        }
    }
    if pos_count == 0 {
        return still(from, pl);
    }
    let lone_ok = pos_count == 1
        && w_len(wide(lone.velocity)) <= f64::from(lim.max_speed())
        && pl.is_none_or(|p| lone.velocity.dot(p.normal()) == 0.0 && p.in_plane(lone.facing));
    if lone_ok && !is_fault!(lim, UnnormalizedBlend) && !is_fault!(lim, LoneBlendRecomputes) {
        return lone;
    }
    let denom = [w_sum, 1.0][usize::from(is_fault!(lim, UnnormalizedBlend))];
    let vel = vel.map(|x| x / denom);
    let len = w_len(vel);
    if len > 0.0 {
        let dir = w_unit_v(vel, len, pl);
        if is_fault!(lim, UnclampedBlend) {
            let mut out = motion(from, dir, len as f32, lim);
            let [x, y, z] = vel.map(|v| v as f32);
            out.velocity = proj(Vec3::new(x, y, z), pl);
            return out;
        }
        return motion(from, dir, len.min(f64::from(lim.max_speed())) as f32, lim);
    }
    let flen = w_len(face);
    if turned && flen > 1e-12 * w_sum {
        motion(from, w_unit_v(face, flen, pl), 0.0, lim)
    } else {
        still(from, pl)
    }
}

/// Return the first [`Steer`] that asks for more than `thresh`, bit for bit, or the last.
///
/// Candidates run from highest priority first to fallback last. For `thresh > 0`, a candidate
/// passes when its speed exceeds `thresh`; for `thresh == 0`, when its speed is positive or its
/// facing turns more than `2e-6` rad from `from`'s in-plane facing. When no candidate passes,
/// the **last** candidate is returned bit for bit because the end of `steers` holds the default
/// fallback behaviour. Validates every candidate against `lim`, refusing with argument, value,
/// and repair.
pub fn blend_priority(from: Pose, steers: &[Steer], thresh: f32, lim: Limits) -> Steer {
    check_inputs(from, &[], &[("thresh", thresh)]);
    assert!(
        !steers.is_empty(),
        "blend_priority: `steers` is empty (len 0); pass at least one candidate `Steer`"
    );
    let pl = lim.effective_plane();
    if !is_fault!(lim, PriorityUnchecked) {
        let (max_s, bare) = (f64::from(lim.max_speed()), is_fault!(lim, BareRefusal));
        for (i, &s) in steers.iter().enumerate() {
            check_cand("blend_priority", i, s, bare);
            let spd = w_len(wide(s.velocity));
            refuse!(spd <= max_s, bare, "blend_priority: > max_speed",
                "blend_priority: `steers[{i}].velocity` speed ({spd}) exceeds `lim.max_speed()` ({max_s}); clamp the candidate's velocity to `max_speed`");
            if let Some(p) = pl {
                let vn = s.velocity.dot(p.normal());
                refuse!(vn == 0.0, bare, "blend_priority: off plane",
                    "blend_priority: `steers[{i}].velocity` normal component ({vn}) is non-zero for `{p:?}`; project the candidate's velocity onto the plane of its limits");
                refuse!(p.in_plane(s.facing), bare, "blend_priority: tilts plane",
                    "blend_priority: `steers[{i}].facing` ({:?}) tilts out of `{p:?}`; flatten the candidate's facing onto the plane of its limits", s.facing);
            }
        }
    }
    let (base, t) = (still(from, pl).facing, f64::from(thresh));
    let no_turn = is_fault!(lim, PriorityIgnoresTurn);
    let asks = |s: &&Steer| {
        let spd = w_len(wide(s.velocity));
        (t > 0.0 && spd > t)
            || (t == 0.0 && (spd > 0.0 || (!no_turn && turns_from(base, s.facing))))
    };
    let hit = match is_fault!(lim, PriorityLastWins) {
        true => steers.iter().rev().find(asks),
        false => steers.iter().find(asks),
    };
    *hit.unwrap_or_else(|| steers.last().expect("non-empty"))
}
