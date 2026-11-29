use super::*;
use exact_game_math::Quat;
use exact_game_spatial::Aabb;
#[path = "../../core/src/tier_sweep_paths.rs"]
mod paths;
pub(crate) use paths::Support;

fn displacement(body: &Body, h: f32) -> Option<(Vec3, f32)> {
    let v = body.v * h;
    check_vec2(body.p + v).ok()?;
    Some((space(v), body.spin.abs() * h))
}
fn query_path(w: &World, d: &Derived, path: Aabb, mut hit: impl FnMut(u32)) {
    d.grid.query(w, path, |e| hit(e.index));
}

#[derive(Clone, Copy)]
struct Hit(V, Axis, f32, [V; 2]);
#[derive(Clone, Copy, Default)]
struct Flight {
    at: f32,
    advances: u32,
    clamped: bool,
    /// A body clamped against a prescribed blocker rides in that blocker's
    /// frame: its slot, and the body's centre and rotation relative to it.
    carrier: Option<(usize, V, Quat)>,
}

/// Development-only counts of sweep work: searches, distance evaluations and
/// transformed vertices. Empty outside tests.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct SweepWork {
    #[cfg(test)]
    pub counts: [u64; 3],
    /// Seed: place a whole chain for each segment's search.
    #[cfg(test)]
    pub whole_chain_seed: bool,
    #[cfg(test)]
    pub hold_turning_seed: bool,
    /// Seed: a core that does not turn has no reach in the other's frame.
    #[cfg(test)]
    pub zero_reach_seed: bool,
    /// Seed: a solid pair advances on its clipped gap alone.
    #[cfg(test)]
    pub clipped_gap_seed: bool,
}
impl SweepWork {
    #[inline]
    fn count(&mut self, _search: u64, _distance: u64, _vertices: u64) {
        #[cfg(test)]
        {
            self.counts[0] += _search;
            self.counts[1] += _distance;
            self.counts[2] += _vertices;
        }
    }
}

/// Places a carried body at its relative placement in the carrier's frame.
fn carry(body: &mut Body, carrier: &Body, (at, turn): (V, Quat)) -> Result<(), StepError> {
    body.p = carrier.p + rotate(carrier.rot, at);
    body.pose.rotation = canonical_quat((carrier.pose.rotation * turn).normalize())?;
    body.rot = basis(body.pose.rotation);
    body.drift(0.)
}

/// A body at absolute substep time `t`, with the velocity and angular radius
/// that bound its points' speed from then on.
fn at_time(
    b: &[Body],
    flight: &[Flight],
    (i, turn): (usize, f32),
    t: f32,
) -> Result<(Body, V, f32), StepError> {
    let mut body = b[i];
    let f = flight[i];
    if let Some((y, at, rotation)) = f.carrier {
        let mut c = b[y];
        if t > flight[y].at {
            c.drift(t - flight[y].at)?;
        }
        carry(&mut body, &c, (at, rotation))?;
        let arm = body.p - c.origin();
        body.v = c.prescribed_linear + tangent_2d(arm) * c.spin;
        body.spin = c.spin;
        body.mass.inv_mass = 0.;
        body.mass.inv_inertia = 0.;
        let (v, r) = c.sweep_motion(turn + arm.length());
        return Ok((body, v, r));
    }
    if f.clamped {
        body.v = V::ZERO;
        body.spin = 0.;
        body.mass.inv_mass = 0.;
        body.mass.inv_inertia = 0.;
    } else if t > f.at {
        body.drift(t - f.at)?;
    }
    let (v, r) = body.sweep_motion(turn);
    Ok((body, v, r))
}

