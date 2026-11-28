//! The velocity and relaxation passes over the contact rows of one batch, `L` rows
//! at a time (LLP 1188 D3). Each lane performs the binary32 operations `Row::solve`
//! performs, in its order; a select stands for each branch, a lane whose row lacks
//! a stage, or that has no row, writes nothing, and a lane divides only where its
//! row divides (D2). The rows of a batch share no body, so each lane writes both of
//! its bodies as `Row::solve` does.
use super::*;
use core::ops::{Add, Sub};
pub(crate) use exact_game_physics_core::lanes::L;
use exact_game_physics_core::lanes::*;

/// A vector in lanes.
#[derive(Clone, Copy, Default)]
struct W {
    x: F,
    y: F,
    z: F,
}
impl Add for W {
    type Output = W;
    #[inline(always)]
    fn add(self, o: W) -> W {
        W {
            x: self.x + o.x,
            y: self.y + o.y,
            z: self.z + o.z,
        }
    }
}
impl Sub for W {
    type Output = W;
    #[inline(always)]
    fn sub(self, o: W) -> W {
        W {
            x: self.x - o.x,
            y: self.y - o.y,
            z: self.z - o.z,
        }
    }
}
impl W {
    #[inline(always)]
    fn gather(f: impl Fn(usize) -> V) -> W {
        let v: [V; L] = core::array::from_fn(f);
        W {
            x: each(|k| v[k].x),
            y: each(|k| v[k].y),
            z: each(|k| v[k].z),
        }
    }
    #[inline(always)]
    fn lane(self, k: usize) -> V {
        V::new(self.x.0[k], self.y.0[k], self.z.0[k])
    }
    #[inline(always)]
    fn dot(self, o: W) -> F {
        ZERO + self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline(always)]
    fn cross(self, o: W) -> W {
        W {
            x: self.y * o.z - self.z * o.y,
            y: self.z * o.x - self.x * o.z,
            z: self.x * o.y - self.y * o.x,
        }
    }
    #[inline(always)]
    fn scale(self, s: F) -> W {
        W {
            x: self.x * s,
            y: self.y * s,
            z: self.z * s,
        }
    }
    #[inline(always)]
    fn select(m: M, a: W, b: W) -> W {
        W {
            x: select(m, a.x, b.x),
            y: select(m, a.y, b.y),
            z: select(m, a.z, b.z),
        }
    }
}

/// The two bodies of each lane.
struct Ends {
    v: [W; 2],
    spin: [W; 2],
}
impl Ends {
    #[inline(always)]
    fn relative(&self, [ra, rb]: [W; 2]) -> W {
        (self.v[1] + self.spin[1].cross(rb)) - (self.v[0] + self.spin[0].cross(ra))
    }
    /// `push` in lanes: only the lanes `on` change.
    #[inline(always)]
    fn push(&mut self, pack: &Pack, on: M, p: W, w: [W; 2]) {
        let [a, z] = [on, on];
        self.v[0] = W::select(a, self.v[0] - p.scale(pack.inverse[0]), self.v[0]);
        self.spin[0] = W::select(a, self.spin[0] - w[0], self.spin[0]);
        self.v[1] = W::select(z, self.v[1] + p.scale(pack.inverse[1]), self.v[1]);
        self.spin[1] = W::select(z, self.spin[1] + w[1], self.spin[1]);
    }
}

/// A pair stage point's held terms.
#[derive(Clone, Copy, Default)]
struct Held {
    arms: [W; 2],
    wn: [W; 2],
    kn: F,
}
/// A point's held friction terms.
#[derive(Clone, Copy, Default)]
struct Friction {
    arms: [W; 2],
    wt: [[W; 2]; 2],
    kt: [F; 3],
}

