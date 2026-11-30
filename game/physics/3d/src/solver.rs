mod lanes;
mod row;
use super::*;
pub(crate) use row::*;

pub(crate) type MapRow = (
    ManifoldKey,
    Option<ManifoldMeta3D>,
    ManifoldImpulse3D,
    Option<(ManifoldImpulse3D, u32)>,
    u32,
);
#[derive(Default)]
pub(crate) struct SolverScratch {
    /// Seed: rolling resistance unbounded by the normal impulse.
    #[cfg(test)]
    pub(crate) roll_seed: bool,
    /// Seed: each row reads the roll at its solve position, not its own.
    #[cfg(test)]
    pub(crate) order_seed: bool,
    #[cfg(test)]
    pub(crate) probe: crate::support_tests::LoadProbe,
    pub bodies: Vec<Body>,
    /// Where a step is watched for pushes, the contact keys whose normal
    /// impulse was positive in any substep.
    pub(crate) pushes: Option<Vec<ManifoldKey>>,
    #[cfg(physics_profile)]
    pub profile: Profile,
    pub gather_work: WorkCell,
    #[cfg(test)]
    pub(crate) solver_visits: u64,
    #[cfg(test)]
    pub(crate) repeat_solver: bool,
    roots: Vec<usize>,
    minimum: Vec<u16>,
    order: Vec<RowOrder>,
    sequence: Vec<usize>,
    spare: Vec<Row>,
    batches: Batches,
    groups: Vec<Group>,
    packs: Vec<lanes::Pack>,
    /// Whether the last solve took the batched walk, and then each joint row's
    /// gathered index and stored position, in gathered order.
    pub(crate) wide: bool,
    pub(crate) joints: Vec<(u32, u32)>,
    /// The scratch the last solve's admission left, and what the batched walk
    /// would have charged.
    #[cfg(test)]
    pub(crate) room: [u64; 2],
    /// Take the row walk whatever the scratch: the order and arithmetic of the step
    /// before batches, which the batched walk is compared with.
    #[cfg(any(test, physics_lanes_check))]
    pub(crate) scalar: bool,
    /// Skip the first group of the first velocity pass, timer intact: a seeded
    /// shortfall the phase check must refuse.
    #[cfg(physics_profile)]
    pub seed_skip_group: bool,
    pub previous: Vec<ManifoldKey>,
    pub observations: Vec<(Pair, bool)>,
    pub maps: Vec<MapRow>,
    pub deleted: Vec<(Entity, ManifoldKey)>,
    pub inserted: u64,
    pub rows: Vec<Row>,
    /// Each row's rolling resistance, in a world that registers the column;
    /// empty otherwise, so an ordinary world's rows carry none of it.
    pub(crate) rolls: Vec<Roll>,
    /// Whether the world registers rolling resistance.
    pub(crate) rolling: bool,
    pub geometry: GeoScratch,
    pub degraded: u64,
    pub visits: u64,
    pub ccd: ccd::Drift,
}
/// A swept pair: its key, its bodies' slots, its restitution and its accepted
/// approach side (zero when none).
pub(crate) type Sweep = (ManifoldKey, [usize; 2], f32, V, ccd::Support);
/// A row's island, kind, gravity bucket, manifold key and joint, then its index.
type RowOrder = (usize, bool, i32, ManifoldKey, Option<Entity>, usize);
/// Row `i`'s rolling resistance after its pass, against the normal impulse the
/// pass left (LLP 1188 D2).
fn roll(rolls: &mut [Roll], rows: &[Row], i: usize, b: &mut [Body]) -> u64 {
    match rolls.get_mut(i) {
        Some(r) if r.arm > 0. && rows[i].joint.is_none() => {
            r.resist(&rows[i], b);
            1
        }
        _ => 0,
    }
}
fn root(roots: &mut [usize], mut i: usize) -> usize {
    while i != roots[i] {
        roots[i] = roots[roots[i]];
        i = roots[i];
    }
    i
}
/// Portable bytes the batched walk holds per row, per body and per step, charged
/// against the scratch the step's admission leaves, whatever the target's sizes:
/// a stored copy of the row, its batch, place and joint entry, a group, and half a
/// pack (a pack holds two to four rows).
pub(crate) const ROW_BYTES: u64 = 832;
pub(crate) const GROUP_BYTES: u64 = 40;
pub(crate) const PACK_BYTES: u64 = 2976;
pub(crate) const WIDE_ROW_BYTES: u64 = ROW_BYTES + 16 + GROUP_BYTES + PACK_BYTES / 2 + 8;
pub(crate) const WIDE_BODY_BYTES: u64 = 4;
pub(crate) const WIDE_STEP_BYTES: u64 = 16;
pub(crate) fn wide_bytes(rows: usize, bodies: usize) -> u64 {
    rows as u64 * WIDE_ROW_BYTES + bodies as u64 * WIDE_BODY_BYTES + WIDE_STEP_BYTES
}

