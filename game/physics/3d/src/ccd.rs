use super::*;
use exact_game_spatial::Aabb;
#[path = "../../core/src/tier_sweep_paths.rs"]
mod paths;
pub(crate) use paths::Support;

fn displacement(body: &Body, h: f32) -> Option<(Vec3, f32)> {
    let v = body.v * h;
    check_vec3(body.p + v).ok()?;
    Some((v, tumble::speed_bound(body) * h))
}
fn query_path(_: &World, d: &Derived, path: Aabb, hit: impl FnMut(u32)) {
    d.tree.query(path, hit);
}

#[derive(Clone, Copy)]
struct Hit(V, [V; 2], f32, f32);
#[derive(Clone, Copy, Default)]
struct Flight {
    at: f32,
    turn: tumble::Turn,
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
        body.drift_along(t - f.at, f.turn)?;
    }
    if body.target.is_some() {
        let r = turn + vec3(body.mass.local_centre).length();
        return Ok((body, body.prescribed_linear, r));
    }
    Ok((body, body.v, turn))
}

/// A support plane fixed in a body frame can follow a turning face, including
/// every point tied for support at contact. The curvature encloses the whole
/// interval, including any change of the supporting feature.
fn turning_advance(
    motion: [(Body, V, f32); 2],
    (n, rates): (V, [V; 2]),
    (left, eps, slop): (f32, f32, f32),
    shape: [(&Geometry, usize); 2],
    end_at: impl Fn(f32) -> Result<[Body; 2], StepError>,
    #[cfg(test)] probes: &mut u64,
) -> Result<f32, StepError> {
    let start = motion.map(|m| m.0);
    let [(part_a, ka), (part_b, kb)] = shape;
    #[allow(unused_mut)]
    let mut gap = |poses: [Body; 2], n: V| {
        #[cfg(test)]
        {
            *probes += 1;
        }
        let [a, b] = poses;
        let ga = part_a.placed(&a);
        let gb = part_b.placed(&b);
        ga.part(ka).lowest(-n, a.p) + gb.part(kb).lowest(n, a.p)
    };
    let gap0 = gap(start, n);
    if !gap0.is_finite() || gap0 < -slop.max(eps) {
        return Ok(0.);
    }
    let pivot = |b: Body| if b.target.is_some() { b.origin() } else { b.p };
    let distance = (pivot(start[1]) - pivot(start[0])).length();
    let speed = (motion[1].1 - motion[0].1).length();
    let spins = rates.map(|r| r.length());
    // A pair touching to within the slop is held above that floor, as the
    // support-plane advance holds it.
    let floor = if slop > 0. && gap0 <= eps {
        -slop
    } else {
        gap0.min(0.)
    };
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
            let normal = frame.map_or(n, |i| end[i].rot.rotate(start[i].rot.inverse().rotate(n)));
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
    &(key, ids, restitution, approach, support): &Sweep,
    d: &Derived,
    (clock, remain, config): (f32, f32, PhysicsConfig),
    budget: u32,
    scratch: &mut GeoScratch,
    #[cfg(test)] fault: crate::support_tests::SupportFault,
    #[cfg(test)] (work, repeat_distance): (&mut u64, bool),
) -> Result<Option<(f32, Option<Hit>, u32)>, StepError> {
    let slop = config.slop;
    let low = d.body(key.low).unwrap();
    let high = d.body(key.high).unwrap();
    #[cfg(test)]
    {
        *work += 1;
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
    let reaches = [low.body.radius, high.body.radius];
    let eps = 1e-6 * (reaches[0] + reaches[1]).max(1.);
    // How far rotation can move each collider's support: its core's reach. A
    // core that does not turn still turns in the other body's frame.
    let turns = [0, 1].map(|end| {
        let p = [low, high][end];

        p.parts.turn(vec3(p.body.mass.local_centre))
    });
    for advances in 0..=budget {
        let (a, va, ra) = at_time(b, flight, (ids[0], turns[0]), clock + time)?;
        let (z, vz, rz) = at_time(b, flight, (ids[1], turns[1]), clock + time)?;
        let (placed_a, placed_z) = (low.parts.placed(&a), high.parts.placed(&z));
        let pa = placed_a.part(key.low_subshape as usize);
        let pz = placed_z.part(key.high_subshape as usize);
        // Against a mesh the length tolerance is the scale of the coordinates
        // a gap is taken from: the other body's reach and its distance from
        // the mesh's origin, not the whole mesh's extent.
        let apart = (z.p - a.p).length();
        let eps = match (pa.is_mesh(), pz.is_mesh()) {
            (true, false) => 1e-6 * (apart + 2. * reaches[1]).max(1.),
            (false, true) => 1e-6 * (apart + 2. * reaches[0]).max(1.),
            _ => eps,
        };
        let mut distance = || geometry::sweep_patch(&pa, &pz, (approach, slop), scratch);
        #[cfg(test)]
        {
            *work += 1;
            if repeat_distance {
                for _ in 0..512 {
                    std::hint::black_box(distance());
                    *work += 1;
                }
            }
        }
        let p = distance();
        let nearest = p.nearest();
        // The trajectory rate bounds the swept arc. The velocity derived
        // from momentum at the sample supplies the mechanical response.
        let rates = [(ids[0], a), (ids[1], z)].map(|(i, body)| {
            if flight[i].clamped {
                body.spin
            } else {
                flight[i].turn.rate
            }
        });
        let turning = rates[0].length() * ra + rates[1].length() * rz;
        // Angular travel beyond the resting band requires a geometric
        // certificate until a contact row or an impact supplies support.
        // Mesh regions bound travel against each front face, including
        // the next facet of a supported body crossing a crease.
        let face = pa.is_mesh() || pz.is_mesh();
        let allowance =
            if !face && !supported && turning * (config.dt / config.substeps as f32) > allowance {
                0.
            } else {
                allowance
            };
        // The arc rate times reach bounds each core point's rotational speed (LLP 1188 D4).
        // Using only the rate across n requires a support plane over both shapes.
        #[cfg(test)]
        let reduced = scratch.reduced_spin_candidate;
        let across = |spin: V, _n: V, _region: bool| {
            #[cfg(test)]
            if reduced && !_region {
                return spin.cross(_n).length();
            }
            spin.length()
        };
        let closing = |n: V, region: bool| {
            (-(vz - va).dot(n) + across(rates[0], n, region) * ra)
                + across(rates[1], n, region) * rz
        };
        let left = remain - time;
        // The bound on the pair's separation: one plane for convex parts; for a
        // mesh cluster the least time over each region the other shape can reach.
        // `None` is clear for the remainder, `Some(None)` uncertified.
        // The time an axis grants: `INFINITY` for the remainder, a distance
        // advance, or `None`. A pair apart along `n` by more than `eps` is
        // clear while it cannot close that gap. A pair touching to within the
        // slop (the depth a resting contact holds), convex or a mesh region,
        // is clear while it cannot pass that floor: a body sliding on another
        // keeps its motion, and no body ends a remainder deeper than a
        // resting contact. A mesh region that can pass it advances to it; a
        // convex pair that can is met at contact.
        let mut contacts = paths::ClosingFace::new();
        for pt in &p.points[..p.count] {
            let gap = (pt.b - pt.a).dot(p.n);
            if gap <= eps + face_depth {
                let arms = [pt.a - a.p, pt.b - z.p];
                let speed = relative(&a, &z, arms).dot(p.n);
                contacts.add(speed, arms, gap <= eps, thin);
            }
        }
        let witness = contacts.witness(speed_tolerance);
        // The penetration allowance is for resting motion. A closing
        // point on a moving pair is an impact at the geometric surface.
        let moving =
            (vz - va).length() + a.spin.length() * reaches[0] + z.spin.length() * reaches[1]
                > config.linear_sleep_speed;
        let owes_impact = |vn: f32| paths::owes_impact(vn, moving, restitution, config);
        let contact = witness.is_some_and(|(vn, _)| owes_impact(vn));
        let mut bound: Option<Option<f32>> = (contact && advances < budget).then_some(None);
        let grant = |n: V, sigma: f32, eps: f32, region: bool| {
            let beta = closing(n, region);
            // A convex contact normal bounds separation even in overlap.
            // Mesh candidate axes also include planes behind the triangle.
            if !region && beta <= 0. {
                return Some(f32::INFINITY);
            }
            let floor = if sigma <= eps {
                // A pair overlapping deeper than the slop has no plane.
                if sigma < -allowance - eps {
                    return None;
                }
                -allowance
            } else {
                0.
            };
            if beta <= 0.
                || sigma - floor > beta * left + eps
                || floor < 0. && allowance < slop && sigma - floor + eps >= beta * left
            {
                Some(f32::INFINITY)
            } else if floor < 0. && region {
                Some((sigma - floor - eps).max(0.) / beta)
            } else {
                (sigma > 0. && beta > 1e-6).then(|| sigma / beta)
            }
        };
        #[cfg(test)]
        let mut visits = 0;
        let mut region_hit: Option<(f32, V, [V; 2])> = None;
        let mut region_face = paths::ClosingFace::new();
        let mut face_normal = None;
        let mut coplanar = true;
        let mut certify = |n: V, sigma: f32, eps: f32, region: bool, witness: Option<Witness>| {
            #[cfg(test)]
            {
                visits += 1;
            }
            if let Some(p) = witness {
                let arms = [p.a - a.p, p.b - z.p];
                let vn = relative(&a, &z, arms).dot(n);
                if thin {
                    coplanar &= *face_normal.get_or_insert(n) == n;
                    region_face.add(vn, arms, sigma <= eps, true);
                }
                if vn < -1e-6 && region_hit.is_none_or(|old| vn < old.0) {
                    region_hit = Some((vn, n, arms));
                    if owes_impact(vn) && advances < budget {
                        bound = Some(None);
                    }
                }
            }
            let dt = match grant(n, sigma, eps, region) {
                Some(t) if t == f32::INFINITY => return,
                Some(t) => (t > 0.).then_some(t),
                None => None,
            };
            bound = Some(match (bound, dt) {
                (Some(None), _) | (_, None) => None,
                (Some(Some(t)), Some(dt)) => Some(t.min(dt)),
                (None, Some(dt)) => Some(dt),
            });
        };
        let travel = ((vz - va).length() + turning) * left;
        // A region's axes rank by the time each grants; one granting none
        // ranks below every other.
        let rank =
            |n: V, sigma: f32, eps: f32| grant(n, sigma, eps, true).unwrap_or(f32::NEG_INFINITY);
        let mesh = geometry::sweep_regions(
            &pa,
            &pz,
            (travel, approach, slop),
            nearest
                .is_none_or(|p| p.0 > eps)
                .then_some((eps, face_depth)),
            scratch,
            rank,
            |n, sigma, eps, w| certify(n, sigma, eps, true, w),
        );
        if !mesh {
            let mut sigma = p.lower_bound.or_else(|| nearest.map(|p| p.0));
            #[cfg(test)]
            let cap = !scratch.clipped_gap_seed;
            #[cfg(not(test))]
            let cap = true;
            let clipped = pa.is_hull() || pz.is_hull() || !(pa.is_sphere() || pz.is_sphere());
            if cap && clipped {
                // A clipped witness (a box's, a capsule's or a hull's feature
                // clipped to the other's face) can miss a corner nearer along
                // `n`, such as one past a platform's edge, so the gap is at
                // most the one between the planes through both supports, to
                // within the binary32 rounding of those supports along `n`.
                // That tolerance scales with the supports' extent along `n`
                // alone, never more than `eps`: an extent across `n`, such as
                // a long platform's, would grant clearance the advance then
                // spends. A sphere's gap to a box, a capsule or a sphere is
                // the distance between closest points, whose plane already
                // separates the whole shapes.
                let (low, high) = (pa.lowest(-p.n, a.p), pz.lowest(p.n, a.p));
                let along = 1e-6 * (low.abs() + high.abs()).max(1.);
                #[cfg(test)]
                let along = if scratch.cap_tolerance_seed {
                    eps
                } else {
                    along
                };
                let plane = low + high + along.min(eps);
                sigma = sigma.map(|gap| gap.min(plane));
            }
            match sigma {
                Some(sigma) => certify(p.n, sigma, eps, false, None),
                None => return Ok(None),
            }
        }
        #[cfg(test)]
        {
            scratch.region_visits += visits;
            *work += visits;
        }
        // The relaxed floor may absorb a resting point, but a closing
        // point of a moving pair calls for a velocity change at contact.
        if bound.is_none() && !moving {
            return Ok(None);
        }
        if thin && coplanar {
            if let Some((n, (vn, arms))) = face_normal.zip(region_face.witness(speed_tolerance)) {
                if vn < -1e-6 {
                    region_hit = Some((vn, n, arms));
                }
            }
        }
        if let Some((vn, n, arms)) = region_hit.filter(|_| bound.is_some() && advances < budget) {
            let k = effective(&a, &z, arms, n, n);
            let hit = (k > 0. && k.is_finite()).then_some(Hit(n, arms, vn, k));
            return Ok(Some((time, hit, advances + 1)));
        }
        if let Some((vn, contact)) = witness {
            if bound.is_some() && vn < -1e-6 && advances < budget {
                let k = effective(&a, &z, contact, p.n, p.n);
                let hit = (k > 0. && k.is_finite()).then_some(Hit(p.n, contact, vn, k));
                return Ok(Some((time, hit, advances + 1)));
            }
            if vn >= -1e-6 && turning > 0. {
                #[cfg(test)]
                if scratch.hold_turning_seed {
                    return Ok(Some((time, None, advances)));
                }
                follows_touch = true;
            }
        }
        let slow_angular = turning > (vz - va).dot(p.n).abs() && nearest.is_some();
        // A mesh cluster's plane is its support along its own normal, so a
        // turning body follows a touched cluster as it follows a convex part.
        if (follows_touch || slow_angular)
            && advances < budget
            && !ids.into_iter().any(|i| flight[i].carrier.is_some())
        {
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
                (p.n, rates),
                (left, eps, allowance),
                [
                    (&low.parts, key.low_subshape as usize),
                    (&high.parts, key.high_subshape as usize),
                ],
                end_at,
                #[cfg(test)]
                work,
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
    /// Seed: a step that reads the first body in the world's delivery order.
    #[cfg(test)]
    pub delivery_seed: bool,
    /// Seed an uninterrupted drift with the starting world spin.
    #[cfg(test)]
    pub constant_spin_seed: bool,
    pub(crate) geometry: GeoScratch,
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
            + self.geometry.held_bytes()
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
            w.query::<&RigidBody3D>().for_each_entity(|e, _| {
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
                #[cfg(test)]
                if self.constant_spin_seed {
                    body.drift_along(h, tumble::Turn::straight(body.spin))?;
                    continue;
                }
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
        flight.extend(b.iter().map(|body| Flight {
            turn: tumble::Turn::new(body, h),
            ..Default::default()
        }));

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
                    &mut self.geometry,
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
                        b[i].drift_along(clock - state.at, state.turn)?;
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
                            // A supported body can exhaust the resting band at
                            // quiet speed. The ordinary island speed tests still
                            // keep a moving body awake.
                            b[x].wake |= sweep.4.unstruck();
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
                Some(Hit(n, f, vn, k)) => {
                    let struck = paths::strikes(sweep.4, vn, c);
                    #[cfg(test)]
                    let struck =
                        struck || self.fault == crate::support_tests::SupportFault::EveryResponse;
                    sweep.4.respond(struck);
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
                    let normal = n * impulse;
                    x.v -= normal * x.mass.inv_mass;
                    x.spin -= mul_vec(x.inertia, f[0].cross(normal));
                    y.v += normal * y.mass.inv_mass;
                    y.spin += mul_vec(y.inertia, f[1].cross(normal));
                    let mut push = normal;
                    if slow {
                        let friction = |key| d.body(key).unwrap().material.friction;
                        let bound =
                            combine_friction(friction(key.low), friction(key.high)) * impulse;
                        if bound > 0. {
                            let (t, u) = tangent_basis_3d(n);
                            let rel = relative(&x, &y, f);
                            let (jt, ju) = solve_2x2_friction(
                                effective(&x, &y, f, t, t),
                                effective(&x, &y, f, t, u),
                                effective(&x, &y, f, u, u),
                                -rel.dot(t),
                                -rel.dot(u),
                            );
                            let [jt, ju] = disk([jt, ju], bound);
                            push += t * jt + u * ju;
                        }
                    }
                    let push = check_vec3(push)?;
                    for (end, i) in ids.into_iter().enumerate() {
                        if flight[i].clamped {
                            continue;
                        }
                        let body = &mut b[i];
                        let j = if end == 0 { -push } else { push };
                        body.v += j * body.mass.inv_mass;
                        body.spin += mul_vec(body.inertia, f[end].cross(j));
                        if body.dynamic() {
                            flight[i].turn = tumble::Turn::new(body, remaining);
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
                        normal: array(n),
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
                body.drift_along(h - state.at, state.turn)?;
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
    let sweep: Sweep = (boundary::key(key, 0, 0), ids, 0., V::ZERO, Support::Open);
    let flight = bodies.map(|b| Flight {
        turn: tumble::Turn::new(&b, remain),
        ..Default::default()
    });
    let mut scratch = GeoScratch::default();
    let found = search(
        (&bodies, &flight),
        &sweep,
        d,
        (0., remain, PhysicsConfig::default()),
        Limits::default().max_ccd_advances,
        &mut scratch,
        Default::default(),
        (&mut 0, false),
    )?;
    Ok(found.map(|f| (f.0, f.1.is_some())))
}