/// The terms of up to `L` contact rows of one batch that hold through a step, in
/// lanes. A lane with no row repeats the first row's indices and is never active.
#[derive(Clone, Copy, Default)]
pub(crate) struct Pack {
    len: usize,
    rows: [usize; L],
    ends: [[usize; L]; 2],
    inverse: [F; 2],
    /// Slot `s` of lane `k` holds point `slot[k][s]`, `order[min(s, count - 1)]`:
    /// the pair stages' order.
    slot: [[usize; 4]; L],
    order: [[usize; 4]; L],
    /// Lanes with a pair stage, lanes whose stage has one point, lanes with a point.
    stage: [M; 2],
    same: [M; 2],
    has: [M; 4],
    normal: W,
    basis: [W; 2],
    mu: F,
    rough: M,
    swept: M,
    mass_scale: F,
    impulse_scale: F,
    bias_rate: F,
    coupling: [F; 2],
    slots: [Held; 4],
    points: [Friction; 4],
}

impl Pack {
    /// Pack the contact rows `group` after their terms are computed for the step.
    #[inline(never)]
    /// Every field is written for every lane.
    pub(crate) fn fill(&mut self, rows: &[Row], group: &[usize], b: &[Body]) {
        let len = group.len();
        debug_assert!(len <= L && group.iter().all(|&i| rows[i].joint.is_none()));
        let pack = self;
        pack.len = len;
        fn put(w: &mut W, k: usize, v: V) {
            (w.x.0[k], w.y.0[k], w.z.0[k]) = (v.x, v.y, v.z);
        }
        for k in 0..L {
            let real = k < len;
            let index = group[if real { k } else { 0 }];
            let row = &rows[index];
            let count = if real { row.count } else { 0 };
            let on = |c: bool| u32::from(c).wrapping_neg();
            pack.rows[k] = index;
            for e in 0..2 {
                let body = &b[row.ids[e]];
                pack.ends[e][k] = row.ids[e];
                pack.inverse[e].0[k] = body.mass.inv_mass;
            }
            let last = row.count.max(1) - 1;
            pack.slot[k] = core::array::from_fn(|s| row.order[s.min(last)]);
            pack.order[k] = row.order;
            for s in 0..2 {
                pack.stage[s][k] = on(count > 2 * s);
                pack.same[s][k] = on(count == 2 * s + 1);
                pack.coupling[s].0[k] = row.coupling[s];
            }
            for p in 0..4 {
                pack.has[p][k] = on(p < count);
            }
            put(&mut pack.normal, k, row.n);
            put(&mut pack.basis[0], k, row.basis[0]);
            put(&mut pack.basis[1], k, row.basis[1]);
            pack.mu.0[k] = row.mu;
            pack.rough[k] = on(row.mu != 0.);
            pack.swept[k] = on(row.swept);
            let soft = row.coeff.unwrap_or(SoftCoeffs::HARD);
            pack.mass_scale.0[k] = soft.mass_scale;
            pack.impulse_scale.0[k] = soft.impulse_scale;
            pack.bias_rate.0[k] = soft.bias_rate;
            for s in 0..4 {
                let (p, held) = (&row.points[pack.slot[k][s]], &mut pack.slots[s]);
                for e in 0..2 {
                    put(&mut held.arms[e], k, p.arms[e]);
                    put(&mut held.wn[e], k, p.wn[e]);
                }
                held.kn.0[k] = p.kn;
            }
            for (p, f) in row.points.iter().zip(&mut pack.points) {
                for e in 0..2 {
                    put(&mut f.arms[e], k, p.arms[e]);
                    put(&mut f.wt[0][e], k, p.wt[0][e]);
                    put(&mut f.wt[1][e], k, p.wt[1][e]);
                }
                for q in 0..3 {
                    f.kt[q].0[k] = p.kt[q];
                }
            }
        }
    }
}

/// Solve one pack's rows through lanes; return the scalar visits `Row::solve`
/// would count. One kernel serves both passes: the relaxation pass is a flag, not
/// a second copy of the code.
#[inline(always)]
pub(crate) fn solve<const RELAX: bool>(
    pack: &Pack,
    rows: &mut [Row],
    b: &mut [Body],
    c: PhysicsConfig,
    h: f32,
) -> u64 {
    kernel::<false>(pack, rows, b, (c, h), RELAX)
}