impl SolverScratch {
    /// Choose the walk and arrange the rows for it. The batched walk stores the
    /// rows batch by batch and walks them in turn; the row walk keeps the gathered
    /// rows and walks the solve order. Both read and write every body in the solve
    /// order (LLP 1188 D3).
    fn arrange(&mut self, room: u64) -> bool {
        self.joints.clear();
        #[cfg(test)]
        {
            self.room = [room, wide_bytes(self.rows.len(), self.bodies.len())];
        }
        #[cfg(any(test, physics_lanes_check))]
        let forced = self.scalar;
        #[cfg(not(any(test, physics_lanes_check)))]
        let forced = false;
        // A row that rolls runs in the row walk: the lanes carry no rolling step.
        let rolls = self.rolls.iter().any(|r| r.arm > 0.);
        self.wide = !forced && !rolls && wide_bytes(self.rows.len(), self.bodies.len()) <= room;
        if !self.wide {
            return false;
        }
        let rows = &self.rows;
        let ordered = self.sequence.iter().map(|&i| (i, rows[i].ids.map(Some)));
        self.batches.colour(self.bodies.len(), ordered);
        #[cfg(test)]
        {
            self.solver_visits += self.batches.work();
        }
        // Store the rows batch by batch, so that every pass reads them in turn.
        self.spare.clear();
        for (at, &i) in self.batches.order().iter().enumerate() {
            let row = self.rows[i];
            if row.joint.is_some() {
                self.joints.push((i as u32, at as u32));
            }
            self.spare.push(row);
        }
        sort(&mut self.joints);
        core::mem::swap(&mut self.rows, &mut self.spare);
        self.sequence.clear();
        self.sequence.extend(0..self.rows.len());
        group(&self.rows, &self.batches, &mut self.groups);
        true
    }
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        use crate::work_laws::bytes;
        bytes(&self.bodies)
            + bytes(&self.roots)
            + bytes(&self.minimum)
            + bytes(&self.previous)
            + bytes(&self.observations)
            + bytes(&self.maps)
            + bytes(&self.deleted)
            + bytes(&self.rows)
            + bytes(&self.rolls)
            + bytes(&self.order)
            + bytes(&self.sequence)
            + bytes(&self.spare)
            + self.batches.held_bytes()
            + bytes(&self.groups)
            + bytes(&self.packs)
            + bytes(&self.joints)
            + self.ccd.held_bytes()
            + self.geometry.held_bytes()
    }
    pub fn gather(&mut self, body: &Body) {
        self.gather_work.bump(|work| work.active_gathers += 1);
        self.bodies.push(*body);
    }

    pub fn clear(&mut self) {
        self.bodies.clear();
        self.previous.clear();
        self.observations.clear();
        self.maps.clear();
        self.deleted.clear();
        self.rows.clear();
        self.rolls.clear();
        self.wide = false;
        self.joints.clear();
        self.inserted = 0;
        self.degraded = 0;
        self.visits = 0;
        self.ccd.sweeps.clear();
        self.ccd.impacts.clear();
        // A retried attempt reports what it applies, not what the abandoned
        // one did.
        #[cfg(test)]
        {
            self.ccd.responses.clear();
            self.ccd.audit.clamps.clear();
            self.ccd.audit.redirections.clear();
        }
        if let Some(pushes) = &mut self.pushes {
            pushes.clear();
        }
        self.ccd.pushed = self.pushes.as_ref().map(|_| Vec::new());
        #[cfg(test)]
        {
            if let Some(c) = &mut self.ccd.audit.record {
                c.retry();
            }
            self.ccd.audit.cost.reset(self.ccd.audit.counts[0]);
        }
        #[cfg(physics_sweep_progress)]
        self.ccd.progress.reset();
        self.ccd.discovered.clear();
        self.ccd.clamped = 0;
    }
    /// Solve the step's rows. `room` is the scratch the step's admission leaves:
    /// the batched walk runs when its storage fits there, the row walk otherwise.
    pub fn solve(&mut self, w: &World, d: &Derived, room: u64) -> Result<(), StepError> {
        profile_start!(islands);
        let (c, gravity) = d.settings.unwrap();
        let l = *w.resource::<Limits>();
        let b = &mut self.bodies;
        let roots = &mut self.roots;
        roots.clear();
        roots.extend(0..b.len());
        let contacts = self.rows.iter().map(|r| r.ids);
        for [a, z] in contacts.chain(self.ccd.sweeps.iter().map(|s| s.1)) {
            if b[a].dynamic() && b[z].dynamic() {
                let [x, y] = [a, z].map(|i| root(roots, i));
                roots[x.max(y)] = x.min(y);
            }
        }
        for i in 0..b.len() {
            roots[i] = root(roots, i);
        }
        // Sort small keys; the passes visit rows through them.
        self.order.clear();
        self.order
            .extend(self.rows.iter().enumerate().map(|(i, r)| {
                let [a, z] = r.ids;
                let island = roots[if b[a].dynamic() { a } else { z }];
                (island, r.joint.is_some(), r.bucket, r.key, r.joint, i)
            }));
        sort(&mut self.order);
        self.sequence.clear();
        self.sequence.extend(self.order.iter().map(|o| o.5));
        #[cfg(test)]
        if self.order_seed {
            let rolls = self.rolls.clone();
            for (&i, &r) in self.sequence.iter().zip(&rolls) {
                self.rolls[i] = r;
            }
        }
        let wide = self.arrange(room);
        let (b, roots) = (&mut self.bodies, &self.roots);
        let (rows, sequence, groups) = (&mut self.rows, &self.sequence, &self.groups);
        let rolls = &mut self.rolls;
        profile_end!(islands, self.profile, "islands/order", rows.len());
        macro_rules! visit {
            ($row:expr) => {
                #[cfg(test)]
                {
                    self.solver_visits += $row.width();
                }
            };
            ($group:expr, $rows:expr) => {
                #[cfg(test)]
                for &i in $group.rows() {
                    self.solver_visits += $rows[i].width();
                }
            };
        }
        // Coordinates each profiled pass visits, counted where rows are visited.
        macro_rules! tally {
            ($count:ident, $width:expr) => {
                #[cfg(physics_profile)]
                {
                    $count += $width;
                }
            };
        }
        profile_start!(prepare);
        #[cfg(physics_profile)]
        let mut prepared = 0;
        let h = c.dt / c.substeps as f32;
        for &i in sequence {
            visit!(rows[i]);
            rows[i].prepare();
            visit!(rows[i]);
            rows[i].refresh(b, c.slop);
            tally!(prepared, rows[i].width());
        }
        #[cfg(test)]
        if self.repeat_solver {
            for _ in 0..512 {
                for &i in sequence {
                    visit!(rows[i]);
                    rows[i].refresh(b, c.slop);
                }
            }
        }
        let packs = &mut self.packs;
        if !wide {
            packs.clear();
        } else {
            // `fill` writes every field, so a kept pack is not reset first.
            let lane_groups = groups.iter().filter(|g| g.lanes);
            packs.resize(lane_groups.clone().count(), lanes::Pack::default());
            for (pack, g) in packs.iter_mut().zip(lane_groups) {
                pack.fill(rows, g.rows(), b);
            }
        }
        let packs = &*packs;
        profile_end!(prepare, self.profile, "prepare", prepared);
        let mut episodes = false;
        for sub in 0..c.substeps {
            profile_start!(accelerate);
            for body in b.iter_mut() {
                #[cfg(test)]
                {
                    self.solver_visits += 1;
                }
                body.accelerate(vec3(gravity.acceleration), h);
                // Twice the maximum surface speed bounds every relative approach.
                let speed = body.v.x.abs()
                    + body.v.y.abs()
                    + body.v.z.abs()
                    + body.spin.length() * body.radius;
                episodes |= 4. * speed >= c.restitution_threshold;
            }
            profile_end!(accelerate, self.profile, "accelerate", sub, 0, b.len());
            if episodes {
                profile_start!(capture);
                #[cfg(physics_profile)]
                let mut captured = 0;
                for &i in sequence {
                    visit!(rows[i]);
                    rows[i].capture(b, h, c.restitution_threshold);
                    tally!(captured, rows[i].width());
                }
                profile_end!(capture, self.profile, "capture", sub, 0, captured);
            }
            profile_start!(warm);
            #[cfg(physics_profile)]
            let mut warmed = 0;
            for &i in sequence {
                visit!(rows[i]);
                rows[i].warm(b);
                tally!(warmed, rows[i].width());
            }
            rolls.iter_mut().for_each(|r| r.spent = V::ZERO);
            profile_end!(warm, self.profile, "warm", sub, 0, warmed);
            for _iteration in 0..c.velocity_iterations {
                profile_start!(velocity);
                #[cfg(physics_profile)]
                let mut solved = 0;
                #[cfg(physics_profile)]
                let skip = self.seed_skip_group && sub == 0;
                #[cfg(not(physics_profile))]
                let skip = false;
                if wide {
                    for g in &groups[usize::from(skip)..] {
                        visit!(g, rows);
                        self.visits += g.solve::<false>(packs, rows, b, c, h);
                        tally!(solved, g.width(rows));
                    }
                } else {
                    for &i in &sequence[usize::from(skip)..] {
                        visit!(rows[i]);
                        self.visits += rows[i].solve::<false>(b, c, h);
                        // A step that relaxes nothing bounds rolling by the
                        // velocity pass.
                        if c.relaxation_iterations == 0 {
                            self.visits += roll(rolls, rows, i, b);
                        }
                        tally!(solved, rows[i].width());
                    }
                }
                profile_end!(velocity, self.profile, "velocity", sub, _iteration, solved);
            }
            profile_start!(drift);
            #[cfg(test)]
            self.probe.before_drift(b, h);
            self.ccd.drift(b, (w, d), sub, c, l)?;
            #[cfg(physics_profile)]
            if self.ccd.sweeps.is_empty() {
                self.profile.record(drift, "drift", sub, 0, b.len() as u64);
            } else {
                self.profile.record(
                    drift,
                    "sweeps and drift",
                    sub,
                    0,
                    self.ccd.sweeps.len() as u64,
                );
            }
            profile_start!(relax);
            #[cfg(physics_profile)]
            let (mut refresh_ns, mut refreshed, mut relaxed) = (0, 0, 0);
            let solve = c.relaxation_iterations != 0;
            // A refresh reads poses, which the relaxation pass does not move.
            if wide {
                for g in groups {
                    for &i in g.rows() {
                        visit!(rows[i]);
                        profile_start!(row_refresh);
                        rows[i].relax_refresh(b);
                        tally!(refreshed, rows[i].width());
                        #[cfg(physics_profile)]
                        {
                            refresh_ns += row_refresh.elapsed().as_nanos();
                        }
                    }
                    if solve {
                        visit!(g, rows);
                        self.visits += g.solve::<true>(packs, rows, b, c, h);
                        tally!(relaxed, g.width(rows));
                    }
                }
            } else {
                for &i in sequence {
                    visit!(rows[i]);
                    profile_start!(row_refresh);
                    rows[i].relax_refresh(b);
                    tally!(refreshed, rows[i].width());
                    #[cfg(physics_profile)]
                    {
                        refresh_ns += row_refresh.elapsed().as_nanos();
                    }
                    if solve {
                        visit!(rows[i]);
                        self.visits += rows[i].solve::<true>(b, c, h);
                        self.visits += roll(rolls, rows, i, b);
                        tally!(relaxed, rows[i].width());
                    }
                }
            }
            #[cfg(physics_profile)]
            self.profile
                .relax(relax, refresh_ns, sub, [refreshed, relaxed], solve);
            for _iteration in 1..c.relaxation_iterations {
                profile_start!(relax);
                #[cfg(physics_profile)]
                let mut relaxed = 0;
                if wide {
                    for g in groups {
                        visit!(g, rows);
                        self.visits += g.solve::<true>(packs, rows, b, c, h);
                        tally!(relaxed, g.width(rows));
                    }
                } else {
                    for &i in sequence {
                        visit!(rows[i]);
                        self.visits += rows[i].solve::<true>(b, c, h);
                        self.visits += roll(rolls, rows, i, b);
                        tally!(relaxed, rows[i].width());
                    }
                }
                profile_end!(relax, self.profile, "relax", sub, _iteration, relaxed);
            }
            if episodes {
                profile_start!(bounce);
                #[cfg(physics_profile)]
                let mut bounced = 0;
                for &i in sequence {
                    visit!(rows[i]);
                    rows[i].bounce(b, c);
                    tally!(bounced, rows[i].width());
                }
                profile_end!(bounce, self.profile, "bounce", sub, 0, bounced);
            }
            // A watched step reports each substep's positive normal impulses.
            self.ccd.relax_held_supports(b, rows);
            if let Some(pushes) = &mut self.pushes {
                record_pushes(pushes, rows);
            }
        }
        if let Some((pushes, swept)) = self.pushes.as_mut().zip(self.ccd.pushed.as_mut()) {
            pushes.append(swept);
        }
        profile_start!(sleep);
        let minimum = &mut self.minimum;
        minimum.clear();
        minimum.resize(b.len(), u16::MAX);
        let below = |v: f32, limit| v == 0. || v < limit;
        for (i, body) in b.iter_mut().enumerate().filter(|(_, b)| b.dynamic()) {
            let quiet = !body.wake
                && body.rigid.ccd_mode & NO_SLEEP == 0
                && below(body.v.length(), c.linear_sleep_speed)
                && below(body.spin.length(), c.angular_sleep_speed);
            #[cfg(test)]
            let quiet = quiet
                && self.ccd.fault != crate::support_tests::SupportFault::NeverQuiet
                && !(self.ccd.clamped > 0
                    && self.ccd.fault == crate::support_tests::SupportFault::ResetOnClamp);
            body.saved.quiet_ticks = u16::from(quiet)
                * body
                    .saved
                    .quiet_ticks
                    .saturating_add(1)
                    .min(c.quiet_ticks as u16);
            minimum[roots[i]] = minimum[roots[i]].min(body.saved.quiet_ticks);
        }
        for [a, z] in self.rows.iter().map(|r| r.ids) {
            let moving = |b: &Body| {
                b.target.is_some() && (b.prescribed_linear != V::ZERO || b.spin != V::ZERO)
            };
            if moving(&b[a]) || moving(&b[z]) {
                minimum[roots[a]] = 0;
                minimum[roots[z]] = 0;
            }
        }
        for (i, b) in b.iter_mut().enumerate() {
            if b.dynamic() {
                let count = minimum[roots[i]];
                if count == 0 {
                    b.saved.quiet_ticks = 0;
                }
                let asleep = u32::from(count) >= c.quiet_ticks;
                b.saved.flags = if asleep { FLAG_ASLEEP } else { 0 };
                #[cfg(test)]
                if asleep && self.ccd.fault == crate::support_tests::SupportFault::ExtraDrift {
                    b.drift(h)?;
                }
                #[cfg(test)]
                let asleep =
                    asleep && self.ccd.fault != crate::support_tests::SupportFault::KeepVelocity;
                b.saved.linear = array(check_vec3(if asleep { V::ZERO } else { b.v })?);
                b.saved.angular = array(check_vec3(if asleep { V::ZERO } else { b.spin })?);
            }
            b.pose = rigid_pose(b.target.unwrap_or(b.pose))?;
        }
        profile_end!(sleep, self.profile, "sleep", b.len());
        Ok(())
    }
}

