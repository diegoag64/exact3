use super::*;

/// Begin a schema-authorized cold rebuild at the current accepted boundary.
pub fn begin_cold_rebuild(w: &mut World) {
    let mut upper = EntityKey::default();
    w.query::<&exact_game_collide::Collider>()
        .for_each_entity(|e, _| upper = upper.max(EntityKey::from_entity(e)));
    start_observation_rebuild(w, upper);
    w.insert_resource(ManifoldMetas2D::default());
    w.insert_resource(ManifoldImpulses2D::default());
    let mut joints = Vec::new();
    w.query::<&JointImpulse2D>()
        .for_each_entity(|e, _| joints.push(e));
    for e in joints {
        set(w, e, JointImpulse2D::default());
    }
    w.capability_mut::<Physics2D>().invalidate();
}
pub fn rebuilt_equals(w: &World) -> bool {
    let key = w.capability::<Physics2D>().key;
    let compare = |mut d: Derived| {
        d.refresh(w, &key, &mut Vec::new()).ok()?;
        let mut result = Vec::new();
        for i in d.ids().collect::<Vec<_>>() {
            d.update_bound(w, i, false).ok()?;
        }
        for id in d.ids() {
            d.neighbors(id, |j| j > id, &mut result);
        }
        sort_unique(&mut result);
        Some(result)
    };
    compare(w.capability::<Physics2D>().state.0.clone())
        .zip(compare(Derived::default()))
        .is_some_and(|(a, b)| a == b)
}
#[derive(Default)]
pub(crate) struct Buffers {
    #[cfg(test)]
    pub(super) cold_visits: usize,
    /// Seed: walk every candidate of a cold rebuild but keep only the first.
    #[cfg(test)]
    pub(super) cold_walk_seed: bool,
    frontier: Vec<u32>,
    newly: Vec<u32>,
    required: Vec<u32>,
    tested: Vec<Pair>,
    incident: Vec<Pair>,
    extra: Vec<Pair>,
    awake: Vec<u32>,
    visiting: Vec<u32>,
    slot: Vec<usize>,
    joints: Vec<usize>,
    epoch: u32,
    retry_since: Option<Revision>,
}
impl Buffers {
    /// Sizes the stamp and slot buffers for `n` slots, as a step does; returns
    /// how many entries it initialised.
    fn reserve(&mut self, n: usize) -> usize {
        let grown = n.saturating_sub(self.awake.len()) * 3;
        self.awake.resize(n, 0);
        self.visiting.resize(n, 0);
        self.slot.resize(n, 0);
        grown
    }
    pub fn invalidate(&mut self) {
        self.epoch = 0;
        self.awake.fill(0);
        self.visiting.fill(0);
        self.slot.fill(0);
        self.retry_since = None;
    }
}
/// The portable scratch charge of one scheduled sweep.
const SWEEP_STRIDE: u64 = 64;
pub fn step(w: &mut World) -> Result<StepReport, StepError> {
    check_subnormals()?;
    if !w.capability::<Physics2D>().initialised && !Physics2D::initialised(w) {
        return Err(StepError::Invalid("physics resources not set"));
    }
    let mut state = std::mem::take(&mut w.capability_mut::<Physics2D>().state);
    let prior = state.0.since.or(state.1.retry_since);
    #[cfg(test)]
    {
        state.1.cold_visits = 0;
    }
    state.1.extra.clear();
    let result = loop {
        if let Some(result) = attempt(w, &mut state).transpose() {
            break result;
        }
    };
    let counted = state.2.gather_work.take();
    let result = result.map(|mut report| {
        report.work.active_gathers = counted.active_gathers;
        report.work.stamped_slots = counted.stamped_slots;
        report.work.joint_visits = counted.joint_visits;
        report
    });
    let d = &mut state.0;
    if result.is_ok() {
        d.saved_pairs = Some(SavedPairs::capture(w, &w.resource::<ManifoldMetas2D>().0));
        d.since = Some(engine::marks(w, &w.capability::<Physics2D>().key).revision());
        d.retry.clear();
        d.retry_targets.clear();
    } else {
        *d = Derived {
            retry: std::mem::take(&mut d.retry),
            retry_targets: std::mem::take(&mut d.retry_targets),
            known: std::mem::take(&mut d.known),
            ..Derived::default()
        };
        state.1.invalidate();
        state.1.retry_since = prior;
    }
    let cap = w.capability_mut::<Physics2D>();
    if let Ok(report) = result {
        cap.last = report;
    }
    cap.state = state;
    result
}
/// The settings the step admits before it reads a row.
fn admit(w: &World) -> Result<(), StepError> {
    w.resource::<PhysicsConfig>()
        .validate(&w.resource::<Limits>())?;
    check_vec2(vec2(w.resource::<Gravity2D>().acceleration))?;
    Ok(())
}
impl Tier for Physics2D {
    const NAME: &'static str = "physics-2d";
    fn initialised(w: &World) -> bool {
        initialised::<Gravity2D, ManifoldMetas2D, ManifoldImpulses2D>(w)
    }
    /// Admits the settings, then rebuilds the derived indices at once, as a
    /// refused step's retry does, and takes the carried edits as made since
    /// this boundary. Settings or rows the step refuses leave the rebuild to
    /// the step, as a refusal does.
    fn reopen(&mut self, w: &World, carried: Owed) {
        let (d, b, _) = &mut self.state;
        let mut ids = Vec::new();
        let rebuilt = admit(w).and_then(|()| d.refresh(w, &self.key, &mut ids));
        let rebuilt =
            rebuilt.and_then(|()| ids.iter().try_for_each(|&i| d.update_bound(w, i, false)));
        let revision = engine::marks(w, &self.key).revision();
        if rebuilt.is_err() {
            *d = Derived::default();
            b.retry_since = Some(revision);
        } else {
            d.since = Some(revision);
        }
        d.known = w.query::<&Joint2D>().iter().map(|(e, j)| (e, *j)).collect();
        d.retry = carried.edited;
        d.retry_targets = carried.targeted;
        b.reserve(d.slots.len().max(d.adjacent.len()));
    }
    fn owe(&mut self, w: &World, owed: &mut Owed) {
        let (d, b, _) = &mut self.state;
        let since = d.since.or(b.retry_since);
        let accepted = || w.resource::<SolverDiagnostics>().accepted_settings;
        owed.fresh = since.is_none() && accepted().is_some();
        let (edited, targeted) = (&mut owed.edited, &mut owed.targeted);
        edited.clear();
        targeted.clear();
        // Nothing carried and nothing marked since the accepted step owes
        // nothing, as `edited` would find.
        let slots = w.resource::<Limits>().max_entity_slots as usize;
        let idle = d.retry.is_empty() && d.retry_targets.is_empty() && d.adjacent.len() <= slots;
        if idle && since == Some(engine::marks(w, &self.key).revision()) {
            return;
        }
        if since.is_some() {
            if let Some(now) = d.edited(w, &self.key, since, edited, targeted) {
                d.known = now;
            }
            d.retry.clone_from(edited);
            d.retry_targets.clone_from(targeted);
        }
    }
}
fn attempt(
    w: &mut World,
    (d, b, scratch): &mut Workspace,
) -> Result<Option<StepReport>, StepError> {
    let engine_key = w.capability::<Physics2D>().key;
    admit(w)?;
    let c = *w.resource::<PhysicsConfig>();
    let l = *w.resource::<Limits>();
    let g = vec2(w.resource::<Gravity2D>().acceleration);
    let h = c.dt / c.substeps as f32;
    let cold = *w.resource::<RebuildState>();
    let previous = w.resource::<SolverDiagnostics>().accepted_settings;
    let settings = AcceptedSettings {
        config: c,
        gravity: [g.x, g.y, 0.],
    };
    let wake = previous.is_some_and(|p| p != settings);
    let clear_seeds =
        previous.is_some_and(|p| p.config.dt != c.dt || p.config.substeps != c.substeps);
    if let Some(since) = b.retry_since.take() {
        // Rebuild the index, then replay edits since the last accepted revision.
        d.refresh(w, &engine_key, &mut b.frontier)?;
        for &i in &b.frontier {
            d.update_bound(w, i, false)?;
        }
        d.since = Some(since);
    }
    let fresh = d.since.is_none();
    d.refresh(w, &engine_key, &mut b.frontier)?;
    if wake {
        for p in d.slots.iter_mut().flatten() {
            p.body.wake = true;
            b.frontier.push(p.body.id.index);
        }
        sort_unique(&mut b.frontier);
    }
    capacity("bodies", d.bodies as u64, l.max_bodies)?;
    capacity("colliders", d.colliders as u64, l.max_colliders)?;
    capacity("joints", d.joints.len() as u64, l.max_joints)?;
    b.epoch = b.epoch.wrapping_add(1);
    if b.epoch == 0 {
        b.invalidate();
        b.epoch = 1;
    }
    let stamped = b.reserve(d.slots.len().max(d.adjacent.len()));
    scratch
        .gather_work
        .bump(|work| work.stamped_slots += stamped as u64);
    b.tested.clear();
    b.required.clone_from(&d.movers);
    if !fresh || wake {
        b.required.extend_from_slice(&b.frontier);
    }
    if fresh && d.shape_changed {
        w.query::<&ShapeRef>().for_each_entity(|e, _| {
            if let Some(p) = d.get(e.index) {
                b.required.push(p.body.id.index);
            }
        });
    }
    for &i in &b.required {
        let held = d.get(i).is_some_and(|p| {
            !p.body.wake
                && (p.body.target.is_some() && !p.body.moving_prescription() || d.held(&p.body))
        });
        if !held {
            b.awake[i as usize] = b.epoch;
        }
    }
    b.frontier.extend_from_slice(&d.movers);
    scratch.clear();
    if cold.pending != 0 {
        // Visits are counted where the cold candidates are enumerated.
        #[cfg(test)]
        let ids: Vec<u32> = {
            let all: Vec<u32> = d.ids().collect();
            b.cold_visits += all.len();
            all.into_iter()
                .take(if b.cold_walk_seed { 1 } else { usize::MAX })
                .collect()
        };
        #[cfg(not(test))]
        let ids = d.ids();
        b.frontier.extend(ids);
    }
    let epoch = b.epoch;
    let marked = |stamps: &[u32], id: u32| stamps.get(id as usize) == Some(&epoch);
    while !b.frontier.is_empty() {
        sort_unique(&mut b.frontier);
        for &id in b.frontier.iter() {
            b.visiting[id as usize] = b.epoch;
            d.update_bound(w, id, marked(&b.awake, id))?;
        }
        let first = b.tested.len();
        b.newly.clear();
        for &id in b.frontier.iter() {
            b.incident.clear();
            let include = |j: u32| j > id || !marked(&b.visiting, j);
            d.neighbors(id, include, &mut b.incident);
            let active = marked(&b.awake, id);
            for &k in d.incident(id) {
                if k.low_subshape == u32::MAX - 1 {
                    if active {
                        b.newly.extend([k.low.index, k.high.index]);
                    }
                } else {
                    let owner = id == k.low.index || !marked(&b.awake, k.low.index);
                    if active && owner && k.low_subshape != u32::MAX {
                        scratch.previous.push(k);
                    }
                    if id == k.low.index || include(k.low.index) {
                        b.incident.push(pair(k));
                    }
                }
            }
            sort_unique(&mut b.incident);
            b.tested.extend_from_slice(&b.incident);
        }
        b.tested.extend_from_slice(&b.extra);
        for id in b.frontier.drain(..) {
            b.visiting[id as usize] = 0;
        }
        for &p in &b.tested[first..] {
            let (a, z) = (p.low.index, p.high.index);
            if marked(&b.awake, a) == marked(&b.awake, z) {
                continue;
            }
            let other = if marked(&b.awake, a) { z } else { a };
            let sensor = |i| d.get(i).and_then(|p| p.collider).is_some_and(|c| c.sensor);
            if !(sensor(a) || sensor(z)) {
                b.newly.push(other);
            }
        }
        for &j in b.newly.iter() {
            if let Some(p) = d.get(j).filter(|_| !marked(&b.awake, j)) {
                b.required.push(j);
                if p.body.dynamic() {
                    b.awake[j as usize] = b.epoch;
                    b.frontier.push(j);
                }
            }
        }
    }
    sort_unique(&mut b.tested);
    capacity("active pairs", b.tested.len() as u64, l.max_active_pairs)?;

    sort_unique(&mut b.required);
    for &i in b.required.iter() {
        if let Some(p) = d.get(i) {
            b.slot[i as usize] = scratch.bodies.len();
            scratch.gather(&p.body);
        }
    }
    let slot = |i: u32| b.slot[i as usize];
    // Every scheduled sweep is charged against the scratch limit before it is
    // appended, on top of the pairs and bodies already admitted.
    let admitted = l.scratch_bytes(0, b.tested.len() as u64, 128)?;
    let admitted = l.scratch_bytes(admitted, scratch.bodies.len() as u64, 256)?;
    let mut next = None;
    let mut quota = l.rebuild_keys_per_tick;
    let soft = SoftCoeffs::compute(h, c.contact_hertz, c.contact_damping_ratio);
    let metas = w.resource::<ManifoldMetas2D>();
    let impulses = w.resource::<ManifoldImpulses2D>();
    let mut meta_at = metas.0.sorted_reader();
    let mut impulse_at = impulses.0.sorted_reader();
    for &pair in b.tested.iter() {
        let active = marked(&b.awake, pair.low.index) || marked(&b.awake, pair.high.index);
        let mut touch = false;
        let swept_candidate = b.extra.contains(&pair);
        let ends = d.body(pair.low).zip(d.body(pair.high));
        let Some((a, b)) =
            ends.filter(|(a, b)| a.allows(b) && (a.bound.intersects(&b.bound) || swept_candidate))
        else {
            scratch.observations.push((pair, false));
            continue;
        };
        let mechanical = [a, b].iter().all(|p| p.collider.is_some_and(|c| !c.sensor))
            && (a.body.dynamic() || b.body.dynamic());
        for i in 0..a.placed.len() {
            for j in 0..b.placed.len() {
                let k = boundary::key(pair, i as u32, j as u32);
                if cold.pending != 0 && k >= cold.cursor && k.high <= cold.upper_key {
                    if quota == 0 {
                        next.get_or_insert(k);
                        if !active {
                            continue;
                        }
                    } else {
                        quota -= 1;
                    }
                }
                let swept = a.body.rigid.ccd_mode == 1 || b.body.rigid.ccd_mode == 1;
                let restitution =
                    || combine_restitution(a.material.restitution, b.material.restitution);
                let ids = || [pair.low, pair.high].map(|k| slot(k.index));
                if swept && active && mechanical {
                    l.scratch_bytes(admitted, scratch.ccd.sweeps.len() as u64 + 1, SWEEP_STRIDE)?;
                    scratch.ccd.sweeps.push((k, ids(), restitution()));
                }
                let old = meta_at(&k);
                let p = patch(
                    &a.placed.part(i),
                    &b.placed.part(j),
                    old.map_or(V::ZERO, |(m, _)| vec2(m.normal)),
                );
                let gap = p.nearest().map_or(f32::INFINITY, |p| p.0);
                touch |= gap <= 0.;
                if p.count == 0
                    || !mechanical
                    || (!active && (cold.pending == 0 || gap > 0. || old.is_some()))
                {
                    continue;
                }
                let ids = ids();
                let mu = check_finite(combine_friction(a.material.friction, b.material.friction))?;
                if swept && gap > 0. {
                    continue;
                }
                let mid = (a.body.p + b.body.p) * 0.5;
                let bucket = gravity_bucket(space(mid), space(g), 4.)?;
                let meta = ManifoldMeta2D {
                    features: p.points.map(|pt| pt.feature),
                    normal: array(p.n),
                    count: p.count as u8,
                    ..Default::default()
                };
                let prior = impulse_at(&k);
                let seed = old.zip(prior).filter(|_| !clear_seeds);
                let mut r = Row {
                    ids,
                    key: k,
                    bucket,
                    locator: scratch.maps.len(),
                    n: p.n,
                    mu,
                    restitution: restitution(),
                    coeff: Some(soft),
                    swept,
                    count: p.count,
                    ..Default::default()
                };
                let mut jn = [0.; 2];
                let mut jt = [0.; 2];
                for (i, pt) in p.points[..p.count].iter().enumerate() {
                    r.anchors[0][i] = unrotate(a.body.rot, pt.a - a.body.p);
                    r.anchors[1][i] = unrotate(b.body.rot, pt.b - b.body.p);
                    if let Some(((m, _), (v, _))) = seed {
                        let features = &m.features[..usize::from(m.count).min(2)];
                        if let Some(j) = features.iter().position(|f| *f == pt.feature) {
                            let old = vec2(m.normal);
                            let impulse = check_vec2(old * v.jn[j] + tangent_2d(old) * v.jt[j])?;
                            jn[i] = impulse.dot(p.n).max(0.);
                            let limit = mu * jn[i];
                            jt[i] = clamp_ordered(impulse.dot(tangent_2d(p.n)), -limit, limit);
                        }
                    }
                }
                if active {
                    r.j = vec2(jn);
                    r.t = vec2(jt);
                    scratch.rows.push(r);
                }
                scratch.inserted += u64::from(old.is_none());
                let hint = old.map_or(u32::MAX, |p| p.1);
                let changed = (old.map(|p| p.0) != Some(meta)).then_some(meta);
                scratch
                    .maps
                    .push((k, changed, ManifoldImpulse2D::default(), prior, hint));
            }
        }
        if active || cold.pending == 0 || next.is_none() || touch {
            scratch.observations.push((pair, touch));
        }
    }
    // A fresh rebuild or new settings read every joint; otherwise those incident
    // to a stamped body, which every edited joint and removed endpoint is.
    b.joints.clear();
    if fresh || wake {
        b.joints.extend(0..d.joints.len());
    } else {
        for &i in b.required.iter().filter(|&&i| marked(&b.awake, i)) {
            for k in d.incident(i).filter(|k| k.low_subshape == u32::MAX - 1) {
                let at = d
                    .joints
                    .binary_search_by_key(&k.high_subshape, |(e, _)| e.index);
                b.joints.extend(at.ok());
            }
        }
        sort_unique(&mut b.joints);
    }
    let visits = b.joints.len() as u64;
    scratch.gather_work.bump(|work| work.joint_visits += visits);
    for &at in &b.joints {
        let (e, j) = d.joints[at];
        let [a, z] = j.endpoints;
        let pair = Pair::new(a, z)?;
        if !j.endpoints.into_iter().all(|k| d.body(k).is_some()) {
            scratch.deleted.push((e, key(pair, u32::MAX - 1, e.index)));
            continue;
        }
        if !(0.0..=0.25 / h).contains(&j.hertz)
            || check_finite(j.rest_length)? < 0.
            || check_finite(j.damping_ratio)? < 0.
        {
            return Err(StepError::Invalid("joint"));
        }
        for v in j.anchors {
            check_vec2(vec2(v))?;
        }
        if !j.endpoints.iter().any(|k| marked(&b.awake, k.index)) {
            continue;
        }
        let ids = j.endpoints.map(|k| slot(k.index));
        let seed = if clear_seeds {
            0.
        } else {
            read::<JointImpulse2D>(w, e).impulse
        };
        let anchors = std::array::from_fn(|i| {
            vec2(j.anchors[i]) - vec2(scratch.bodies[ids[i]].mass.local_centre)
        });
        scratch.rows.push(Row {
            ids,
            key: key(pair, 0, 0),
            joint: Some(e),
            anchors: anchors.map(|v| [v, V::ZERO]),
            rest: j.rest_length,
            n: V::new(1., 0.),
            coeff: Some(SoftCoeffs::compute(h, j.hertz, j.damping_ratio)),
            count: 1,
            j: V::new(seed, 0.),
            ..Default::default()
        });
    }
    drop((meta_at, impulse_at));
    drop((metas, impulses));
    let rows = scratch.rows.iter().map(Row::width).sum();
    capacity("constraint rows", rows, l.max_constraint_rows)?;
    let sweeps = scratch.ccd.sweeps.len() as u64;
    let bytes = l.scratch_bytes(admitted, sweeps, SWEEP_STRIDE)?;
    l.scratch_bytes(bytes, rows, 192)?;
    scratch.solve(w, d)?;
    let n = b.extra.len();
    for p in scratch.ccd.discovered.drain(..) {
        if b.tested.binary_search(&p).is_err() && !b.extra.contains(&p) {
            b.extra.push(p);
        }
    }
    if b.extra.len() > n {
        return Ok(None);
    }
    commit::finalize(w, d, scratch, next).map(Some)
}

#[cfg(test)]
#[path = "../tests/unit/retained.rs"]
pub(crate) mod retained;