/// `SEED` reassociates the normal right side, a difference the comparison with
/// the scalar row must refuse; only the tests instantiate it.
#[inline(never)]
fn kernel<const SEED: bool>(
    pack: &Pack,
    rows: &mut [Row],
    b: &mut [Body],
    (c, h): (PhysicsConfig, f32),
    relax: bool,
) -> u64 {
    let mut ends = Ends {
        v: pack.ends.map(|ids| W::gather(|k| b[ids[k]].v)),
        spin: pack.ends.map(|ids| W::gather(|k| b[ids[k]].spin)),
    };
    let row = |k: usize| &rows[pack.rows[k]];
    let mut j: [F; 4] = core::array::from_fn(|s| each(|k| row(k).j[pack.slot[k][s]]));
    let gaps: [F; 4] = core::array::from_fn(|s| each(|k| row(k).support_gap(pack.slot[k][s])));
    let mut responded: [M; 4] =
        core::array::from_fn(|s| mask(|k| row(k).points[pack.slot[k][s]].responded));
    let mut visits = [0u64; L];
    let (slop, cap) = (each(|k| row(k).depth), F::splat(c.max_push_out_speed));
    let normal = pack.normal;
    for stage in 0..2 {
        let (i, jj) = (2 * stage, 2 * stage + 1);
        let (act, same) = (pack.stage[stage], pack.same[stage]);
        let cross = select(same, ZERO, pack.coupling[stage]);
        let speeds = |p: &Held, gap: F| {
            let vn = ends.relative(p.arms).dot(normal);
            if relax {
                return (vn, ONE, ZERO, ZERO);
            }
            let open = gap.gt(ZERO);
            let bias = up(pack.bias_rate * low(gap + slop, ZERO), -cap);
            let mass = select(open, ONE, pack.mass_scale);
            let decay = select(open, ZERO, pack.impulse_scale);
            (
                vn,
                mass,
                decay,
                select(open, gap.div_on(open, F::splat(h)), bias),
            )
        };
        let (pi, pj) = (&pack.slots[i], &pack.slots[jj]);
        let si = speeds(pi, gaps[i]);
        let sj = speeds(pj, gaps[jj]);
        let rhs = |k: F, own: F, other: F, (vn, mass, decay, bias): (F, F, F, F)| {
            let seed = k * own + cross * other;
            if SEED {
                return seed - (mass * (vn + bias) + decay * seed);
            }
            seed - mass * (vn + bias) - decay * seed
        };
        // A single row's numerator and its accumulation from the quotient.
        let push_out = |(vn, mass, _, bias): (F, F, F, F)| -mass * (vn + bias);
        let single =
            |q: F, old: F, (_, _, decay, _): (F, F, F, F)| up(old + (q - (decay * old)), ZERO);
        let enabled = |p: &Held, gap: F| {
            let free = if relax { [0; L] } else { not(pack.swept) };
            let closed = gap.le(ZERO);
            let open_ok: M = core::array::from_fn(|k| closed[k] | free[k]);
            and(p.kn.gt(ZERO), open_ok)
        };
        let (ji, jj_old) = (j[i], j[jj]);
        let x = rhs(pi.kn, ji, jj_old, si);
        let y = rhs(pj.kn, jj_old, ji, sj);
        let (aa, bb) = (pi.kn, pj.kn);
        let det = aa * bb - cross * cross;
        let on0 = and(act, enabled(pi, gaps[i]));
        let second = and(act, not(same));
        let on1 = and(second, enabled(pj, gaps[jj]));
        for k in 0..L {
            visits[k] += u64::from(on0[k] & 1) + u64::from(on1[k] & 1);
        }
        // Both points, with a regular block.
        let block = and(and(on0, on1), det.gt(F::splat(1e-6) * aa * bb));
        let u0 = (bb * x - cross * y).div_on(block, det);
        let v0 = (aa * y - cross * x).div_on(block, det);
        let both = and(u0.ge(ZERO), v0.ge(ZERO));
        // The first point alone, the second alone, or the sequential fallback.
        let only0 = and(on0, not(on1));
        let only1 = and(not(on0), on1);
        // Each lane divides by `aa` once, for the branch its row takes: the
        // block's clamped first coordinate, the single row or the sequential row.
        let a_num = select(block, x, select(only0, push_out(si), x - cross * jj_old));
        let qa = a_num.div_on(on0, aa);
        let xa = up(qa, ZERO);
        let seq_u = select(on0, xa, ji);
        let first = (cross * xa).ge(y);
        let b_num = select(block, y, select(only1, push_out(sj), y - cross * seq_u));
        let qb = b_num.div_on(on1, bb);
        let ya = up(qb, ZERO);
        let seq_v = select(on1, ya, jj_old);
        let block_u = select(both, u0, select(first, xa, ZERO));
        let block_v = select(both, v0, select(first, ZERO, ya));
        let u = select(
            block,
            block_u,
            select(only0, single(qa, ji, si), select(only1, ji, seq_u)),
        );
        let v = select(
            block,
            block_v,
            select(only0, jj_old, select(only1, single(qb, jj_old, sj), seq_v)),
        );
        let du = u - ji;
        let dv = select(same, ZERO, v - jj_old);
        j[i] = select(act, u, ji);
        j[jj] = select(second, v, jj_old);
        responded[i] = core::array::from_fn(|k| responded[i][k] | (act[k] & du.gt(ZERO)[k]));
        responded[jj] = core::array::from_fn(|k| responded[jj][k] | (second[k] & dv.gt(ZERO)[k]));
        let w = |e: usize| pi.wn[e].scale(du) + pj.wn[e].scale(dv);
        ends.push(pack, act, normal.scale(du + dv), [w(0), w(1)]);
    }
    // Natural point `p` sits in slot `order[p]`.
    let support: [F; 4] = core::array::from_fn(|p| each(|k| j[pack.order[k][p].min(3)].0[k]));
    let [t, u] = pack.basis;
    let mut tangent = [[ZERO; 2]; 4];
    for (p, f) in pack.points.iter().enumerate() {
        let gap = each(|k| row(k).support_gap(p));
        let act = and(and(pack.has[p], pack.rough), not(gap.gt(ZERO)));
        for k in 0..L {
            visits[k] += 2 * u64::from(act[k] & 1);
        }
        let [xx, xy, yy] = f.kt;
        let v = ends.relative(f.arms);
        let (x, y) = friction(act, xx, xy, yy, -v.dot(t), -v.dot(u));
        let old = [0, 1].map(|d| each(|k| row(k).t[p][d]));
        let mut candidate = [old[0] + x, old[1] + y];
        let degenerate = (xx * yy - xy * xy).le(F::splat(1e-6) * xx * yy);
        let wide = xx.ge(yy);
        candidate[1] = select(and(degenerate, wide), ZERO, candidate[1]);
        candidate[0] = select(and(degenerate, not(wide)), ZERO, candidate[0]);
        let limit = pack.mu * support[p];
        let squared = candidate[0] * candidate[0] + candidate[1] * candidate[1];
        let big = and(act, squared.gt(limit * limit));
        let root = each(|k| exact_game_math::sqrt(select(big, squared, ONE).0[k]));
        let scale = limit.div_on(big, root);
        let next = [0, 1].map(|d| select(big, candidate[d] * scale, candidate[d]));
        let next = [0, 1].map(|d| select(act, next[d], old[d]));
        let (dt, du) = (next[0] - old[0], next[1] - old[1]);
        let w = |e: usize| f.wt[0][e].scale(dt) + f.wt[1][e].scale(du);
        ends.push(pack, act, t.scale(dt) + u.scale(du), [w(0), w(1)]);
        tangent[p] = next;
    }
    let mut total = 0;
    for k in 0..pack.len {
        let r = &mut rows[pack.rows[k]];
        for (p, next) in tangent.iter().enumerate().take(r.count) {
            r.t[p] = [next[0].0[k], next[1].0[k]];
        }
        for s in 0..r.count {
            let at = pack.slot[k][s];
            r.j[at] = j[s].0[k];
            r.points[at].responded = responded[s][k] != 0;
        }
        for e in 0..2 {
            let body = &mut b[pack.ends[e][k]];
            body.v = ends.v[e].lane(k);
            body.spin = ends.spin[e].lane(k);
        }
        total += visits[k];
    }
    total
}

