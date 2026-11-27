use super::*;
use exact_game_math::Quat;

#[derive(Clone, Copy)]
struct Hit(V, Axis, f32);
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
    (left, eps): (f32, f32),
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
    if !gap0.is_finite() || gap0 < -eps {
        return Ok(0.);
    }
    let pivot = |b: Body| if b.target.is_some() { b.origin() } else { b.p };
    let distance = (pivot(start[1]) - pivot(start[0])).length();
    let speed = (motion[1].1 - motion[0].1).length();
    let spins = start.map(|b| b.spin.abs());
    let floor = gap0.min(0.);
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
    &(key, ids, _): &Sweep,
    d: &Derived,
    (clock, remain): (f32, f32),
    budget: u32,
    work: &mut SweepWork,
    #[cfg(test)] (visits, repeat_distance): (&mut u64, bool),
) -> Result<Option<(f32, Option<Hit>, u32)>, StepError> {
    #[cfg(test)]
    let whole = work.whole_chain_seed;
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
        let Some(sigma) = p.lower_bound.or_else(|| nearest.map(|p| p.0)) else {
            return Ok(None);
        };
        if nearest.is_none() && sigma <= 0. {
            return Ok(Some((time, None, advances)));
        }
        let turning = a.spin.abs() * ra + z.spin.abs() * rz;
        let beta = (-(vz - va).dot(p.n) + a.spin.abs() * ra) + z.spin.abs() * rz;
        if beta <= 0. || sigma > beta * (remain - time) + eps {
            return Ok(None);
        }
        let closing = p.points[..p.count]
            .iter()
            .filter(|pt| (pt.b - pt.a).dot(p.n) <= eps)
            .map(|pt| {
                let arms = [pt.a - a.p, pt.b - z.p].map(|r| V::splat(cross(r, p.n)));
                let axis = Axis::new(arms, &a, &z);
                (axis.speed(&a, &z, p.n).x, axis)
            })
            .min_by(|a, b| norm_zero(a.0).total_cmp(&norm_zero(b.0)));
        if let Some((vn, contact)) = closing {
            if vn < -1e-6 && advances < budget {
                let hit = (contact.diag.x > 0. && contact.diag.x.is_finite())
                    .then_some(Hit(p.n, contact, vn));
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
        if follows_touch {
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
                (left, eps),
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
    flight: Vec<Flight>,
}
impl Drift {
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        use crate::work_laws::bytes;
        bytes(&self.sweeps) + bytes(&self.impacts) + bytes(&self.discovered) + bytes(&self.flight)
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
        if self.sweeps.is_empty() {
            for b in b {
                b.drift(h)?;
            }
            return Ok(());
        }
        self.sweep(b, (w, d), (sub, h), c, l)
    }
    /// The swept event loop, kept out of line so a step without sweeps stays small.
    #[inline(never)]
    fn sweep(
        &mut self,
        b: &mut [Body],
        (w, d): (&World, &Derived),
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
            let mut first: Option<(f32, Option<Hit>, &Sweep, u32)> = None;
            for sweep in &self.sweeps {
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
                    (clock, remaining),
                    cap,
                    &mut self.work,
                    #[cfg(test)]
                    (&mut self.phase_sweep, self.repeat_distance),
                )? {
                    if first.as_ref().is_none_or(|&(best, ..)| t < best) {
                        first = Some((t, hit, sweep, count));
                    }
                }
            }
            let Some((dt, hit, &(key, ids, restitution), count)) = first else {
                break;
            };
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
                                let mut ridden = b[x];
                                carry(&mut ridden, &end, relative)?;
                                for id in d.family(b[x].id.index) {
                                    let p = d.get(id).unwrap();
                                    let path = bounds(&[b[x].p, ridden.p], p.body.radius);
                                    d.grid.query(w, path, |e| {
                                        self.discovered.extend(d.candidate(p, e.index, path))
                                    });
                                }
                            }
                        }
                    }
                    self.clamped = self
                        .clamped
                        .checked_add(1)
                        .ok_or(StepError::Overflow("clamped CCD"))?;
                }
                Some(Hit(n, f, vn)) => {
                    let k = f.diag.x;
                    let bounce = f32::from(vn < -c.restitution_threshold) * restitution;
                    let impulse = check_finite(-(1. + bounce) * vn / k)?;
                    for (end, i) in ids.into_iter().enumerate() {
                        if flight[i].clamped {
                            continue;
                        }
                        let body = &mut b[i];
                        let j = if end == 0 { -impulse } else { impulse };
                        body.v += n * (j * body.mass.inv_mass);
                        body.spin += j * body.mass.inv_inertia * f.arm[end].x;
                        if !body.dynamic() {
                            continue;
                        }
                        let end = check_vec2(body.p + body.v * remaining)?;
                        for id in d.family(body.id.index) {
                            let p = d.get(id).unwrap();
                            let path = bounds(&[body.p, end], p.body.radius);
                            d.grid.query(w, path, |e| {
                                self.discovered.extend(d.candidate(p, e.index, path))
                            });
                        }
                    }
                    self.impacts.push(Impact {
                        substep: sub,
                        toi_bits: (clock / h).to_bits(),
                        low: key.low,
                        high: key.high,
                        low_subshape: key.low_subshape,
                        high_subshape: key.high_subshape,
                        normal: [n.x, n.y, 0.],
                        impulse,
                    });
                    capacity("impacts", self.impacts.len() as u64, l.max_impacts)?;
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
    let sweep: Sweep = (boundary::key(key, 0, 0), ids, 0.);
    let flight = [Flight::default(); 2];
    let mut work = SweepWork {
        zero_reach_seed: seed,
        ..Default::default()
    };
    let found = search(
        (&bodies, &flight),
        &sweep,
        d,
        (0., remain),
        Limits::default().max_ccd_advances,
        &mut work,
        (&mut 0, false),
    )?;
    Ok(found.map(|f| (f.0, f.1.is_some())))
}