/// Each joint row of the last solve in gathered order, the order its impulse is
/// published in, given the stored rows and, after the batched walk, the joints'
/// gathered indices and stored positions.
pub(crate) fn joint_rows(rows: &[Row], joints: Option<&[(u32, u32)]>, each: impl FnMut(&Row)) {
    match joints {
        Some(joints) => joints
            .iter()
            .map(|&(_, at)| &rows[at as usize])
            .for_each(each),
        None => rows.iter().filter(|r| r.joint.is_some()).for_each(each),
    }
}

/// Two to `lanes::L` contact rows of one batch, or one row solved alone.
#[derive(Clone, Copy)]
pub(crate) struct Group {
    rows: [usize; lanes::L],
    len: u8,
    lanes: bool,
    /// The group's index among the lane groups.
    pack: u32,
}
impl Group {
    fn single(i: usize) -> Self {
        let mut rows = [0; lanes::L];
        rows[0] = i;
        Self {
            rows,
            len: 1,
            lanes: false,
            pack: 0,
        }
    }
    fn rows(&self) -> &[usize] {
        &self.rows[..self.len as usize]
    }
    #[cfg(physics_profile)]
    fn width(&self, rows: &[Row]) -> u64 {
        self.rows().iter().map(|&i| rows[i].width()).sum()
    }
    fn solve<const RELAX: bool>(
        &self,
        packs: &[lanes::Pack],
        rows: &mut [Row],
        b: &mut [Body],
        c: PhysicsConfig,
        h: f32,
    ) -> u64 {
        if !self.lanes {
            return self
                .rows()
                .iter()
                .map(|&i| rows[i].solve::<RELAX>(b, c, h))
                .sum();
        }
        #[cfg(physics_lanes_check)]
        let reference = lanes::check::scalar::<RELAX>(rows, self.rows(), b, c, h);
        let visits = lanes::solve::<RELAX>(&packs[self.pack as usize], rows, b, c, h);
        #[cfg(physics_lanes_check)]
        lanes::check::compare(reference, visits, rows, self.rows(), b);
        visits
    }
}
/// Split each batch, its rows stored in turn, into groups of contact rows and single
/// joint rows.
fn group(rows: &[Row], batches: &Batches, groups: &mut Vec<Group>) {
    groups.clear();
    let (mut packs, mut i) = (0, 0);
    for k in 0..batches.len() {
        let mut open = Group {
            lanes: true,
            ..Group::single(0)
        };
        open.len = 0;
        for _ in batches.batch(k) {
            i += 1;
            let i = i - 1;
            if rows[i].joint.is_some() {
                groups.push(Group::single(i));
                continue;
            }
            open.rows[open.len as usize] = i;
            open.len += 1;
            if open.len as usize == lanes::L {
                open.pack = packs;
                packs += 1;
                groups.push(open);
                open.len = 0;
            }
        }
        // A lone row costs less through the scalar row, which the lanes equal.
        if open.len == 1 {
            groups.push(Group::single(open.rows[0]));
        } else if open.len != 0 {
            open.pack = packs;
            packs += 1;
            groups.push(open);
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/relax.rs"]
mod relaxation_tests;

#[cfg(all(test, debug_assertions))]
#[test]
fn seeded_duplicate_gather_counts_both_gathers_after_one_body_is_dropped() {
    let mut scratch = SolverScratch::default();
    let body = Body::default();
    scratch.gather(&body);
    scratch.gather(&body);
    scratch.bodies.pop();
    assert_eq!(scratch.bodies.len(), 1);
    assert_eq!(
        scratch.gather_work.take().active_gathers,
        2,
        "each gather counts even when the body is dropped"
    );
}

/// The contact keys whose normal impulse is positive after a substep, for a
/// watched step; kept out of line, off the unwatched path.
#[cold]
#[inline(never)]
fn record_pushes(pushes: &mut Vec<ManifoldKey>, rows: &[Row]) {
    let pushed = rows
        .iter()
        .filter(|r| r.joint.is_none() && r.j[..r.count].iter().any(|&j| j > 0.));
    pushes.extend(pushed.map(|r| r.key));
}
