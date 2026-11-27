use super::*;

#[derive(Clone, Copy)]
struct Hit(V, [V; 2], f32, f32);
#[derive(Clone, Copy, Default)]
struct Flight {
    at: f32,
    advances: u32,
    clamped: bool,
    /// A body clamped against a prescribed blocker rides in that blocker's
    /// frame: its slot, and the body's centre and rotation relative to it.
    carrier: Option<(usize, V, Quat)>,
}

/// Places a carried body at its relative placement in the carrier's frame.
fn carry(body: &mut Body, carrier: &Body, (at, turn): (V, Quat)) -> Result<(), StepError> {
    body.p = carrier.p + carrier.rot.rotate(at);
    body.rot = canonical_quat((carrier.rot * turn).normalize())?;
    body.pose.rotation = body.rot;
    body.drift(0.)
}

/// A body at absolute substep time `t`, with the velocity and angular radius
/// that bound the speed from then on of the points of a collider whose core
/// reaches `turn` from the body's centre of mass.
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
        body.v = c.prescribed_linear + c.spin.cross(arm);
        body.spin = c.spin;
        body.mass.inv_mass = 0.;
        body.inertia = [0.; 6];
        let r = turn + arm.length() + vec3(c.mass.local_centre).length();
        return Ok((body, c.prescribed_linear, r));
    }
    if f.clamped {
        body.v = V::ZERO;
        body.spin = V::ZERO;
        body.mass.inv_mass = 0.;
        body.inertia = [0.; 6];
    } else if t > f.at {
        body.drift(t - f.at)?;
    }
    if body.target.is_some() {
        let r = turn + vec3(body.mass.local_centre).length();
        return Ok((body, body.prescribed_linear, r));
    }
    Ok((body, body.v, turn))
}