/// A support plane fixed in a body frame can follow a turning face, including
/// every point tied for support at contact. The curvature encloses the whole
/// interval, including any change of the supporting feature.
fn turning_advance(
    motion: [(Body, V, f32); 2],
    n: V,
    (left, eps, slop): (f32, f32, f32),
    key: ManifoldKey,
    placed: impl Fn(&Body, u32) -> (Geometry, usize, usize),
    end_at: impl Fn(f32) -> Result<[Body; 2], StepError>,
    #[cfg(test)] probes: &mut u64,
) -> Result<f32, StepError> {
    let start = motion.map(|m| m.0);
    #[allow(unused_mut)]
    let mut gap = |poses: [Body; 2], n: V| {
        #[cfg(test)]
        {
            *probes += 1;
        }
        let [a, b] = poses;
        let (ga, ia, _) = placed(&a, key.low_subshape);
        let (gb, ib, _) = placed(&b, key.high_subshape);
        ga.part(ia).lowest(-n, a.p) + gb.part(ib).lowest(n, a.p)
    };
    let gap0 = gap(start, n);
    if !gap0.is_finite() || gap0 < -slop.max(eps) {
        return Ok(0.);
    }
    let pivot = |b: Body| if b.target.is_some() { b.origin() } else { b.p };
    let distance = (pivot(start[1]) - pivot(start[0])).length();
    let speed = (motion[1].1 - motion[0].1).length();
    let spins = start.map(|b| b.spin.abs());
    // A convex pair touching to within the slop is held above that floor,
    // as the support-plane advance holds it; a pair with a chain segment is
    // held at its first gap (`slop` is zero for it).
    let floor = if slop > 0. && gap0 <= eps {
        -slop
    } else {
        gap0.min(0.)
    };
    // An interval is clear when the gap, bounded below by a parabola of the
    // curvature bound through both endpoints, stays above the floor.
    #[allow(unused_mut)]
    let mut clear = |dt| -> Result<bool, StepError> {
        let end = end_at(dt)?;
        for frame in [None, Some(0), Some(1)] {
            let rate = frame.map_or(0., |i| spins[i]);
            if frame.is_some() && rate == 0. {
                continue;
            }
            let cores = [0, 1].map(|i| {
                (
                    if frame == Some(i) {
                        0.
                    } else {
                        spins[i] + rate
                    },
                    motion[i].2,
                )
            });
            let error = support_chord_error(dt, distance, speed, rate, cores);
            let normal = frame.map_or(n, |i| rotate(end[i].rot, unrotate(start[i].rot, n)));
            let a = gap0 - floor;
            let b = gap(end, normal) - floor;
            if b >= 0. && error <= a + b + 2. * exact_game_math::sqrt(a * b) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if clear(left)? {
        return Ok(left);
    }
    let mut no = left;
    for _ in 0..24 {
        let mut yes = no * 0.5;
        if !clear(yes)? {
            no = yes;
            continue;
        }
        for _ in 0..7 {
            let trial = (yes + no) * 0.5;
            if clear(trial)? {
                yes = trial;
            } else {
                no = trial;
            }
        }
        return Ok(yes);
    }
    Ok(0.)
}

fn search(
    (b, flight): (&[Body], &[Flight]),
    &(key, ids, restitution, support): &Sweep,
    d: &Derived,
    (clock, remain, config): (f32, f32, PhysicsConfig),
    budget: u32,
    work: &mut SweepWork,
    #[cfg(test)] fault: crate::support_tests::SupportFault,
    #[cfg(test)] (visits, repeat_distance): (&mut u64, bool),
) -> Result<Option<(f32, Option<Hit>, u32)>, StepError> {
    #[cfg(test)]
    let whole = work.whole_chain_seed;
    let slop = config.slop;
    let low = d.body(key.low).unwrap();
    let high = d.body(key.high).unwrap();
    let placed = |b: &Body, i: u32| {
        let parts = if b.id == low.body.id {
            &low.parts
        } else {
            &high.parts
        };
        #[cfg(test)]
        if whole {
            return parts.placed_whole(b, i as usize);
        }
        parts.placed_part(b, i as usize)
    };
    work.count(1, 0, 0);
    #[cfg(test)]
    {
        *visits += 1;
    }
    let allowance = low.parts.sweep_slop(slop).min(high.parts.sweep_slop(slop));
    #[cfg(test)]
    let allowance = fault.depth(low.body.dynamic() && high.body.dynamic(), allowance, slop);
    #[cfg(test)]
    if fault == crate::support_tests::SupportFault::ClampSupport && support == Support::Manifold {
        return Ok(Some((0., None, 0)));
    }
    let thin = allowance > 0. && allowance < slop;
    let face_depth = if thin { allowance } else { 0. };
    let speed_tolerance = face_depth / (config.dt / config.substeps as f32);
    let supported = support != Support::Open;
    // A thin solid remains on its surface between the impact and the next
    // manifold gather. Otherwise gravity consumes its thickness in free drift.
    let allowance = if thin && support.responded() {
        allowance.min(f32::EPSILON)
    } else {
        allowance
    };
    let mut time = 0.;
    let mut tiny = false;
    let mut follows_touch = false;
    let eps = 1e-6 * (low.body.radius + high.body.radius).max(1.);
    // How far rotation can move each shape's support: its core's reach. A
    // core that does not turn still turns in the other body's frame.
    let turns = [0, 1].map(|end| {
        #[cfg(test)]
        if work.zero_reach_seed && b[ids[end]].spin == 0. {
            return 0.;
        }
        let p = [low, high][end];
        let part = [key.low_subshape, key.high_subshape][end];
        p.parts
            .part_turn(part as usize, vec2(p.body.mass.local_centre))
    });
    for advances in 0..=budget {
        let (a, va, ra) = at_time(b, flight, (ids[0], turns[0]), clock + time)?;
        let (z, vz, rz) = at_time(b, flight, (ids[1], turns[1]), clock + time)?;
        let (ga, ia, na) = placed(&a, key.low_subshape);
        let (gz, iz, nz) = placed(&z, key.high_subshape);
        work.count(0, 1, (na + nz) as u64);
        let distance = || geometry::sweep_patch(&ga.part(ia), &gz.part(iz));
        #[cfg(test)]
        {
            *visits += 1;
            if repeat_distance {
                for _ in 0..512 {
                    std::hint::black_box(distance());
                    *visits += 1;
                }
            }
        }
        let p = distance();
        let nearest = p.nearest();
        let Some(mut sigma) = p.lower_bound.or_else(|| nearest.map(|p| p.0)) else {
            return Ok(None);
        };
        #[cfg(test)]
        let cap = !work.clipped_gap_seed;
        #[cfg(not(test))]
        let cap = true;
        let (pa, pz) = (ga.part(ia), gz.part(iz));
        let clipped = !(pa.is_segment() || pz.is_segment() || pa.is_rounded() || pz.is_rounded());
        if cap && clipped && p.lower_bound.is_none() {
            // A polygon's witness clipped to the other's face can miss a
            // corner nearer along `n`, such as one past a platform's edge, so
            // the gap of two polygons is at most the one between the planes
            // through both supports, with no tolerance added. A disc's or a
            // capsule's gap is the distance between closest core points less
            // the radii, whose plane already separates the whole shapes; a
            // chain segment's bound is already such a plane.
            let plane = pa.lowest(-p.n, a.p) + pz.lowest(p.n, a.p);
            sigma = sigma.min(plane);
        }
        if nearest.is_none() && sigma <= 0. {
            return Ok(Some((time, None, advances)));
        }
        let turning = a.spin.abs() * ra + z.spin.abs() * rz;
        // Angular travel beyond the resting band requires a geometric
        // certificate until a contact row or an impact supplies support.
        let allowance = if !supported && turning * (config.dt / config.substeps as f32) > allowance
        {
            0.
        } else {
            allowance
        };
        let beta = (-(vz - va).dot(p.n) + a.spin.abs() * ra) + z.spin.abs() * rz;
        // A convex pair touching to within the slop (the depth a resting
        // contact holds) is clear while it cannot pass that floor, and
        // otherwise is met at contact: a body sliding on another keeps its
        // motion. A chain segment's bound is one plane over the segment and
        // its ends, which does not hold a corner's depth, so a pair with a
        // chain is held at contact.
        let segment = ga.part(ia).is_segment() || gz.part(iz).is_segment();
        let mut contacts = paths::ClosingFace::new();
        for pt in &p.points[..p.count] {
            let gap = (pt.b - pt.a).dot(p.n);
            if gap <= eps + face_depth {
                let arms = [pt.a - a.p, pt.b - z.p];
                let speed = ((z.v - a.v).dot(p.n) + cross(arms[1], p.n) * z.spin)
                    - cross(arms[0], p.n) * a.spin;
                contacts.add(speed, arms, gap <= eps, thin);
            }
        }
        let closing = contacts.witness(speed_tolerance).map(|(vn, raw)| {
            let axis = Axis::new(raw.map(|r| V::splat(cross(r, p.n))), &a, &z);
            (vn, (axis, raw))
        });
        let moving =
            (vz - va).length() + a.spin.abs() * low.body.radius + z.spin.abs() * high.body.radius
                > config.linear_sleep_speed;
        let owes_impact = advances < budget
            && closing.is_some_and(|(vn, _)| paths::owes_impact(vn, moving, restitution, config));
        let left = remain - time;
        if beta <= 0. || sigma > beta * left + eps {
            return Ok(None);
        }
        if !owes_impact
            && !segment
            && allowance > 0.
            && sigma <= eps
            && sigma + allowance > beta * left + if allowance < slop { -eps } else { eps }
        {
            return Ok(None);
        }
        if let Some((vn, (contact, raw))) = closing {
            if vn < -1e-6 && advances < budget {
                let hit = (contact.diag.x > 0. && contact.diag.x.is_finite())
                    .then_some(Hit(p.n, contact, vn, raw));
                return Ok(Some((time, hit, advances + 1)));
            }
            if vn >= -1e-6 && turning > 0. {
                #[cfg(test)]
                if work.hold_turning_seed {
                    return Ok(Some((time, None, advances)));
                }
                follows_touch = true;
            }
        }
        // A pivot can retain a small positive gap while the angular bound
        // predicts closure. The chord also certifies this part of its turn.
        let pivot =
            supported && !segment && nearest.is_some() && turning > (vz - va).dot(p.n).abs();
        if follows_touch || pivot {
            if advances == budget || ids.into_iter().any(|i| flight[i].carrier.is_some()) {
                return Ok(Some((time, None, advances)));
            }
            let left = remain - time;
            if left == 0. {
                return Ok(None);
            }
            let end_at = |dt| {
                let at = clock + (time + dt);
                Ok([
                    at_time(b, flight, (ids[0], turns[0]), at)?.0,
                    at_time(b, flight, (ids[1], turns[1]), at)?.0,
                ])
            };
            let dt = turning_advance(
                [(a, va, ra), (z, vz, rz)],
                p.n,
                (left, eps, if segment { 0. } else { allowance }),
                key,
                placed,
                end_at,
                #[cfg(test)]
                visits,
            )?;
            if dt >= left {
                return Ok(None);
            }
            if dt >= 1e-7 && time + dt > time {
                time += dt;
                tiny = false;
                continue;
            }
        }
        if sigma <= 0. {
            return Ok(Some((time, None, advances)));
        }
        let dt = (sigma / beta).min(remain - time);
        if advances == budget || beta <= 1e-6 || tiny || time + dt == time {
            return Ok(Some((time, None, advances)));
        }
        tiny = dt < 1e-7;
        time += dt;
    }
    unreachable!()
}
#[derive(Default)]
pub(crate) struct Drift {
    #[cfg(test)]
    pub(crate) fault: crate::support_tests::SupportFault,
    pub sweeps: Vec<Sweep>,
    pub impacts: Vec<Impact>,
    pub discovered: Vec<Pair>,
    pub clamped: u64,
    #[cfg(test)]
    pub(crate) phase_sweep: u64,
    #[cfg(test)]
    pub(crate) repeat_distance: bool,
    pub work: SweepWork,
    /// Seed: a step that reads the first body in the world's delivery order.
    #[cfg(test)]
    pub delivery_seed: bool,
    /// Impacts the last commit did not publish past `max_impacts`.
    pub(crate) over_capacity: u64,
    /// Every swept response of the attempt, struck or not, for the corpus.
    #[cfg(test)]
    pub(crate) responses: Vec<Impact>,
    /// Where a step is watched for pushes, the pairs a swept response gave a
    /// positive normal impulse, published or not.
    pub(crate) pushed: Option<Vec<ManifoldKey>>,
    flight: Vec<Flight>,
    changed_paths: Vec<(u32, Aabb)>,
}
impl Drift {
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        use crate::work_laws::bytes;
        bytes(&self.sweeps)
            + bytes(&self.impacts)
            + bytes(&self.discovered)
            + bytes(&self.flight)
            + bytes(&self.changed_paths)
    }
    pub fn drift(
        &mut self,
        b: &mut [Body],
        (w, d): (&World, &Derived),
        sub: u32,
        c: PhysicsConfig,
        l: Limits,
    ) -> Result<(), StepError> {
        let h = c.dt / c.substeps as f32;
        #[cfg(test)]
        if self.delivery_seed {
            let mut first = None;
            w.query::<&RigidBody2D>().for_each_entity(|e, _| {
                first.get_or_insert(e.index);
            });
            if let Some(body) = b.iter_mut().find(|body| Some(body.id.index) == first) {
                body.v.x += 1e-3;
            }
        }
        self.changed_paths.clear();
        if b.iter()
            .any(|body| body.rigid.ccd_mode & !NO_SLEEP == CcdMode::SWEPT)
        {
            for body in b.iter().filter(|b| b.dynamic()) {
                Self::stage_path(&mut self.changed_paths, d, body, h);
            }
        }
        if self.sweeps.is_empty() {
            for body in b {
                body.drift(h)?;
            }
        } else {
            self.sweep(b, d, (sub, h), c, l)?;
        }
        self.gather_paths(w, d);
        Ok(())
    }

    /// The swept event loop, kept out of line so a step without sweeps stays small.
    #[inline(never)]
    fn sweep(
        &mut self,
        b: &mut [Body],
        d: &Derived,
        (sub, h): (u32, f32),
        c: PhysicsConfig,
        l: Limits,
    ) -> Result<(), StepError> {
        let mut clock = 0.;
        let flight = &mut self.flight;
        flight.clear();
        flight.resize(b.len(), Flight::default());

        #[cfg(test)]
        let mut iterations = 0;
        // Hits that fall exactly at the substep's end are drained too, in key
        // order; a clamp there has no remainder to hold.
        while clock <= h {
            let remaining = h - clock;
            #[cfg(test)]
            {
                iterations += 1;
                let dynamic = b.iter().filter(|body| body.dynamic()).count() as u64;
                super::geometry_corpus::assert_clamp_iterations(
                    iterations,
                    dynamic,
                    l.max_ccd_advances,
                );
            }
            let mut first: Option<(f32, Option<Hit>, &mut Sweep, u32)> = None;
            for sweep in &mut self.sweeps {
                #[cfg(test)]
                {
                    self.phase_sweep += 1;
                }
                let ids = sweep.1;
                if !ids
                    .into_iter()
                    .any(|i| b[i].dynamic() && !flight[i].clamped)
                {
                    continue;
                }
                let cap = l.max_ccd_advances - flight[ids[0]].advances.max(flight[ids[1]].advances);
                if let Some((t, hit, count)) = search(
                    (b, flight),
                    sweep,
                    d,
                    (clock, remaining, c),
                    cap,
                    &mut self.work,
                    #[cfg(test)]
                    self.fault,
                    #[cfg(test)]
                    (&mut self.phase_sweep, self.repeat_distance),
                )? {
                    if first.as_ref().is_none_or(|&(best, ..)| t < best) {
                        first = Some((t, hit, sweep, count));
                    }
                }
            }
            let Some((dt, hit, sweep, count)) = first else {
                break;
            };
            let (key, ids, restitution, ..) = *sweep;
            if remaining == 0. && hit.is_none() {
                break;
            }
            clock = (clock + dt).min(h);
            let remaining = h - clock;
            for i in ids {
                if b[i].dynamic() && !flight[i].clamped {
                    let state = &mut flight[i];
                    if clock > state.at {
                        b[i].drift(clock - state.at)?;
                        state.at = clock;
                    }
                    state.advances += count;
                }
            }
            match hit {
                None => {
                    let [i, j] = ids;
                    for (x, y) in [(i, j), (j, i)] {
                        if b[x].dynamic() && !flight[x].clamped {
                            flight[x] = Flight {
                                clamped: true,
                                ..Flight::default()
                            };
                            // A body clamped against a prescribed blocker, or against a body
                            // riding one, rides that blocker for the remainder; candidates
                            // along that path are found before its end is placed.
                            let carrier = if b[y].target.is_some() {
                                Some(y)
                            } else {
                                flight[y].carrier.map(|c| c.0)
                            };
                            if let Some(y) = carrier {
                                let mut blocker = b[y];
                                blocker.drift(clock - flight[y].at)?;
                                let relative = (
                                    unrotate(blocker.rot, b[x].p - blocker.p),
                                    blocker.pose.rotation.inverse() * b[x].pose.rotation,
                                );
                                flight[x].carrier = Some((y, relative.0, relative.1));
                                let mut end = b[y];
                                end.drift(h - flight[y].at)?;
                                for id in d.family(b[x].id.index) {
                                    let p = d.get(id).unwrap();
                                    let radius =
                                        p.body.radius + (b[x].p - blocker.origin()).length();
                                    let path = bounds(&[blocker.origin(), end.origin()], radius);
                                    if !p.bound.contains(&path) {
                                        self.changed_paths.push((id, path));
                                    }
                                }
                            }
                        }
                    }
                    self.clamped = self
                        .clamped
                        .checked_add(1)
                        .ok_or(StepError::Overflow("clamped CCD"))?;
                }
                Some(Hit(n, f, vn, raw)) => {
                    let k = f.diag.x;
                    let struck = paths::strikes(sweep.3, vn, c);
                    #[cfg(test)]
                    let struck =
                        struck || self.fault == crate::support_tests::SupportFault::EveryResponse;
                    sweep.3.respond(struck);
                    let bounce = f32::from(vn < -c.restitution_threshold) * restitution;
                    let impulse = check_finite(-(1. + bounce) * vn / k)?;
                    if let Some(pushed) = self.pushed.as_mut().filter(|_| impulse > 0.) {
                        pushed.push(key);
                    }
                    // An impact slower than the restitution threshold holds a
                    // body on a surface: it bounds friction by its impulse as
                    // a contact row does, the slip left after the normal
                    // impulse removed up to `mu` times that impulse. A faster
                    // impact is the normal solve alone.
                    let slow = vn >= -c.restitution_threshold;
                    let [i, j] = ids;
                    let mut x = at_time(b, flight, (i, 0.), clock)?.0;
                    let mut y = at_time(b, flight, (j, 0.), clock)?.0;
                    x.v -= n * (impulse * x.mass.inv_mass);
                    x.spin -= impulse * x.mass.inv_inertia * f.arm[0].x;
                    y.v += n * (impulse * y.mass.inv_mass);
                    y.spin += impulse * y.mass.inv_inertia * f.arm[1].x;
                    let t = tangent_2d(n);
                    let point = |b: &Body, r: V| b.v + V::new(-b.spin * r.y, b.spin * r.x);
                    let slip = (point(&y, raw[1]) - point(&x, raw[0])).dot(t);
                    let arm = raw.map(|r| cross(r, t));
                    let kt = (x.mass.inv_mass + y.mass.inv_mass)
                        + arm[0] * arm[0] * x.mass.inv_inertia
                        + arm[1] * arm[1] * y.mass.inv_inertia;
                    let friction = |k: EntityKey| d.body(k).map_or(0., |p| p.material.friction);
                    let bound = combine_friction(friction(key.low), friction(key.high)) * impulse;
                    let jt = if kt > 0. && slow {
                        // Bounded by `max` and `min`: `f32::clamp` links float
                        // formatting for its panic message.
                        check_finite((-slip / kt).max(-bound).min(bound))?
                    } else {
                        0.
                    };
                    for (end, i) in ids.into_iter().enumerate() {
                        if flight[i].clamped {
                            continue;
                        }
                        let body = &mut b[i];
                        let sign = if end == 0 { -1. } else { 1. };
                        let (j, jt) = (sign * impulse, sign * jt);
                        body.v += (n * j + t * jt) * body.mass.inv_mass;
                        body.spin += (j * f.arm[end].x + jt * arm[end]) * body.mass.inv_inertia;
                        if body.dynamic() {
                            Self::stage_path(&mut self.changed_paths, d, body, remaining);
                        }
                    }
                    let impact = Impact {
                        substep: sub,
                        toi_bits: (clock / h).to_bits(),
                        low: key.low,
                        high: key.high,
                        low_subshape: key.low_subshape,
                        high_subshape: key.high_subshape,
                        normal: [n.x, n.y, 0.],
                        impulse,
                    };
                    #[cfg(test)]
                    self.responses.push(impact);
                    if !struck {
                        continue;
                    }
                    self.impacts.push(impact);
                }
            }
        }
        for (body, state) in b.iter_mut().zip(flight.iter()) {
            if !state.clamped && h > state.at {
                body.drift(h - state.at)?;
            }
        }
        for (x, state) in flight.iter().enumerate() {
            if let Some((y, at, turn)) = state.carrier {
                let carrier = b[y];
                carry(&mut b[x], &carrier, (at, turn))?;
            }
        }
        Ok(())
    }
}

/// The time the sweep certifies for two bodies from the start of a substep
/// of length `remain`, and whether it ends at an impact: none where the whole
/// substep is clear.
#[cfg(test)]
pub(crate) fn certify(
    d: &Derived,
    bodies: [Body; 2],
    (a, b): (Entity, Entity),
    remain: f32,
    seed: bool,
) -> Result<Option<(f32, bool)>, StepError> {
    let (low, high) = (EntityKey::from_entity(a), EntityKey::from_entity(b));
    let (key, ids) = match low < high {
        true => (Pair { low, high }, [0, 1]),
        false => (
            Pair {
                low: high,
                high: low,
            },
            [1, 0],
        ),
    };
    let sweep: Sweep = (boundary::key(key, 0, 0), ids, 0., Support::Open);
    let flight = [Flight::default(); 2];
    let mut work = SweepWork {
        zero_reach_seed: seed,
        ..Default::default()
    };
    let found = search(
        (&bodies, &flight),
        &sweep,
        d,
        (0., remain, PhysicsConfig::default()),
        Limits::default().max_ccd_advances,
        &mut work,
        Default::default(),
        (&mut 0, false),
    )?;
    Ok(found.map(|f| (f.0, f.1.is_some())))
}
