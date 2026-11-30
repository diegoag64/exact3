use super::*;

/// Resolve the free flight against its moving support plane. Translation
/// tangent to the face and separation from it need no correction.
pub(super) fn carry(
    body: &mut Body,
    carrier: &Body,
    d: &Derived,
    anchor: wide::Anchor,
    t: f32,
    turn: tumble::Turn,
) -> Result<(), StepError> {
    if t > anchor.at {
        body.drift_along(t - anchor.at, turn)?;
    }
    let n = wide::rotate_unit(carrier.pose.rotation, anchor.outward);
    let shape = d.get(anchor.collider).unwrap();
    let separation = |body: &Body| {
        shape.authored_support(anchor.part as usize, body, carrier.pose.translation, n)
            - anchor.height
    };
    let constrained = separation(body) < anchor.floor;
    if constrained {
        body.pose.translation = anchor.tangent(carrier.pose, body.pose.translation, n, t);
        body.pose.translation =
            check_vec3(anchor.project(body.pose.translation, n, separation(body)))?;
    }
    body.p = body.pose.translation + body.rot.rotate(vec3(body.mass.local_centre));
    if t <= anchor.at || constrained {
        let arm = body.p - carrier.origin();
        let slide = wide::rotate_unit(carrier.pose.rotation, anchor.slide).to_vec();
        body.v = carrier.prescribed_linear + carrier.spin.cross(arm) + slide;
    }
    Ok(())
}

