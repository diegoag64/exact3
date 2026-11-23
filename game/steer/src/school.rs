//! Batched school steering (separation, alignment, cohesion) over `exact-game-spatial`.

use crate::motion::{
    check_ge0, check_pose, forward_of, motion, w_add, w_len, w_scale, w_sub, w_unit_v, wp,
};
#[cfg(debug_assertions)]
use crate::motion::{proj, unit_or, Wide};
use crate::{is_fault, Plane, Steer};
use exact_game_core::data::{shared_sort_by_with, SortScratch};
use exact_game_core::{Entity, WorldPose};
use exact_game_math::{sin_cos, sqrt, Pose, Vec3};
use exact_game_spatial::{Filter, Near, Nearest, View};

/// Rules for [`school_each`]: neighbourhood search, flocking weights, filter, and limits.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SchoolRule {
    pub radius: f32,
    pub max_neighbours: usize,
    pub separation_radius: f32,
    pub separation: f32,
    pub alignment: f32,
    pub cohesion: f32,
    pub filter: Filter,
    pub limits: crate::Limits,
}

impl SchoolRule {
    /// Creates a rule searching within `radius` for up to `max_neighbours` (`Filter::ALL`, unit weights).
    pub const fn new(radius: f32, max_neighbours: usize, limits: crate::Limits) -> Self {
        Self {
            radius,
            max_neighbours,
            separation_radius: 0.0,
            separation: 1.0,
            alignment: 1.0,
            cohesion: 1.0,
            filter: Filter::ALL,
            limits,
        }
    }
    /// Sets the separation radius and weight.
    pub const fn with_separation(mut self, radius: f32, weight: f32) -> Self {
        (self.separation_radius, self.separation) = (radius, weight);
        self
    }
    /// Sets the separation, alignment, and cohesion weights.
    pub const fn with_weights(mut self, separation: f32, alignment: f32, cohesion: f32) -> Self {
        (self.separation, self.alignment, self.cohesion) = (separation, alignment, cohesion);
        self
    }
    /// Sets the spatial neighbour filter (preserved alongside self-exclusion).
    pub const fn with_filter(mut self, filter: Filter) -> Self {
        self.filter = filter;
        self
    }
}

#[cfg(debug_assertions)]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SchoolWork {
    /// Candidates returned by the spatial index before dropping self and truncating.
    pub returned: u64,
    /// Neighbours accumulated after dropping self and truncating to `max_neighbours`.
    pub visits: u64,
}

fn coincident_dir(a: Entity, b: Entity, plane: Option<Plane>) -> Vec3 {
    let key = |e: Entity| (e.generation as u64) << 32 | e.index as u64;
    let (lo, hi, sign) = match (a.index, a.generation) < (b.index, b.generation) {
        true => (key(a), key(b), 1.0f32),
        false => (key(b), key(a), -1.0f32),
    };
    let mut h = lo.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ hi.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 31;
    let angle = ((h >> 40) as f32 / 16_777_216.0) * core::f32::consts::TAU - core::f32::consts::PI;
    if let Some(p) = plane {
        return p.project(p.dir(angle) * sign);
    }
    let z = (((h >> 16) & 0xff_ffff) as f32 / 16_777_216.0) * 2.0 - 1.0;
    let (r, (s, c)) = (sqrt((1.0 - z * z).max(0.0)), sin_cos(angle));
    Vec3::new(r * c, z, r * s) * sign
}