fn search(
    b: &[Body],
    flight: &[Flight],
    &(key, ids, _, approach): &Sweep,
    d: &Derived,
    (clock, remain, slop): (f32, f32, f32),
    budget: u32,
    scratch: &mut GeoScratch,
) -> Result<Option<(f32, Option<Hit>, u32)>, StepError> {
    let low = d.body(key.low).unwrap();
    let high = d.body(key.high).unwrap();
    #[cfg(test)]
    let unbounded = scratch.unbounded_regions_seed;
    let mut time = 0.;
    let mut tiny = false;
    let reaches = [low.body.radius, high.body.radius];
    let eps = 1e-6 * (reaches[0] + reaches[1]).max(1.);
    // How far rotation can move each collider's support: its core's reach.
    let turns = [low, high].map(|p| p.parts.turn(vec3(p.body.mass.local_centre)));
    for advances in 0..=budget {
        let (a, va, ra) = at_time(b, flight, (ids[0], turns[0]), clock + time)?;
        let (z, vz, rz) = at_time(b, flight, (ids[1], turns[1]), clock + time)?;
        let (placed_a, placed_z) = (low.parts.placed(&a), high.parts.placed(&z));
        let pa = placed_a.part(key.low_subshape as usize);
        let pz = placed_z.part(key.high_subshape as usize);
        let p = geometry::sweep_patch(&pa, &pz, (approach, slop), scratch);
        let nearest = p.nearest();
        let turning = a.spin.length() * ra + z.spin.length() * rz;
        let closing = |n: V| (-(vz - va).dot(n) + a.spin.length() * ra) + z.spin.length() * rz;
        let left = remain - time;
        // The bound on the pair's separation: one plane for convex parts; for a
        // mesh cluster the least time over each region the other shape can reach.
        // `None` is clear for the remainder, `Some(None)` uncertified.
        let mut bound: Option<Option<f32>> = None;
        #[cfg(test)]
        let visits = &mut scratch.region_visits;
        let mut certify = |n: V, sigma: f32| {
            #[cfg(test)]
            {
                *visits += 1;
            }
            let beta = closing(n);
            if beta <= 0. || sigma > beta * left + eps {
                return;
            }
            let dt = (sigma > 0. && beta > 1e-6).then(|| sigma / beta);
            bound = Some(match (bound, dt) {
                (Some(None), _) | (_, None) => None,
                (Some(Some(t)), Some(dt)) => Some(t.min(dt)),
                (None, Some(dt)) => Some(dt),
            });
        };
        let travel = ((vz - va).length() + turning) * left;
        let mesh = geometry::sweep_regions(
            &pa,
            &pz,
            (travel, approach, slop),
            #[cfg(test)]
            unbounded,
            &mut certify,
        );
        if !mesh {
            match p.lower_bound.or_else(|| nearest.map(|p| p.0)) {
                Some(sigma) => certify(p.n, sigma),
                None => return Ok(None),
            }
        }
        if let Some((_, witness)) = nearest.filter(|p| p.0 <= eps) {
            let arms = [witness.a - a.p, witness.b - z.p];
            let vn = relative(&a, &z, arms).dot(p.n);
            if vn >= -1e-6 {
                if turning > 0. {
                    // With turning, separation at one witness bounds nothing else.
                    return Ok(Some((time, None, advances)));
                }
            } else if advances < budget {
                let k = effective(&a, &z, arms, p.n, p.n);
                let hit = (k > 0. && k.is_finite()).then_some(Hit(p.n, arms, vn, k));
                return Ok(Some((time, hit, advances + 1)));
            }
        }
        let dt = match bound {
            None => return Ok(None),
            Some(None) => return Ok(Some((time, None, advances))),
            Some(Some(dt)) => dt.min(left),
        };
        if advances == budget || tiny || time + dt == time {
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
    /// Seed: a step that reads the first body in the world's delivery order.
    #[cfg(test)]
    pub delivery_seed: bool,
    pub(crate) geometry: GeoScratch,
    flight: Vec<Flight>,
}
impl Drift {
    pub fn drift(
        &mut self,
        b: &mut [Body],
        (_w, d): (&World, &Derived),
        sub: u32,
        c: PhysicsConfig,
        l: Limits,
    ) -> Result<(), StepError> {
        let h = c.dt / c.substeps as f32;
        #[cfg(test)]
        if self.delivery_seed {
            let mut first = None;
            _w.query::<&RigidBody3D>().for_each_entity(|e, _| {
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
        self.sweep(b, (_w, d), (sub, h), c, l)
    }
    /// The swept event loop, kept out of line so a step without sweeps stays small.
    #[inline(never)]
    fn sweep(
        &mut self,
        b: &mut [Body],
        (_w, d): (&World, &Derived),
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
                if let Some((t, hit, count)) = search(
                    b,
                    flight,
                    sweep,
                    d,
                    (clock, remaining, c.slop),
                    cap,
                    &mut self.geometry,
                )? {
                    if first.as_ref().is_none_or(|&(best, ..)| t < best) {
                        first = Some((t, hit, sweep, count));
                    }
                }
            }
            let Some((dt, hit, &(key, ids, restitution, _), count)) = first else {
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
                            b[x].wake = true;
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
                                let inverse = blocker.rot.inverse();
                                let relative =
                                    (inverse.rotate(b[x].p - blocker.p), inverse * b[x].rot);
                                flight[x].carrier = Some((y, relative.0, relative.1));
                                let mut end = b[y];
                                end.drift(h - flight[y].at)?;
                                let mut ridden = b[x];
                                carry(&mut ridden, &end, relative)?;
                                for id in std::iter::once(b[x].id.index)
                                    .chain(d.children(b[x].id.index).iter().copied())
                                {
                                    let p = d.get(id).unwrap();
                                    let path = bounds(&[b[x].p, ridden.p], p.body.radius);
                                    d.tree.query(path, |id| {
                                        self.discovered.extend(d.candidate(p, id, path))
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
                Some(Hit(n, f, vn, k)) => {
                    let bounce = f32::from(vn < -c.restitution_threshold) * restitution;
                    let impulse = check_finite(-(1. + bounce) * vn / k)?;
                    for (end, i) in ids.into_iter().enumerate() {
                        if flight[i].clamped {
                            continue;
                        }
                        let body = &mut b[i];
                        let j = if end == 0 { -impulse } else { impulse };
                        body.v += n * (j * body.mass.inv_mass);
                        body.spin += mul_vec(body.inertia, f[end].cross(n * j));
                        if !body.dynamic() {
                            continue;
                        }
                        for id in std::iter::once(body.id.index)
                            .chain(d.children(body.id.index).iter().copied())
                        {
                            let p = d.get(id).unwrap();
                            let path = bounds(
                                &[body.p, check_vec3(body.p + body.v * remaining)?],
                                p.body.radius,
                            );
                            d.tree
                                .query(path, |id| self.discovered.extend(d.candidate(p, id, path)));
                        }
                    }
                    self.impacts.push(Impact {
                        substep: sub,
                        toi_bits: (clock / h).to_bits(),
                        low: key.low,
                        high: key.high,
                        low_subshape: key.low_subshape,
                        high_subshape: key.high_subshape,
                        normal: array(n),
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
