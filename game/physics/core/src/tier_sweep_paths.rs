//! The changed trajectories of one substep, including those an impact
//! adds. The step replays any pair these bounds discover before publication.
use super::*;

/// Compare the actual shared-clock advance, including the rounding of its sum.
pub(super) fn can_recheck(start: f32, clock: f32, next: f32) -> bool {
    let delta = f64::from(next) - f64::from(clock);
    delta > 0. && delta >= (f64::from(clock) - f64::from(start)) / 8.
}

#[test]
fn exhausted_partial_certificates_make_counted_progress() {
    assert!(!can_recheck(0., 0.5, 0.53125));
    assert!(can_recheck(0., 0.5, 0.5625));
    assert!(can_recheck(0., 0., f32::from_bits(1)));
    assert!(!can_recheck(0.5, 0.5, 0.5));
}

/// Minimize the mass-weighted change in centre velocities across every active
/// contact. A mobile partner supplies an equal and opposite impulse.
pub(super) fn clamp_velocity(
    b: &[Body],
    f: &[Flight],
    ids: [usize; 2],
    n: V,
    changed: &mut Vec<(usize, V)>,
) -> Option<[V; 2]> {
    let inverse = |i: usize| {
        if b[i].dynamic() && !f[i].clamped {
            b[i].mass.inv_mass
        } else {
            0.
        }
    };
    let speed = |i: usize| if f[i].clamped { V::ZERO } else { b[i].v };
    let inv = ids.map(inverse);
    let v = ids.map(speed);
    let mass = (n * inv[0] + n * inv[1]).dot(n);
    if n == V::ZERO || inv == [0.; 2] {
        return None;
    }
    let closing = (v[0] - v[1]).dot(n);
    let impulse = closing.max(0.) / mass;
    let first = [v[0] - n * (inv[0] * impulse), v[1] + n * (inv[1] * impulse)];
    if mass.is_normal()
        && closing.is_finite()
        && first
            .iter()
            .all(|&v| array(v).into_iter().all(f32::is_finite))
        && ids.into_iter().enumerate().all(|(end, i)| {
            inv[end] == 0.
                || f[i].planes[..f[i].plane_count].iter().all(|&(axis, j)| {
                    let other = if j == ids[1 - end] {
                        first[1 - end]
                    } else {
                        speed(j)
                    };
                    axis.dot(first[end] - other) <= 0.
                })
        })
    {
        return Some(first);
    }

    let mut roots = ids.to_vec();
    let mut edges = vec![Plane {
        ends: [0, 1],
        normal: wide_vector(n),
    }];
    let mut i = 0;
    while i < roots.len() {
        let root = roots[i];
        if inverse(root) > 0. {
            for &(axis, partner) in &f[root].planes[..f[root].plane_count] {
                add_plane(&mut roots, &mut edges, i, axis, partner);
            }
        }
        i += 1;
    }
    let origin: Vec<_> = roots.iter().map(|&i| wide_vector(speed(i))).collect();
    let inverse: Vec<_> = roots.iter().map(|&i| f64::from(inverse(i))).collect();
    let answer = nearest(&origin, &edges, &inverse)?;
    for (&slot, &velocity) in roots[2..].iter().zip(&answer[2..]) {
        let velocity = narrow_vector(velocity);
        if velocity != speed(slot) {
            changed.push((slot, velocity));
        }
    }
    Some([narrow_vector(answer[0]), narrow_vector(answer[1])])
}

#[derive(Clone, Copy, PartialEq)]
struct Plane {
    ends: [usize; 2],
    normal: wide::Point,
}
impl Plane {
    fn closing(&self, velocities: &[wide::Point]) -> f64 {
        let [i, j] = self.ends;
        (velocities[i] - velocities[j]).dot(self.normal)
    }
}

/// A plane may be reached from either body in its connected component.
fn add_plane(roots: &mut Vec<usize>, edges: &mut Vec<Plane>, i: usize, axis: V, other: usize) {
    let j = roots.iter().position(|&r| r == other).unwrap_or_else(|| {
        roots.push(other);
        roots.len() - 1
    });
    let plane = if i < j {
        Plane {
            ends: [i, j],
            normal: wide_vector(axis),
        }
    } else {
        Plane {
            ends: [j, i],
            normal: wide_vector(-axis),
        }
    };
    if !edges.contains(&plane) {
        edges.push(plane);
    }
}

