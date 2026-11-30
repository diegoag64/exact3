use super::*;

pub(crate) type MapRow = (
    ManifoldKey,
    Option<ManifoldMeta2D>,
    ManifoldImpulse2D,
    Option<(ManifoldImpulse2D, u32)>,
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
    /// The solve order of the rows, in a world that registers rolling
    /// resistance: one permutation moves each row and its roll together.
    order: Vec<usize>,
    #[cfg(physics_profile)]
    pub seed_skip_row: bool,
    pub ccd: ccd::Drift,
}
pub(crate) type Sweep = (ManifoldKey, [usize; 2], f32, V, ccd::Support);

/// A contact's rolling resistance (LLP 1188 D2), kept beside its row only in a
/// world that registers the column: the arm, and the angular impulse it holds
/// this substep.
#[derive(Clone, Copy, Default)]
pub(crate) struct Roll {
    pub arm: f32,
    pub(crate) spent: f32,
}
impl Roll {
    /// Opposes the bodies' relative spin. The angular impulse held this
    /// substep stays within the arm times the normal impulse the row holds
    /// now, so a pass that unloads the row takes back what the row no longer
    /// bears.
    fn resist(&mut self, row: &Row, b: &mut [Body]) {
        let [a, z] = row.ids;
        let k = b[a].mass.inv_inertia + b[z].mass.inv_inertia;
        let mut held = self.spent;
        if k > 0. {
            held += (b[z].spin - b[a].spin) / k;
        }
        let bound = self.arm * (row.j.x + row.j.y);
        if held.abs() > bound {
            held = if bound > 0. { bound.copysign(held) } else { 0. };
        }
        let change = held - self.spent;
        self.spent = held;
        b[a].spin += change * b[a].mass.inv_inertia;
        b[z].spin -= change * b[z].mass.inv_inertia;
    }
}