/// `solve_2x2_friction` in the lanes `on`.
#[inline(always)]
fn friction(on: M, k00: F, k01: F, k11: F, rhs0: F, rhs1: F) -> (F, F) {
    let product = k00 * k11;
    let det = product - (k01 * k01);
    let pos = |x: F| x.gt(ZERO);
    let regular = and(
        on,
        and(and(pos(k00), pos(k11)), det.gt(F::splat(1e-6) * product)),
    );
    let first = and(and(on, not(regular)), and(k00.ge(k11), pos(k00)));
    let second = and(and(on, not(regular)), and(not(first), pos(k11)));
    // One division a coordinate, by the determinant or the chosen diagonal.
    let x_on = or(regular, first);
    let x_num = select(regular, (k11 * rhs0) - (k01 * rhs1), rhs0);
    let x = select(x_on, x_num.div_on(x_on, select(regular, det, k00)), ZERO);
    let y_on = or(regular, second);
    let y_num = select(regular, (k00 * rhs1) - (k01 * rhs0), rhs1);
    let y = select(y_on, y_num.div_on(y_on, select(regular, det, k11)), ZERO);
    let zero = |q: F| select(q.eq(ZERO), ZERO, q);
    (zero(x), zero(y))
}

#[cfg(test)]
#[path = "../../tests/unit/lanes.rs"]
mod tests;