/// Relaxation visits contact rows in order. A later row can close a plane
/// again along a column whose placement already exhausted its sweep. Apply
/// the remaining support impulse to the whole loaded component before drift
/// resumes or the island tests its settled speed.
impl Drift {
    /// Whether `relax_held_supports` can change a velocity this substep.
    pub(crate) fn holds_supports(&self) -> bool {
        !self.sweeps.is_empty() && self.flight.iter().any(|f| f.clamped && f.projected)
    }
    /// `order(k)` is the row visited `k`th, and `loaded(r)` tells whether row
    /// `r` bears load, read where the solver keeps that row's live impulses
    /// and gaps.
    pub(crate) fn relax_held_supports(
        &self,
        b: &mut [Body],
        rows: &[Row],
        order: impl Fn(usize) -> usize,
        loaded: impl Fn(usize) -> bool,
    ) {
        if !self.holds_supports() {
            return;
        }
        let mut visited = vec![false; b.len()];
        for (start, f) in self.flight.iter().enumerate() {
            if !f.clamped || !f.projected || visited[start] || f.carrier.is_some() {
                continue;
            }
            let mut roots = vec![start];
            let mut edges = Vec::new();
            let mut i = 0;
            while i < roots.len() {
                let k = roots[i];
                if b[k].dynamic() {
                    visited[k] = true;
                    for at in 0..rows.len() {
                        let r = order(at);
                        let row = &rows[r];
                        let (axis, other) = if row.ids[0] == k {
                            (row.n, row.ids[1])
                        } else if row.ids[1] == k {
                            (-row.n, row.ids[0])
                        } else {
                            continue;
                        };
                        if loaded(r)
                            && !b[other].moving_prescription()
                            && self.flight[other].carrier.is_none()
                        {
                            add_plane(&mut roots, &mut edges, i, axis, other);
                        }
                    }
                }
                i += 1;
            }
            if edges.is_empty() {
                continue;
            }
            let v: Vec<_> = roots.iter().map(|&k| wide_vector(b[k].v)).collect();
            let inv: Vec<_> = roots
                .iter()
                .map(|&k| f64::from(b[k].mass.inv_mass))
                .collect();
            if let Some(answer) = nearest(&v, &edges, &inv) {
                for (&k, velocity) in roots.iter().zip(answer) {
                    if b[k].dynamic() {
                        b[k].v = narrow_vector(velocity);
                    }
                }
            }
        }
    }
}

/// A binding plane expressed in the orthonormal basis of the earlier planes
/// and one new direction. All inner products use the inverse mass metric.
struct Binding {
    index: usize,
    axis: Vec<wide::Point>,
    previous: Vec<f64>,
    norm: f64,
    shift: f64,
}

fn bind(
    index: usize,
    plane: Plane,
    origin: &[wide::Point],
    inv: &[f64],
    active: &[Binding],
) -> Option<Binding> {
    let [a, b] = plane.ends;
    let mut axis = vec![wide::Point::ZERO; origin.len()];
    axis[a] = plane.normal;
    axis[b] = -plane.normal;
    let mut previous = vec![0.; active.len()];
    // A second pass keeps nearly parallel contact normals orthogonal.
    for _ in 0..2 {
        for (coef, prior) in previous.iter_mut().zip(active) {
            let scale = axis
                .iter()
                .zip(&prior.axis)
                .zip(inv)
                .map(|((n, q), w)| n.dot(*q) * w)
                .sum::<f64>();
            *coef += scale;
            for (n, q) in axis.iter_mut().zip(&prior.axis) {
                *n = *n - *q * scale;
            }
        }
    }
    let norm = axis
        .iter()
        .zip(inv)
        .map(|(n, w)| n.length_squared() * w)
        .sum::<f64>()
        .sqrt();
    if norm <= 32. * f64::EPSILON * ((inv[a] + inv[b]) * plane.normal.length_squared()).sqrt() {
        return None;
    }
    for n in &mut axis {
        *n = *n / norm;
    }
    let shift = (plane.closing(origin)
        - previous
            .iter()
            .zip(active)
            .map(|(c, q)| c * q.shift)
            .sum::<f64>())
        / norm;
    Some(Binding {
        index,
        axis,
        previous,
        norm,
        shift,
    })
}