fn steer_one(entity: Entity, from: Pose, nb: &[(Entity, Pose)], rule: &SchoolRule) -> Steer {
    let (pl, max_s) = (rule.limits.effective_plane(), rule.limits.max_speed());
    let (ahead, from_p) = (forward_of(from.rotation, pl), wp(from.translation, pl));
    let sep_r = f64::from(rule.separation_radius);
    let (mut apart, mut heading, mut rel_centre) = ([0.0f64; 3], [0.0f64; 3], [0.0f64; 3]);
    for &(oe, op) in nb {
        let other_p = wp(op.translation, pl);
        let away = w_sub(from_p, other_p);
        let d = w_len(away);
        if sep_r > 0.0 && d < sep_r {
            let push = match d > 0.0 {
                true => w_scale(away, (1.0 - d / sep_r) / d),
                false => wp(coincident_dir(entity, oe, pl), pl),
            };
            w_add(&mut apart, push, 1.0);
        }
        w_add(&mut heading, wp(forward_of(op.rotation, pl), pl), 1.0);
        w_add(&mut rel_centre, w_sub(other_p, from_p), 1.0);
    }
    #[cfg(debug_assertions)]
    if is_fault!(rule.limits, NarrowSchoolWeights) {
        let narrow = |w: Wide| Vec3::new(w[0] as f32, w[1] as f32, w[2] as f32);
        let mut w32 = ahead + narrow(apart) * rule.separation;
        if !nb.is_empty() {
            w32 += unit_or(narrow(heading), Vec3::ZERO) * rule.alignment;
            w32 += unit_or(narrow(rel_centre), Vec3::ZERO) * rule.cohesion;
        }
        return motion(from, unit_or(proj(w32, pl), ahead), max_s, rule.limits);
    }
    let (w_sep, w_ali, w_coh) = (
        f64::from(rule.separation),
        f64::from(rule.alignment),
        f64::from(rule.cohesion),
    );
    let mut want = wp(ahead, pl);
    w_add(&mut want, apart, w_sep);
    if !nb.is_empty() {
        let (hl, cl) = (w_len(heading), w_len(rel_centre));
        if hl > 1e-6 {
            w_add(&mut want, heading, w_ali / hl);
        }
        if cl > 0.0 {
            w_add(&mut want, rel_centre, w_coh / cl);
        }
    }
    let wl = w_len(want);
    let scale = 1.0 + w_len(apart) * w_sep + w_ali + w_coh;
    let dir = match wl > 1e-6 && wl > 1e-12 * scale {
        true => w_unit_v(want, wl, pl),
        false => ahead,
    };
    motion(from, dir, max_s, rule.limits)
}

#[cfg(debug_assertions)]
fn scan_all(movers: &[Entity], poses: &[Pose], rule: &SchoolRule, out: &mut [Steer]) -> (u64, u64) {
    use crate::motion::{w_dot, wide};
    let (mut returned, mut visits) = (0u64, 0u64);
    let r2 = f64::from(rule.radius) * f64::from(rule.radius);
    let (mut cands, mut chosen, mut sort) = (Vec::new(), Vec::new(), SortScratch::new());
    for (i, (&e, &from)) in movers.iter().zip(poses).enumerate() {
        let fw = wide(from.translation);
        cands.clear();
        for (j, (&oe, &op)) in movers.iter().zip(poses).enumerate() {
            if i != j {
                returned += 1;
                let d = w_sub(wide(op.translation), fw);
                let d2 = w_dot(d, d);
                if d2 <= r2 {
                    cands.push((d2, oe, op));
                }
            }
        }
        shared_sort_by_with(&mut cands, &mut sort, |a, b| {
            a.0.total_cmp(&b.0).then(a.1.index.cmp(&b.1.index))
        });
        cands.truncate(rule.max_neighbours);
        shared_sort_by_with(&mut cands, &mut sort, |a, b| a.1.index.cmp(&b.1.index));
        visits += cands.len() as u64;
        chosen.clear();
        chosen.extend(cands.iter().map(|&(_, oe, op)| (oe, op)));
        out[i] = steer_one(e, from, &chosen, rule);
    }
    (returned, visits)
}

