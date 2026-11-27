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

fn search(
    b: &[Body],
    flight: &[Flight],
    &(key, ids, _): &Sweep,
    d: &Derived,
    (clock, remain): (f32, f32),
    budget: u32,
    work: &mut SweepWork,
) -> Result<Option<(f32, Option<Hit>, u32)>, StepError> {
    #[cfg(test)]
    let whole = work.whole_chain_seed;
    let placed = |b: &Body, i: u32| {
        let parts = &d.get(b.id.index).unwrap().parts;
        #[cfg(test)]
        if whole {
            return parts.placed_whole(b, i as usize);
        }
        parts.placed_part(b, i as usize)
    };
    work.count(1, 0, 0);
    let mut time = 0.;
    let mut tiny = false;
    let eps = 1e-6 * (b[ids[0]].radius + b[ids[1]].radius).max(1.);
    // How far rotation can move each shape's support: its core's reach.
    let turns = ids.map(|i| {
        let body = &b[i];
        d.get(body.id.index)
            .unwrap()
            .parts
            .turn(vec2(body.mass.local_centre))
    });
    for advances in 0..=budget {
        let (a, va, ra) = at_time(b, flight, (ids[0], turns[0]), clock + time)?;
        let (z, vz, rz) = at_time(b, flight, (ids[1], turns[1]), clock + time)?;
        let (ga, ia, na) = placed(&a, key.low_subshape);
        let (gz, iz, nz) = placed(&z, key.high_subshape);
        work.count(0, 1, (na + nz) as u64);
        let p = geometry::sweep_patch(&ga.part(ia), &gz.part(iz));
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
        if let Some((_, witness)) = nearest.filter(|p| p.0 <= eps) {
            let arms = [witness.a - a.p, witness.b - z.p].map(|r| V::splat(cross(r, p.n)));
            let f = Axis::new(arms, &a, &z);
            let vn = f.speed(&a, &z, p.n).x;
            if vn >= -1e-6 {
                // Without turning every point shares the witness's separating speed;
                // with it, separation at one witness bounds nothing else.
                return Ok((turning > 0.).then_some((time, None, advances)));
            }
            if advances < budget {
                let hit = (f.diag.x > 0. && f.diag.x.is_finite()).then_some(Hit(p.n, f, vn));
                return Ok(Some((time, hit, advances + 1)));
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
    pub work: SweepWork,
    /// Seed: a step that reads the first body in the world's delivery order.
    #[cfg(test)]
    pub delivery_seed: bool,
    flight: Vec<Flight>,
}
impl Drift {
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
                let ids = sweep.1;
                if !ids
                    .into_iter()
                    .any(|i| b[i].dynamic() && !flight[i].clamped)
                {
                    continue;
                }
                let cap = l.max_ccd_advances - flight[ids[0]].advances.max(flight[ids[1]].advances);
                if let Some((t, hit, count)) =
                    search(b, flight, sweep, d, (clock, remaining), cap, &mut self.work)?
                {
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
                                let path = bounds(&[b[x].p, ridden.p], b[x].radius);
                                let p = d.get(b[x].id.index).unwrap();
                                d.grid.query(w, path, |e| {
                                    self.discovered.extend(d.candidate(p, e.index, path))
                                });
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
                        let path = bounds(
                            &[body.p, check_vec2(body.p + body.v * remaining)?],
                            body.radius,
                        );
                        let p = d.get(body.id.index).unwrap();
                        d.grid.query(w, path, |e| {
                            self.discovered.extend(d.candidate(p, e.index, path))
                        });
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