/// Row `i`'s rolling resistance after its pass, against the normal impulse the
/// pass left (LLP 1188 D2).
fn roll(rolls: &mut [Roll], row: &Row, i: usize, b: &mut [Body]) {
    if let Some(r) = rolls
        .get_mut(i)
        .filter(|r| r.arm > 0. && row.joint.is_none())
    {
        r.resist(row, b);
    }
}
// Each coordinate holds the two points along one manifold axis.
#[derive(Default, Clone, Copy)]
pub(crate) struct Axis {
    pub arm: [V; 2],
    pub diag: V,
    off: f32,
}
impl Axis {
    pub fn new(arm: [V; 2], a: &Body, b: &Body) -> Self {
        let [x, y] = arm;
        let mass = a.mass.inv_mass + b.mass.inv_mass;
        let (u, v) = (x * a.mass.inv_inertia, y * b.mass.inv_inertia);
        Self {
            arm,
            diag: V::splat(mass) + x * u + y * v,
            off: mass + x.x * u.y + y.x * v.y,
        }
    }
    pub fn speed(&self, a: &Body, b: &Body, n: V) -> V {
        V::splat((b.v - a.v).dot(n)) + self.arm[1] * b.spin - self.arm[0] * a.spin
    }
    fn product(&self, j: V) -> V {
        self.diag * j + V::new(j.y, j.x) * self.off
    }
    fn normal(&self, rhs: V, old: V, enabled: [bool; 2], joint: bool) -> V {
        let (xx, xy, yy) = (self.diag.x, self.off, self.diag.y);
        let det = xx * yy - xy * xy;
        if enabled == [true, true] && det > 1e-6 * xx * yy {
            let both = V::new(yy * rhs.x - xy * rhs.y, xx * rhs.y - xy * rhs.x) / det;
            if both.x >= 0. && both.y >= 0. {
                return both;
            }
            let one = V::new((rhs.x / xx).max(0.), (rhs.y / yy).max(0.));
            if xy * one.x >= rhs.y {
                return V::new(one.x, 0.);
            }
            if xy * one.y >= rhs.x {
                return V::new(0., one.y);
            }
            return V::ZERO;
        }
        let lower = if joint { f32::NEG_INFINITY } else { 0. };
        let next = |on: bool, old: f32, r: f32, k: f32| {
            if !on || k == 0. {
                return old;
            }
            (r / k).max(lower)
        };
        let x = next(enabled[0], old.x, rhs.x - xy * old.y, xx);
        V::new(x, next(enabled[1], old.y, rhs.y - xy * x, yy))
    }
}
#[derive(Default, Clone, Copy)]
pub(crate) struct Row {
    pub ids: [usize; 2],
    pub key: ManifoldKey,
    pub bucket: i32,
    pub joint: Option<Entity>,
    pub locator: usize,
    pub anchors: [[V; 2]; 2],
    pub disc_radius: [f32; 2],
    pub n: V,
    pub mu: f32,
    pub depth: f32,
    pub restitution: f32,
    pub rest: f32,
    pub coeff: Option<SoftCoeffs>,
    pub j: V,
    pub t: V,
    pub swept: bool,
    /// A swept pair within the slop when the step's rows were prepared: it
    /// rests on this manifold for the step.
    pub touching: bool,
    pub count: usize,
    pub normal: Axis,
    pub tangent: Axis,
    pub gap: V,
    pub geometric_gap: V,
    pub closing_gap: [bool; 2],
    pub approach: [f32; 2],
    pub responded: [bool; 2],
}
impl Row {
    /// A solved support can transmit the normal impulse of a simultaneous hold.
    pub(crate) fn bears_load(&self) -> bool {
        self.touching
            && (0..self.count)
                .any(|i| array(self.j)[i] > 0. && array(self.geometric_gap)[i] <= self.depth)
    }
    pub fn width(&self) -> u64 {
        self.count as u64 * (1 + u64::from(self.joint.is_none()))
    }
    /// A swept pair has no speculative row. One within the slop when the
    /// step's rows are prepared (`start`) is touching for the step: a point of
    /// its manifold within the slop is at depth zero, so the pair rests on its
    /// manifold and its friction as an unswept pair does. A point beyond the
    /// slop, and a pair that arrives within it during the step, is open: the
    /// sweep answers it.
    fn refresh(&mut self, b: &[Body], slop: f32, start: bool) {
        let [a, z] = self.ids.map(|i| &b[i]);
        // A disc turns about its core. Its surface point remains on
        // the contact normal while the core follows the body frame.
        let mut ra = self.anchors[0].map(|point| rotate(a.rot, point));
        let mut rz = self.anchors[1].map(|point| rotate(z.rot, point));
        if self.disc_radius != [0.; 2] {
            let [first, second] = self.disc_radius.map(|r| self.n * r);
            ra = ra.map(|point| point + first);
            rz = rz.map(|point| point - second);
        }
        let delta = z.p - a.p;
        let d = [delta + (rz[0] - ra[0]), delta + (rz[1] - ra[1])];
        if self.joint.is_some() {
            self.n = if d[0] == V::ZERO {
                V::X
            } else {
                d[0].normalize_or_zero()
            };
        }
        self.gap = V::new(d[0].dot(self.n), d[1].dot(self.n)) - V::splat(self.rest);
        self.geometric_gap = self.gap;
        if start {
            let near = self.gap.x <= slop || (self.count > 1 && self.gap.y <= slop);
            self.touching = self.swept && self.joint.is_none() && near;
        }
        let thin = self.joint.is_none() && self.depth > 0. && self.depth < slop;
        if self.touching || thin {
            let slop = if thin && !self.touching {
                f32::EPSILON
            } else {
                slop
            };
            let touch = |g: f32, open: bool| if !open && g > 0. && g <= slop { 0. } else { g };
            self.gap = V::new(
                touch(self.gap.x, self.closing_gap[0]),
                touch(self.gap.y, self.closing_gap[1]),
            );
        }
        let arms = |dir| [ra, rz].map(|[x, y]| V::new(cross(x, dir), cross(y, dir)));
        let axis = |dir| Axis::new(arms(dir), a, z);
        self.normal = axis(self.n);
        self.tangent = axis(tangent_2d(self.n));
    }
    #[inline(always)]
    fn apply(&self, b: &mut [Body], j: V, t: V) {
        let p = self.n * (j.x + j.y) + tangent_2d(self.n) * (t.x + t.y);
        for (i, sign) in [(0, -1.), (1, 1.)] {
            let b = &mut b[self.ids[i]];
            b.v += p * (sign * b.mass.inv_mass);
            b.spin += sign
                * b.mass.inv_inertia
                * (self.normal.arm[i].dot(j) + self.tangent.arm[i].dot(t));
        }
    }
    fn capture(&mut self, b: &[Body], h: f32, threshold: f32) {
        let [a, z] = self.ids.map(|i| &b[i]);
        let vn = array(self.normal.speed(a, z, self.n));
        for (i, &v) in vn.iter().enumerate().take(self.count) {
            let gap = array(self.geometric_gap)[i];
            self.closing_gap[i] = self.swept && self.restitution > 0. && gap > 0. && v < -threshold;
            if self.closing_gap[i] {
                if i == 0 {
                    self.gap.x = gap;
                } else {
                    self.gap.y = gap;
                }
            }
            if gap > 0. && v < 0. && self.approach[i] == f32::INFINITY {
                self.approach[i] = 0.;
                self.responded[i] = false;
            }
            if gap <= (-v * h).max(0.) && self.approach[i] != f32::INFINITY {
                self.approach[i] = self.approach[i].min(v);
            }
        }
    }
    fn warm(&mut self, b: &mut [Body]) {
        if self.joint.is_none() {
            let mask = V::new(f32::from(self.gap.x <= 0.), f32::from(self.gap.y <= 0.));
            self.t = self.t * mask;
            if self.swept {
                self.j = self.j * mask;
            }
        }
        self.apply(b, self.j, self.t);
    }
    fn solve<const RELAX: bool>(&mut self, b: &mut [Body], c: PhysicsConfig, h: f32) {
        let joint = self.joint.is_some();
        let s = self.coeff.unwrap_or(SoftCoeffs::HARD);
        if joint && RELAX && s.bias_rate > 0. {
            return;
        }
        let [a, z] = self.ids.map(|i| &b[i]);
        let vn = self.normal.speed(a, z, self.n);
        let seed = self.normal.product(self.j);
        // Mass scale, impulse scale and bias of one normal coordinate (D2 row evaluation).
        let soft = |gap: f32| {
            if RELAX {
                return (1., 0., 0.);
            }
            if !joint && gap > 0. {
                return (1., 0., gap / h);
            }
            let cap = c.max_push_out_speed;
            if joint {
                let rate = if s.bias_rate > 0. {
                    s.bias_rate
                } else {
                    h.recip()
                };
                return (
                    s.mass_scale,
                    s.impulse_scale,
                    clamp_ordered(gap * rate, -cap, cap),
                );
            }
            let bias = (s.bias_rate * (gap + self.depth).min(0.)).max(-cap);
            (s.mass_scale, s.impulse_scale, bias)
        };
        let scales = [soft(self.gap.x), soft(self.gap.y)];
        let rhs = |(mass, decay, bias): (f32, f32, f32), seed: f32, v: f32| {
            seed - mass * (v + bias) - decay * seed
        };
        let on = |gap| joint || gap <= 0. || !RELAX && !self.swept;
        let enabled = [on(self.gap.x), self.count == 2 && on(self.gap.y)];
        let j = if enabled[0] != enabled[1] {
            // A single row takes the specified binary32 operation order.
            let i = usize::from(enabled[1]);
            let at = |v: V| [v.x, v.y][i];
            let (k, (mass, decay, bias)) = (at(self.normal.diag), scales[i]);
            let (v, old) = (at(vn), at(self.j));
            let lower = if joint { f32::NEG_INFINITY } else { 0. };
            let mut j = [self.j.x, self.j.y];
            if k != 0. {
                j[i] = (old + (((-mass * (v + bias)) / k) - (decay * old))).max(lower);
            }
            V::new(j[0], j[1])
        } else {
            let rhs = V::new(rhs(scales[0], seed.x, vn.x), rhs(scales[1], seed.y, vn.y));
            self.normal.normal(rhs, self.j, enabled, joint)
        };
        if j == V::ZERO && self.j == V::ZERO && self.t == V::ZERO {
            return;
        }
        let dj = j - self.j;
        self.responded[0] |= dj.x > 0.;
        self.responded[1] |= dj.y > 0.;
        self.j = j;
        // Normal and tangent linear velocities are orthogonal. Only the angular response couples them.
        let wf = |i: usize, b: &Body| self.normal.arm[i].dot(dj) * b.mass.inv_inertia;
        let t = &self.tangent;
        let vt = t.speed(a, z, tangent_2d(self.n)) + t.arm[0] * wf(0, a) + t.arm[1] * wf(1, z);
        let friction = |gap: f32, k: f32, v: f32, old: f32, limit: f32| {
            if joint || gap > 0. || k <= 0. {
                old
            } else {
                clamp_ordered(old - v / k, -limit, limit)
            }
        };
        // A two-point face can carry part of its normal load on the
        // speculative corner. Its closed corner carries the face's dry
        // friction while the other corner is within the support slop.
        let mut limit = j * self.mu;
        if self.count == 2 && !joint && self.gap.x.max(self.gap.y) <= c.slop {
            if self.gap.x <= 0. && self.gap.y > 0. {
                limit.x += (limit.y - self.t.y.abs()).max(0.);
            }
            if self.gap.y <= 0. && self.gap.x > 0. {
                limit.y += (limit.x - self.t.x.abs()).max(0.);
            }
        }
        let x = friction(self.gap.x, t.diag.x, vt.x, self.t.x, limit.x);
        let v = vt.y + t.off * (x - self.t.x);
        let y = friction(self.gap.y, t.diag.y, v, self.t.y, limit.y);
        // With the second tangent fixed at its friction limit, solve
        // the first coordinate against that final impulse.
        let x = if y != self.t.y && self.count == 2 && y.abs() == limit.y {
            friction(
                self.gap.x,
                t.diag.x,
                vt.x + t.off * (y - self.t.y),
                self.t.x,
                limit.x,
            )
        } else {
            x
        };
        let jt = V::new(x, y);
        self.apply(b, dj, jt - self.t);
        self.t = jt;
    }
    fn bounce(&mut self, b: &mut [Body], c: PhysicsConfig) {
        for i in 0..self.count {
            if self.joint.is_some()
                || !self.responded[i]
                || self.approach[i] >= -c.restitution_threshold
            {
                continue;
            }
            let [a, z] = self.ids.map(|i| &b[i]);
            let scale = a.p.length().max(z.p.length()).max(1.);
            if array(self.geometric_gap)[i] > scale.next_up() - scale {
                continue;
            }
            let k = array(self.normal.diag)[i];
            let v = array(self.normal.speed(a, z, self.n))[i];
            if k > 0. {
                let j = ((-self.restitution * self.approach[i] - v) / k).max(0.);
                self.apply(b, if i == 0 { V::X * j } else { V::Y * j }, V::ZERO);
            }
            self.approach[i] = f32::INFINITY;
        }
    }
}
/// Sorts the rows by `key` and moves each roll with its row. The key is total
/// on the rows, so the order is the one sorting the rows alone gives.
fn reorder<K: Ord>(
    rows: &mut [Row],
    rolls: &mut [Roll],
    order: &mut Vec<usize>,
    key: impl Fn(&Row) -> K,
) {
    debug_assert_eq!(rows.len(), rolls.len());
    order.clear();
    order.extend(0..rows.len());
    sort_by_key(order, |&i| key(&rows[i]));
    // Place `order[k]` at `k` cycle by cycle, marking each placed slot.
    for start in 0..order.len() {
        let mut at = start;
        while order[at] != usize::MAX {
            let from = core::mem::replace(&mut order[at], usize::MAX);
            if from == start {
                break;
            }
            rows.swap(at, from);
            rolls.swap(at, from);
            at = from;
        }
    }
}
fn root(roots: &mut [usize], mut i: usize) -> usize {
    while i != roots[i] {
        roots[i] = roots[roots[i]];
        i = roots[i];
    }
    i
}
impl SolverScratch {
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
            + self.ccd.held_bytes()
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
        self.inserted = 0;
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
    pub fn solve(&mut self, w: &World, d: &Derived) -> Result<(), StepError> {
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
        let key = |r: &Row| {
            let [a, z] = r.ids;
            let island = roots[if b[a].dynamic() { a } else { z }];
            let order = (r.bucket, r.key, r.joint);
            (island, r.joint.is_some(), order)
        };
        #[cfg(test)]
        let alone = self.order_seed;
        #[cfg(not(test))]
        let alone = false;
        if alone || self.rolls.is_empty() {
            sort_by_key(&mut self.rows, key);
        } else {
            reorder(&mut self.rows, &mut self.rolls, &mut self.order, key);
        }
        profile_end!(islands, self.profile, "islands/order", self.rows.len());
        // Coordinates each profiled pass visits, counted where rows are visited.
        macro_rules! tally {
            ($count:ident, $row:expr) => {
                #[cfg(physics_profile)]
                {
                    $count += $row.width();
                }
            };
        }
        macro_rules! visit {
            ($row:expr) => {
                #[cfg(test)]
                {
                    self.solver_visits += $row.width();
                }
            };
        }
        profile_start!(prepare);
        #[cfg(physics_profile)]
        let mut prepared = 0;
        let h = c.dt / c.substeps as f32;
        self.rows.iter_mut().for_each(|r| {
            visit!(r);
            r.refresh(b, c.slop, true);
            tally!(prepared, r);
        });
        #[cfg(test)]
        if self.repeat_solver {
            for _ in 0..512 {
                for r in &mut self.rows {
                    visit!(r);
                    r.refresh(b, c.slop, true);
                }
            }
        }
        profile_end!(prepare, self.profile, "prepare", prepared);
        let mut episodes = false;
        for sub in 0..c.substeps {
            profile_start!(accelerate);
            for body in b.iter_mut() {
                #[cfg(test)]
                {
                    self.solver_visits += 1;
                }
                body.accelerate(vec2(gravity.acceleration), h);
                // Twice the maximum surface speed bounds every relative approach.
                let speed = body.v.x.abs() + body.v.y.abs() + body.spin.abs() * body.radius;
                episodes |= 4. * speed >= c.restitution_threshold;
            }
            profile_end!(accelerate, self.profile, "accelerate", sub, 0, b.len());
            if episodes {
                profile_start!(capture);
                #[cfg(physics_profile)]
                let mut captured = 0;
                self.rows.iter_mut().for_each(|r| {
                    visit!(r);
                    r.capture(b, h, c.restitution_threshold);
                    tally!(captured, r);
                });
                profile_end!(capture, self.profile, "capture", sub, 0, captured);
            }
            profile_start!(warm);
            #[cfg(physics_profile)]
            let mut warmed = 0;
            self.rows.iter_mut().for_each(|r| {
                visit!(r);
                r.warm(b);
                tally!(warmed, r);
            });
            self.rolls.iter_mut().for_each(|r| r.spent = 0.);
            profile_end!(warm, self.profile, "warm", sub, 0, warmed);
            for _iteration in 0..c.velocity_iterations {
                profile_start!(velocity);
                #[cfg(physics_profile)]
                let mut solved = 0;
                #[cfg(physics_profile)]
                let skip = usize::from(self.seed_skip_row && sub == 0);
                #[cfg(not(physics_profile))]
                let skip = 0;
                for (i, r) in self.rows.iter_mut().enumerate().skip(skip) {
                    visit!(r);
                    r.solve::<false>(b, c, h);
                    // A step that relaxes nothing bounds rolling by the
                    // velocity pass.
                    if c.relaxation_iterations == 0 {
                        roll(&mut self.rolls, r, i, b);
                    }
                    tally!(solved, r);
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
            for (i, row) in self.rows.iter_mut().enumerate() {
                visit!(row);
                profile_start!(row_refresh);
                row.refresh(b, c.slop, false);
                tally!(refreshed, row);
                #[cfg(physics_profile)]
                {
                    refresh_ns += row_refresh.elapsed().as_nanos();
                }
                if c.relaxation_iterations != 0 {
                    visit!(row);
                    row.solve::<true>(b, c, h);
                    roll(&mut self.rolls, row, i, b);
                    tally!(relaxed, row);
                }
            }
            #[cfg(physics_profile)]
            self.profile.relax(
                relax,
                refresh_ns,
                sub,
                [refreshed, relaxed],
                c.relaxation_iterations != 0,
            );
            for _iteration in 1..c.relaxation_iterations {
                profile_start!(relax);
                #[cfg(physics_profile)]
                let mut relaxed = 0;
                for (i, r) in self.rows.iter_mut().enumerate() {
                    visit!(r);
                    r.solve::<true>(b, c, h);
                    roll(&mut self.rolls, r, i, b);
                    tally!(relaxed, r);
                }
                profile_end!(relax, self.profile, "relax", sub, _iteration, relaxed);
            }
            if episodes {
                profile_start!(bounce);
                #[cfg(physics_profile)]
                let mut bounced = 0;
                self.rows.iter_mut().for_each(|r| {
                    visit!(r);
                    r.bounce(b, c);
                    tally!(bounced, r);
                });
                profile_end!(bounce, self.profile, "bounce", sub, 0, bounced);
            }
            self.ccd.relax_held_supports(b, &self.rows);
            // A watched step reports each substep's positive normal impulses.
            if let Some(pushes) = &mut self.pushes {
                record_pushes(pushes, &self.rows);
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
                && below(body.spin.abs(), c.angular_sleep_speed);
            #[cfg(test)]
            let quiet = quiet
                && self.ccd.fault != crate::support_tests::SupportFault::NeverQuiet
                && !(self.ccd.clamped > 0
                    && self.ccd.fault == crate::support_tests::SupportFault::ResetOnClamp);
            body.saved.quiet_ticks = u16::from(quiet) * body.saved.quiet_ticks.saturating_add(1);
            minimum[roots[i]] = minimum[roots[i]].min(body.saved.quiet_ticks);
        }
        for [a, z] in self.rows.iter().map(|r| r.ids) {
            if b[a].moving_prescription() || b[z].moving_prescription() {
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
                b.saved.linear = array(check_vec2(if asleep { V::ZERO } else { b.v })?);
                b.saved.angular = check_finite(if asleep { 0. } else { b.spin })?;
            }
            b.pose = planar(b.target.unwrap_or(b.pose))?;
        }
        profile_end!(sleep, self.profile, "sleep", b.len());
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/unit/relax.rs"]
mod relaxation_tests;

/// The contact keys whose normal impulse is positive after a substep, for a
/// watched step; kept out of line, off the unwatched path.
#[cold]
#[inline(never)]
fn record_pushes(pushes: &mut Vec<ManifoldKey>, rows: &[Row]) {
    let pushed = rows
        .iter()
        .filter(|r| r.joint.is_none() && [r.j.x, r.j.y][..r.count].iter().any(|&j| j > 0.));
    pushes.extend(pushed.map(|r| r.key));
}