fn school_impl(
    view: &View<'_>,
    movers: &[Entity],
    r: &SchoolRule,
    out: &mut [Steer],
) -> (u64, u64) {
    let (ml, ol) = (movers.len(), out.len());
    if ml != ol {
        crate::refusal::school_len(ol, ml);
    }
    check_ge0("rule.radius", r.radius);
    check_ge0("rule.separation_radius", r.separation_radius);
    check_ge0("rule.separation", r.separation);
    check_ge0("rule.alignment", r.alignment);
    check_ge0("rule.cohesion", r.cohesion);
    if ml == 0 {
        return (0, 0);
    }
    let reader = view.reader();
    let mut poses = Vec::with_capacity(ml);
    for (i, &e) in movers.iter().enumerate() {
        let Some(wp) = reader.get::<WorldPose>(e) else {
            crate::refusal::school_missing_pose(i, e.index, e.generation);
        };
        check_pose("mover WorldPose", wp.0);
        poses.push(wp.0);
    }
    #[cfg(debug_assertions)]
    if is_fault!(r.limits, ScanAllMovers) {
        return scan_all(movers, &poses, r, out);
    }
    let ov = is_fault!(r.limits, OverwriteFilter);
    let k = r
        .max_neighbours
        .saturating_add(usize::from(r.max_neighbours > 0 && !ov));
    let mut reqs = Vec::with_capacity(ml);
    for i in 0..ml {
        let filter = if ov {
            r.filter.except(movers[i])
        } else {
            r.filter
        };
        reqs.push(Nearest {
            point: poses[i].translation,
            max: Some(r.radius),
            k,
            filter,
        });
    }
    let mut batches: Vec<Vec<Near>> = vec![Vec::new(); ml];
    view.nearest_each(&reqs, &mut batches);
    let idx_order = is_fault!(r.limits, IndexOrder);
    let mut chosen = Vec::with_capacity(r.max_neighbours);
    let mut sort = SortScratch::new();
    let (mut returned, mut visits) = (0u64, 0u64);
    for (i, found) in batches.iter_mut().enumerate() {
        let (e, from) = (movers[i], poses[i]);
        if cfg!(debug_assertions) {
            returned += found.len() as u64;
        }
        let mut keep = 0;
        for read in 0..found.len() {
            if found[read].entity != e {
                found[keep] = found[read];
                keep += 1;
            }
        }
        found.truncate(keep.min(r.max_neighbours));
        if !idx_order {
            shared_sort_by_with(found, &mut sort, |a, b| a.entity.index.cmp(&b.entity.index));
        }
        if cfg!(debug_assertions) {
            visits += found.len() as u64;
        }
        chosen.clear();
        for n in found.iter() {
            if let Some(wp) = reader.get::<WorldPose>(n.entity) {
                check_pose("neighbour WorldPose", wp.0);
                chosen.push((n.entity, wp.0));
            }
        }
        out[i] = steer_one(e, from, &chosen, r);
    }
    (returned, visits)
}

/// Steer every mover in `movers` as a school in one spatial batch against `view`.
///
/// Preserves `rule.filter` (including `Filter::except`): requests one extra candidate per mover,
/// drops self, truncates to `rule.max_neighbours`, sums in ascending entity-index order, and
/// accumulates, weights, and normalizes in `f64` before narrowing once at the end.
///
/// # Cost
/// Spread movers scale linearly with `movers.len()`. In a single crowded cell of `M` movers,
/// `View::nearest_each` materializes all `M * M` `(request, occupant)` pairs before keeping `k`;
/// bounding a crowded cell to its neighbours requires a spatial nearest query that keeps at most
/// `k` candidates per request without materializing a cell's occupants for every request.
///
/// Refuses mismatched lengths, negative/non-finite weights or radii, missing `WorldPose`, or invalid poses.
pub fn school_each(view: &View<'_>, movers: &[Entity], rule: &SchoolRule, out: &mut [Steer]) {
    let _ = school_impl(view, movers, rule, out);
}

#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn school_each_counted(
    v: &View<'_>,
    m: &[Entity],
    r: &SchoolRule,
    out: &mut [Steer],
) -> SchoolWork {
    let (returned, visits) = school_impl(v, m, r, out);
    SchoolWork { returned, visits }
}