/// A body at absolute substep time `t`, with the velocity and angular radius
/// that bound the speed from then on of the points of a collider whose core
/// reaches `turn` from the body's centre of mass.
pub(super) fn at_time(
    d: &Derived,
    b: &[Body],
    flight: &[Flight],
    (i, turn): (usize, f32),
    t: f32,
) -> Result<(Body, V, f32), StepError> {
    let mut body = b[i];
    let f = flight[i];
    if let Some((y, anchor)) = f.carrier {
        let mut c = b[y];
        if t > flight[y].at {
            c.drift(t - flight[y].at)?;
        }
        carry(&mut body, &c, d, anchor, t, f.turn)?;
        let arm = body.p - c.origin();
        body.mass.inv_mass = 0.;
        body.inertia = [0.; 6];
        let r = turn
            + 3. * (arm.length() + (b[i].p - c.origin()).length())
            + vec3(c.mass.local_centre).length();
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

/// A finite face ceases to block when the carried material separates
/// along a direction beside its support plane.
pub(super) fn lateral_clear(
    d: &Derived,
    b: &[Body],
    flight: &[Flight],
    x: usize,
    t: f32,
    depth: f32,
) -> Result<bool, StepError> {
    let f = flight[x];
    let (y, anchor) = f.carrier.unwrap();
    let k = f.anchor.unwrap();
    let (mobile, obstacle, mp, wp) = if k.low.index == anchor.collider {
        (k.low, k.high, k.low_subshape, k.high_subshape)
    } else {
        (k.high, k.low, k.high_subshape, k.low_subshape)
    };
    let mover = &at_time(d, b, flight, (x, 0.), t)?.0;
    let root = at_time(d, b, flight, (y, 0.), t)?.0;
    let (m, o) = (d.body(mobile).unwrap(), d.body(obstacle).unwrap());
    let direct = o.body.id == root.id;
    let wall_body;
    let owner = if direct {
        &root
    } else {
        let j = b.iter().position(|body| body.id == o.body.id).unwrap();
        wall_body = at_time(d, b, flight, (j, 0.), t)?.0;
        &wall_body
    };
    if direct {
        if let Some(gap) = o.sphere_clearance(owner, m, mover, anchor.outward) {
            return Ok(gap > f64::from(depth) * 0.25);
        }
    }
    let (g, f) = (m.parts.placed(mover), o.parts.placed(owner));
    let (held, wall) = (g.part(mp as usize), f.part(wp as usize));
    let n = wide::rotate_unit(root.pose.rotation, anchor.outward).to_vec();
    let axis = wall.separating_axis(&held, n);
    if direct && axis.dot(n).abs() > 0.98 {
        return Ok(false);
    }
    let at = owner.pose.translation;
    Ok(m.support_plane(mp as usize, mover, at, axis)
        + o.support_plane(wp as usize, owner, at, -axis)
        > f64::from(depth) * 0.25)
}

/// A support plane fixed in a body frame can follow a turning face, including
/// every point tied for support at contact. The curvature encloses the whole
/// interval, including any change of the supporting feature.
pub(super) fn turning_advance(
    motion: [(Body, V, f32); 2],
    (n, rates): (V, [V; 2]),
    (times, eps, slop): (std::ops::RangeInclusive<f32>, f32, f32),
    shape: [(&Proxy, usize); 2],
    end_at: impl Fn(f32) -> Result<[Body; 2], StepError>,
    #[cfg(test)] probes: &mut u64,
) -> Result<f32, StepError> {
    let left = *times.end();
    let start = motion.map(|m| m.0);
    let [(part_a, ka), (part_b, kb)] = shape;
    #[allow(unused_mut)]
    let mut gap = |poses: [Body; 2], n: V| {
        #[cfg(test)]
        {
            *probes += 1;
        }
        let [a, b] = poses;
        wide::lower(
            part_a.support_plane(ka, &a, a.pose.translation, -n)
                + part_b.support_plane(kb, &b, a.pose.translation, n),
        )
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
    let resting = gap0 <= slop.max(eps) || start.iter().all(|body| !body.dynamic());
    let floor = if slop < 0. || slop > 0. && resting {
        -slop
    } else {
        gap0.min(0.)
    };
    #[allow(unused_mut)]
    let mut clear = |dt| -> Result<bool, StepError> {
        let end = end_at(dt)?;
        for frame in [None, Some(0), Some(1)] {
            let rate = frame.map_or(0., |i| spins[i]);
            if frame.is_some()
                && (rate == 0.
                    || part_a.parts.part(ka).is_mesh()
                    || part_b.parts.part(kb).is_mesh())
            {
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
            if a >= 0. && b >= 0. && error <= a + b + 2. * exact_game_math::sqrt(a * b) {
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
        let mut yes = (no * 0.5).max(*times.start());
        if yes >= no {
            break;
        }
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

/// A changing closest feature can exhaust its current plane before the parts
/// meet. Prove the entire proposed interval on a plane from its far end.
pub(super) fn next_plane(
    (b, flight): (&[Body], &[Flight]),
    d: &Derived,
    &(key, ids, _, approach, support): &Sweep,
    (clock, least, horizon): (f32, f32, f32),
    c: PhysicsConfig,
    normal: V,
    geo: &mut GeoScratch,
    #[cfg(test)] work: &mut u64,
) -> Result<Option<f32>, StepError> {
    if ids
        .into_iter()
        .any(|i| b[i].target.is_some() || flight[i].carrier.is_some())
    {
        return Ok(None);
    }
    let proxies = [key.low, key.high].map(|k| d.body(k).unwrap());
    let parts = [key.low_subshape as usize, key.high_subshape as usize];
    let reach = proxies.map(|p| p.core_reach);
    let rates = ids.map(|i| {
        if flight[i].clamped {
            V::ZERO
        } else {
            flight[i].turn.rate
        }
    });
    let turning = rates[0].length() * reach[0] + rates[1].length() * reach[1];
    if turning == 0. {
        return Ok(None);
    }
    let shape = [0, 1].map(|i| (proxies[i], parts[i]));
    let state = |t| -> Result<[Body; 2], StepError> { paths::pair_at(d, b, flight, ids, reach, t) };
    let start = state(clock)?;
    let motion = [0, 1].map(|i| (start[i], start[i].v, reach[i]));
    let mut depth = proxies[0]
        .parts
        .sweep_slop(c.slop)
        .min(proxies[1].parts.sweep_slop(c.slop));
    if depth < c.slop && support.responded() {
        depth = depth.min(f32::EPSILON);
    }
    if shape.iter().any(|(p, k)| p.parts.part(*k).is_mesh())
        || support == Support::Open && turning * c.dt / c.substeps as f32 > depth
    {
        depth = 0.;
    }
    for end in [horizon, least] {
        let Ok(last) = state(end) else { continue };
        let (a, z) = (
            proxies[0].parts.placed(&last[0]),
            proxies[1].parts.placed(&last[1]),
        );
        let (lo, hi) = (a.part(parts[0]), z.part(parts[1]));
        geo.side = approach_side([&lo, &hi], proxies, key);
        let future = geometry::sweep_patch(&lo, &hi, (approach, c.slop), geo).n;
        let dt = end - clock;
        for n in [normal, future] {
            if n == V::ZERO {
                continue;
            }
            let error = (0..2)
                .map(|i| {
                    paths::drift_error(start[i], start[i].v, rates[i].length(), reach[i], n, c.dt)
                })
                .sum::<f32>();
            if turning_advance(
                motion,
                (n, rates),
                (dt..=dt, 0., depth.min(c.slop - error)),
                shape,
                |_| Ok(last),
                #[cfg(test)]
                work,
            )? >= dt
            {
                return Ok(Some(end));
            }
        }
    }
    Ok(None)
}