/// Project onto all inequalities by adding a violated plane to the binding
/// set. A negative multiplier would pull at a contact. Move only until that
/// impulse reaches zero, release its plane, then solve the remaining set.
fn nearest(origin: &[wide::Point], planes: &[Plane], inv: &[f64]) -> Option<Vec<wide::Point>> {
    let mut best = origin.to_vec();
    let mut active = Vec::<Binding>::new();
    let mut impulses = vec![0.; planes.len()];
    loop {
        let Some((enter, plane)) = planes.iter().enumerate().find(|(i, p)| {
            let [a, b] = p.ends;
            let tolerance = 64.
                * f64::EPSILON
                * (1. + best[a].dot(p.normal).abs() + best[b].dot(p.normal).abs());
            p.closing(&best) > tolerance && !active.iter().any(|a| a.index == *i)
        }) else {
            return Some(best);
        };
        active.push(bind(enter, *plane, origin, inv, &active)?);
        loop {
            let mut trial: Vec<_> = active.iter().map(|a| a.shift).collect();
            for j in (0..trial.len()).rev() {
                trial[j] /= active[j].norm;
                let multiplier = trial[j];
                for (v, c) in trial[..j].iter_mut().zip(&active[j].previous) {
                    *v -= c * multiplier;
                }
            }
            let leaving = active
                .iter()
                .zip(&trial)
                .enumerate()
                .filter(|(_, (_, l))| **l < 0.)
                .map(|(i, (a, l))| {
                    let old = impulses[a.index];
                    (i, old / (old - l))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((leave, fraction)) = leaving {
                for (a, lambda) in active.iter().zip(&trial) {
                    let old = &mut impulses[a.index];
                    *old = (*old + fraction * (lambda - *old)).max(0.);
                }
                impulses[active[leave].index] = 0.;
                let removed = active.split_off(leave);
                for a in removed.into_iter().skip(1) {
                    active.push(bind(a.index, planes[a.index], origin, inv, &active)?);
                }
            } else {
                best.copy_from_slice(origin);
                for (a, lambda) in active.iter().zip(trial) {
                    impulses[a.index] = lambda;
                    for ((v, n), w) in best.iter_mut().zip(&a.axis).zip(inv) {
                        *v = *v - *n * (a.shift * w);
                    }
                }
                break;
            }
        }
    }
}

/// Name each contacting root and the prescribed root determining its placement.
pub(super) fn refuse(b: &[Body], flight: &[Flight], ids: [usize; 2]) -> Result<(), StepError> {
    let [a, z] = ids.map(|i| b[i].id);
    let contact = Pair::new(a, z)?;
    let mut sources = ids.map(|i| {
        b[flight[i]
            .carrier
            .map(|c| c.0)
            .or(flight[i].fixed_by)
            .unwrap_or(i)]
        .id
    });
    if sources == [a, z] {
        return Err(StepError::IncompatiblePrescribedPaths(contact));
    }
    if a > z {
        sources.swap(0, 1);
    }
    Err(StepError::PrescribedSqueeze { contact, sources })
}

/// What holds a swept pair this tick: nothing yet (`Open`), a response that
/// was no strike (`Responded`), a strike (`Impact`), or the manifold it rested
/// on when the step gathered it. Physical support and whether a strike has
/// occurred are separate: a slow response supports a pair without striking it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Support {
    Open,
    Responded,
    Impact,
    Manifold,
}

impl Support {
    pub(crate) fn at_gap(gap: f32, slop: f32) -> Self {
        if gap <= slop {
            Self::Manifold
        } else {
            Self::Open
        }
    }
    /// Records a response, and whether it was a strike.
    pub(super) fn respond(&mut self, struck: bool) {
        *self = match (*self, struck) {
            (Self::Open | Self::Responded, true) => Self::Impact,
            (Self::Open, false) => Self::Responded,
            (kept, _) => kept,
        };
    }
    /// Whether a response has held the pair this tick.
    pub(super) fn responded(self) -> bool {
        matches!(self, Self::Responded | Self::Impact)
    }
    /// Whether the pair was open when gathered and has not been struck.
    pub(super) fn unstruck(self) -> bool {
        matches!(self, Self::Open | Self::Responded)
    }
}

/// Whether a response is an impact (LLP 1188 D7): a pair open when the step
/// gathered it and not yet struck this tick that closes faster than a body
/// may sleep, or a pair resting on its manifold or already struck this tick
/// that closes faster than the restitution threshold, the speed a contact
/// answers with a bounce. A resting, rolling or sliding pair's responses hold
/// it on its surface and are contacts, which the touching set reports.
pub(super) fn strikes(support: Support, normal_speed: f32, config: PhysicsConfig) -> bool {
    let threshold = if support.unstruck() {
        config.linear_sleep_speed
    } else {
        config.restitution_threshold
    };
    -normal_speed > threshold
}

/// A closing witness of a moving or rebounding pair requires a response at
/// geometric contact, including a witness at the substep's end.
pub(super) fn owes_impact(
    normal_speed: f32,
    moving: bool,
    restitution: f32,
    config: PhysicsConfig,
) -> bool {
    normal_speed < -1e-6
        && (moving || restitution > 0. && normal_speed < -config.restitution_threshold)
}

/// Contacts on one plane. The fastest geometric contact remains the fallback
/// when the face cannot stay together during a substep.
pub(super) struct ClosingFace {
    fastest: Option<(f32, [V; 2])>,
    speed_range: [f32; 2],
    sum: [V; 2],
    speed_sum: f32,
    count: u32,
}

impl ClosingFace {
    pub(super) fn new() -> Self {
        Self {
            fastest: None,
            speed_range: [f32::INFINITY, f32::NEG_INFINITY],
            sum: [V::ZERO; 2],
            speed_sum: 0.,
            count: 0,
        }
    }

    pub(super) fn add(&mut self, speed: f32, arms: [V; 2], touching: bool, share: bool) {
        if touching && self.fastest.is_none_or(|old| speed < old.0) {
            self.fastest = Some((speed, arms));
        }
        if share {
            self.speed_range[0] = self.speed_range[0].min(speed);
            self.speed_range[1] = self.speed_range[1].max(speed);
            self.speed_sum += speed;
            self.sum[0] += arms[0];
            self.sum[1] += arms[1];
            self.count += 1;
        }
    }

    pub(super) fn witness(&self, tolerance: f32) -> Option<(f32, [V; 2])> {
        let fastest = self.fastest?;
        if self.count > 1
            && self.speed_range[1] - self.speed_range[0] <= tolerance
            && self.speed_range[1] < 0.
        {
            let count = self.count as f32;
            Some((self.speed_sum / count, self.sum.map(|arm| arm / count)))
        } else {
            Some(fastest)
        }
    }
}

/// Rotation and recovery of an offset root round both placed endpoints.
pub(super) fn angular_span(b: &Body, rate: f32, reach: f32, h: f32) -> f32 {
    32. * (1. + rate * h) * (reach + 2. * b.mass.local_centre.iter().map(|x| x.abs()).sum::<f32>())
}

/// Upper bound on support displacement from placing a moving body at two
/// rounded times. A stationary coordinate contributes no translation error.
pub(super) fn drift_error(b: Body, linear: V, rate: f32, reach: f32, n: V, h: f32) -> f32 {
    let n = array(n);
    let p = array(b.origin());
    let linear = array(linear);
    let mut span = 0.;
    for i in 0..p.len() {
        if linear[i] != 0. {
            span += n[i].abs() * (2. * p[i].abs() + 8. * linear[i].abs() * h);
        }
    }
    if b.rigid.ccd_mode & !NO_SLEEP != CcdMode::SWEPT {
        // The centre and the recovered root each round, even on a discrete
        // nonturning partner's first positive-time placement.
        let offset = array(b.centre_offset());
        for i in 0..p.len() {
            if offset[i] != 0. {
                span += 4. * n[i].abs() * (p[i].abs() + offset[i].abs());
            }
        }
    }
    if rate != 0. {
        span += angular_span(&b, rate, reach, h);
    }
    2. * f32::EPSILON + span * f32::EPSILON
}
/// Place both roots at the same absolute substep time.
pub(super) fn pair_at(
    d: &Derived,
    b: &[Body],
    flight: &[Flight],
    ids: [usize; 2],
    turns: [f32; 2],
    t: f32,
) -> Result<[Body; 2], StepError> {
    Ok([
        at_time(d, b, flight, (ids[0], turns[0]), t)?.0,
        at_time(d, b, flight, (ids[1], turns[1]), t)?.0,
    ])
}

/// Linear closing faster than both angular support speeds makes the unrounded
/// gap monotone. Only the terminal rounding band can contain a smaller placed
/// gap. Check those represented instants directly on the same authored plane.
pub(super) fn prescribed_end(
    shape: [(&Proxy, usize); 2],
    n: V,
    (depth, error): (f32, f32),
    (from, end, last): (f32, f32, bool),
    at: impl Fn(f32) -> Result<[Body; 2], StepError>,
    #[cfg(test)] work: &mut u64,
) -> Result<bool, StepError> {
    let gap = |[a, b]: [Body; 2]| {
        shape[0]
            .0
            .support_plane(shape[0].1, &a, a.pose.translation, -n)
            + shape[1]
                .0
                .support_plane(shape[1].1, &b, a.pose.translation, n)
            + f64::from(depth)
    };
    if !error.is_finite() {
        return Ok(false);
    }
    let terminal = at(end)?;
    if last
        && gap(terminal.map(|mut b| {
            b.pose = b.target.unwrap_or(b.pose);
            b
        })) < 0.
    {
        return Ok(false);
    }
    let mut room = gap(terminal);
    let mut clock = end.to_bits();
    let first = from.to_bits();
    let limit = clock.saturating_sub(u32::from(u16::MAX)).max(first);
    if room >= 0.
        && room < f64::from(error)
        && first < limit
        && gap(at(f32::from_bits(limit))?) < f64::from(error)
    {
        return Ok(false);
    }
    loop {
        #[cfg(test)]
        {
            *work += 1;
        }
        if !room.is_finite() || room < 0. {
            return Ok(false);
        }
        if room >= f64::from(error) || clock == first {
            return Ok(true);
        }
        if clock <= limit {
            return Ok(false);
        }
        clock -= 1;
        room = gap(at(f32::from_bits(clock))?);
    }
}

/// Each coordinate of a rounded, nonturning translation is monotone.
/// Use its actual endpoint range when a world-coordinate ulp consumes the
/// gap. The per-coordinate minima enclose every intervening placement.
pub(super) fn straight_advance(
    roots: [(&Body, &super::Flight, V, V); 2],
    n: V,
    sigma: f32,
    (from, end): (f32, f32),
) -> f32 {
    let ranges = roots.map(|(body, f, v, start)| {
        let offset = body.centre_offset();
        let discrete =
            !f.clamped && offset != V::ZERO && body.rigid.ccd_mode & !NO_SLEEP != CcdMode::SWEPT;
        let place = move |h: f32| {
            if !discrete {
                body.origin() + v * h
            } else if body.target.is_some() {
                (((body.p - offset) + v * h) + offset) - offset
            } else {
                (body.p + v * h) - offset
            }
        };
        let first = if from <= f.at { place(0.) } else { start };
        (place, first, start, f.at)
    });
    let clear = |t: f32| {
        let mut room = f64::from(sigma);
        for (j, (place, first, start, at)) in ranges.iter().enumerate() {
            let end = place((t - at).max(0.));
            let normal = if j == 0 { -n } else { n };
            for i in 0..array(end).len() {
                let delta =
                    |v| (f64::from(v) - f64::from(array(*start)[i])) * f64::from(array(normal)[i]);
                room += delta(array(*first)[i]).min(delta(array(end)[i])).min(0.);
            }
        }
        room >= 0.
    };
    if clear(end) {
        return f32::INFINITY;
    }
    let (mut lo, mut hi) = (from, end);
    for _ in 0..24 {
        let mid = lo + (hi - lo) * 0.5;
        if clear(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo - from).max(0.)
}

impl Drift {
    pub(crate) fn approach(a: &Proxy, i: usize, b: &Proxy, j: usize, prior: V) -> V {
        if prior != V::ZERO {
            let (p, q) = (a.placed.part(i), b.placed.part(j));
            for (face, other) in [(&p, &q), (&q, &p)] {
                if face.front().is_some() && face.face_height(other) < 0. && !face.covers(other) {
                    return V::ZERO;
                }
            }
        }
        prior
    }

    /// Keep the accepted front in the saved pair while a centre is behind
    /// its plane and the finite footprint still covers the face.
    pub(crate) fn retained_faces(
        &self,
        d: &Derived,
        b: &[Body],
        mut keep: impl FnMut(ManifoldKey, V),
    ) {
        for &(k, ids, _, prior, _) in &self.sweeps {
            let a = d.body(k.low).unwrap();
            let z = d.body(k.high).unwrap();
            for (face, i, body, j, fi, bi, sign) in [
                (a, k.low_subshape, z, k.high_subshape, ids[0], ids[1], 1.),
                (z, k.high_subshape, a, k.low_subshape, ids[1], ids[0], -1.),
            ] {
                let start = face.placed.part(i as usize);
                let Some(n) = start.front() else { continue };
                if prior.dot(n * sign) <= 0.
                    && start.face_height(&body.placed.part(j as usize)) < 0.
                {
                    continue;
                }
                let fp = face.parts.placed(&b[fi]);
                let op = body.parts.placed(&b[bi]);
                let f = fp.part(i as usize);
                let o = op.part(j as usize);
                if f.face_height(&o) < 0. && f.covers(&o) {
                    keep(k, f.front().unwrap() * sign);
                }
            }
        }
    }

    pub(super) fn stage_path(paths: &mut Vec<(u32, Aabb)>, d: &Derived, body: &Body, h: f32) {
        // Drift owns the refusal for an unrepresentable trajectory.
        let Some((travel, angle)) = displacement(body, h) else {
            return;
        };
        #[cfg(test)]
        d.visit(1);
        for id in d.family(body.id.index) {
            #[cfg(test)]
            d.visit(1);
            let Some(p) = d.get(id).filter(|p| p.collider.is_some()) else {
                continue;
            };
            if body.p == p.body.p && body.rot == p.body.rot && travel == Vec3::ZERO && angle == 0. {
                continue;
            }
            let margin = p.body.radius * angle.min(2.);
            let start = if body.p == p.body.p && body.rot == p.body.rot {
                p.placed.bounds(margin)
            } else {
                p.parts.placed(body).bounds(margin)
            };
            let path = Aabb {
                min: start.min + Vec3::new(travel.x.min(0.), travel.y.min(0.), travel.z.min(0.)),
                max: start.max + Vec3::new(travel.x.max(0.), travel.y.max(0.), travel.z.max(0.)),
            };
            if !p.bound.contains(&path) {
                paths.push((id, path));
            }
        }
    }

    pub(super) fn gather_paths(&mut self, w: &World, d: &Derived) {
        let swept = |p: &Proxy, q: &Proxy| {
            (p.body.rigid.ccd_mode | q.body.rigid.ccd_mode) & !NO_SLEEP == CcdMode::SWEPT
        };
        // Ordered by the bound's lowest X, then by collider and the rest of
        // the bound: a total order, so every sort gives the same list.
        sort_by(&mut self.changed_paths, |a, b| {
            #[cfg(test)]
            d.visit(1);
            let rest = |bound: &Aabb| {
                [
                    bound.min.y,
                    bound.min.z,
                    bound.max.x,
                    bound.max.y,
                    bound.max.z,
                ]
            };
            let (x, y) = (rest(&a.1), rest(&b.1));
            let order = a.1.min.x.total_cmp(&b.1.min.x).then(a.0.cmp(&b.0));
            (0..5)
                .fold(order, |o, i| o.then(x[i].total_cmp(&y[i])))
                .is_lt()
        });
        for (i, &(id, path)) in self.changed_paths.iter().enumerate() {
            let p = d.get(id).unwrap();
            query_path(w, d, path, |other| {
                #[cfg(test)]
                d.visit(1);
                if d.get(other).is_some_and(|q| swept(p, q)) {
                    self.discovered.extend(d.candidate(p, other, path));
                }
            });
            for &(other, bound) in &self.changed_paths[i + 1..] {
                #[cfg(test)]
                d.visit(1);
                if bound.min.x > path.max.x {
                    break;
                }
                let q = d.get(other).unwrap();
                if p.body.id != q.body.id && path.intersects(&bound) && p.allows(q) && swept(p, q) {
                    self.discovered
                        .push(Pair::new(p.id, q.id).expect("distinct colliders"));
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn first_rounded_centre_placement_is_inside_the_straight_bound() {
    let mut moving = Body {
        pose: Pose {
            translation: Vec3::X * 1.875,
            ..Pose::IDENTITY
        },
        ..Body::default()
    };
    moving.mass.local_centre[0] = 4_194_304.;
    moving.sync();
    let mut fixed = Body {
        pose: Pose::IDENTITY,
        ..Body::default()
    };
    fixed.sync();
    let f = super::Flight::default();
    let roots = [
        (&moving, &f, V::ZERO, moving.origin()),
        (&fixed, &f, V::ZERO, fixed.origin()),
    ];
    let time = straight_advance(roots, V::X, 0.0625, (0., 1.));
    let start = moving.origin();
    moving.drift(1.).unwrap();
    assert!(moving.origin().x - start.x > 0.0625);
    assert_eq!(time, 0.);
}

#[test]
fn a_column_shares_the_floor_impulse_across_its_active_planes() {
    let mut bodies = vec![Body::default(); 33];
    let mut flight = vec![Flight::default(); bodies.len()];
    for k in 1..bodies.len() {
        bodies[k].rigid.motion_kind = MotionKind::DYNAMIC;
        bodies[k].mass.inv_mass = 1. / k as f32;
        bodies[k].v = V::X * k as f32 - V::Y;
        if k > 1 {
            flight[k].planes[0] = (-V::Y, k - 1);
            flight[k].plane_count = 1;
        }
        if k + 1 < bodies.len() {
            let slot = flight[k].plane_count;
            flight[k].planes[slot] = (V::Y, k + 1);
            flight[k].plane_count += 1;
        }
    }
    let mut rest = vec![];
    let pair = clamp_velocity(&bodies, &flight, [0, 1], V::Y, &mut rest).unwrap();
    assert_eq!(rest.len(), bodies.len() - 2);
    for (id, v) in rest.into_iter().chain([(1, pair[1])]) {
        assert!((v - V::X * id as f32).length() < 1e-6);
    }
}

#[test]
fn clamp_law_accepts_the_full_range_of_positive_inverse_masses() {
    for inverse in [f32::MAX, f32::from_bits(1)] {
        let mut bodies = [Body::default(); 2];
        for (b, v) in bodies.iter_mut().zip([V::X, -V::X]) {
            b.rigid.motion_kind = MotionKind::DYNAMIC;
            b.mass.inv_mass = inverse;
            b.v = v + V::Y;
        }
        let answer = clamp_velocity(&bodies, &[Flight::default(); 2], [0, 1], V::X, &mut vec![]);
        assert!(answer
            .unwrap()
            .into_iter()
            .all(|v| (v - V::Y).length() < 1e-6));
    }
}

#[test]
fn clamp_law_tangential_speed_does_not_hide_a_closing_rate() {
    let mut bodies = [Body::default(); 2];
    for (body, sign) in bodies.iter_mut().zip([1., -1.]) {
        body.rigid.motion_kind = MotionKind::DYNAMIC;
        body.mass.inv_mass = 1.;
        body.v = (V::X * f32::MAX + V::Y) * sign;
    }
    let got = clamp_velocity(&bodies, &[Flight::default(); 2], [0, 1], V::Y, &mut vec![]).unwrap();
    for (v, body) in got.into_iter().zip(bodies) {
        assert_eq!(v.x, body.v.x);
        assert!(v.y.abs() < 1e-6);
    }
}