/// The scalar reference of each lane group, run on copies of its rows and bodies
/// and compared bit for bit after the lanes run.
#[cfg(physics_lanes_check)]
pub(crate) mod check {
    use super::*;

    /// A value's bits but a zero's sign and a NaN's payload, which are never
    /// observed (D3).
    fn same(x: f32) -> u32 {
        if x.is_nan() {
            f32::NAN.to_bits()
        } else {
            norm_zero(x).to_bits()
        }
    }

    pub(crate) struct Reference {
        rows: Vec<Row>,
        bodies: Vec<(usize, Body)>,
        visits: u64,
    }

    pub(crate) fn scalar<const RELAX: bool>(
        rows: &[Row],
        group: &[usize],
        b: &[Body],
        c: PhysicsConfig,
        h: f32,
    ) -> Reference {
        let (mut ids, mut local) = (Vec::new(), Vec::new());
        let mut copies: Vec<Row> = group.iter().map(|&i| rows[i]).collect();
        for r in &mut copies {
            for e in 0..2 {
                let id = r.ids[e];
                r.ids[e] = ids.iter().position(|&x| x == id).unwrap_or_else(|| {
                    ids.push(id);
                    local.push(b[id]);
                    ids.len() - 1
                });
            }
        }
        let visits = copies
            .iter_mut()
            .map(|r| r.solve::<RELAX>(&mut local, c, h))
            .sum();
        Reference {
            rows: copies,
            bodies: ids.into_iter().zip(local).collect(),
            visits,
        }
    }

    pub(crate) fn compare(r: Reference, visits: u64, rows: &[Row], group: &[usize], b: &[Body]) {
        assert_eq!(r.visits, visits, "lane visits differ from the scalar rows");
        let bits = |x: &Row| {
            (
                x.j.map(same),
                x.t.map(|t| t.map(same)),
                x.points.map(|p| p.responded),
            )
        };
        for (copy, &i) in r.rows.iter().zip(group) {
            assert!(
                bits(copy) == bits(&rows[i]),
                "lane row {i} differs from the scalar row"
            );
        }
        let motion = |x: &Body| [x.v, x.spin].map(|v| [v.x, v.y, v.z].map(same));
        for (id, body) in &r.bodies {
            assert!(
                motion(body) == motion(&b[*id]),
                "lane body {id} differs from the scalar row"
            );
        }
    }
}
