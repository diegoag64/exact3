//! How a query reaches cells: in rounds, each of which looks every cell its
//! requests reach up once, from keys it generates only while they number no
//! more than the cells the grid holds, and otherwise from the cells it holds.

use crate::index::Key;
use crate::members::Members;
use crate::query::View;
use crate::shape::{clip, magnitude, Wide};
use crate::Seed;
use std::collections::BTreeMap;

/// A cell a request of a batch reaches, and the request's place in the batch.
pub(crate) type Job = (Key, u32);
/// Requests share key storage as keys are generated, before the round reads them.
#[derive(Default)]
pub(crate) struct Jobs(BTreeMap<Key, Vec<u32>>);
impl Extend<Job> for Jobs {
    fn extend<T: IntoIterator<Item = Job>>(&mut self, jobs: T) {
        for (key, request) in jobs {
            self.0.entry(key).or_default().push(request);
        }
    }
}
/// Request, optional included range, optional excluded range.
pub(crate) type Fallback = (u32, Option<(Key, Key)>, Option<(Key, Key)>);

/// The relative slack of every range a query reaches past what `f64` rounding
/// could move by: a range is widened by this part of the magnitudes it is made
/// from, so a box the exact test finds lies in a cell the range reaches.
pub(crate) const SLACK: f64 = 1.0 / (1u64 << 40) as f64;

/// The cells of a range, as a count that cannot overflow.
pub(crate) fn volume((lo, hi): (Key, Key)) -> u64 {
    (0..3)
        .map(|i| (hi[i] as i64 - lo[i] as i64 + 1).max(0) as u64)
        .product()
}

/// The cells of a range that lie within others, if any do.
pub(crate) fn within((lo, hi): (Key, Key), (blo, bhi): (Key, Key)) -> Option<(Key, Key)> {
    let lo = [0, 1, 2].map(|i| lo[i].max(blo[i]));
    let hi = [0, 1, 2].map(|i| hi[i].min(bhi[i]));
    (0..3).all(|i| lo[i] <= hi[i]).then_some((lo, hi))
}

fn inside(k: &Key, (lo, hi): (Key, Key)) -> bool {
    (0..3).all(|i| lo[i] <= k[i] && k[i] <= hi[i])
}

/// The cells within `r` of `c` on every axis.
pub(crate) fn cube(c: Key, r: i64) -> (Key, Key) {
    let at = |i: usize, by: i64| (c[i] as i64 + by).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    ([0, 1, 2].map(|i| at(i, -r)), [0, 1, 2].map(|i| at(i, r)))
}

/// How many cells, on the axis farthest from it, a range lies from `c`.
pub(crate) fn apart(c: Key, (lo, hi): (Key, Key)) -> i64 {
    let gap = |i: usize| (lo[i] as i64 - c[i] as i64).max(c[i] as i64 - hi[i] as i64);
    gap(0).max(gap(1)).max(gap(2)).max(0)
}

impl View<'_> {
    /// The cells the grid holds: what every request may reach at most.
    pub(crate) fn occupied(&self) -> u64 {
        self.index.cells.len() as u64
    }

    /// Looks a cell up.
    fn lookup(&self, key: &Key) -> Option<&Members> {
        self.index.count(|c| c.cells += 1);
        self.index.cells.get(key)
    }

    /// Generates, as jobs of request `r`, the keys of a range within the cells
    /// that hold boxes and outside `skip`, when it has no more of them than
    /// `budget` allows, which it then lowers; otherwise generates none, and says
    /// so. Under its seed, every range fits.
    pub(crate) fn keys(
        &self,
        r: u32,
        range: (Key, Key),
        skip: Option<(Key, Key)>,
        budget: &mut u64,
        jobs: &mut Jobs,
    ) -> bool {
        let Some((lo, hi)) = self.occupied.and_then(|b| within(range, b)) else {
            return true;
        };
        let n = volume((lo, hi));
        if n > *budget && !self.index.seeded(Seed::Unbudgeted) {
            return false;
        }
        *budget = budget.saturating_sub(n);
        self.index.count(|c| c.keys += n);
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                let column = (lo[2]..=hi[2]).map(|z| [x, y, z]);
                jobs.extend(
                    column
                        .filter(|k| !skip.is_some_and(|s| inside(k, s)))
                        .map(|k| (k, r)),
                );
            }
        }
        true
    }

    /// Walks held cells once for all fallback requests in the round.
    pub(crate) fn fallback(&self, requests: &[Fallback], found: &mut Vec<(u32, u32)>) {
        if requests.is_empty() {
            return;
        }
        let separate = self.index.seeded(Seed::FallbackPerRequest);
        for group in requests.chunks(if separate { 1 } else { requests.len() }) {
            for (key, cell) in &self.index.cells {
                self.index.count(|c| {
                    c.cells += 1;
                    c.fallback_cells += 1;
                });
                for &(r, range, skip) in group {
                    if range.is_none_or(|s| inside(key, s)) && !skip.is_some_and(|s| inside(key, s))
                    {
                        self.index.count(|c| c.entries += cell.len() as u64);
                        cell.each(|i| found.push((r, i)));
                    }
                }
            }
        }
    }

    /// Request `r`'s cells of a range: its keys as jobs, or, when it has more
    /// cells than the grid holds, the entries of each cell the grid holds within
    /// it, into `found`.
    pub(crate) fn range(
        &self,
        r: u32,
        range: (Key, Key),
        jobs: &mut Jobs,
        fallback: &mut Vec<Fallback>,
    ) {
        let mut budget = self.occupied();
        if self.index.seeded(Seed::QueryScansAll) {
            fallback.push((r, None, None));
        } else if !self.keys(r, range, None, &mut budget, jobs) {
            fallback.push((r, Some(range), None));
        }
    }

    /// Hands every entry of the coarse list to `each`.
    pub(crate) fn coarse(&self, mut each: impl FnMut(u32)) {
        if self.index.seeded(Seed::NoCoarse) {
            return;
        }
        let coarse = &self.index.coarse;
        self.index.count(|c| c.entries += coarse.len() as u64);
        coarse.each(&mut each);
    }

    /// One round: looks each cell of the jobs up once (under its seed, once for
    /// each request), and adds to `found` each request's entries in the cells it
    /// reached; then sorts `found` by request and entry, each once.
    pub(crate) fn round(&self, jobs: &mut Jobs, found: &mut Vec<(u32, u32)>) {
        self.index
            .count(|c| c.queued_keys = c.queued_keys.max(jobs.0.len() as u64));
        let (apart, first) = (
            self.index.seeded(Seed::BatchPerRequest),
            self.index.seeded(Seed::BatchFirstOwner),
        );
        for (key, requests) in &mut jobs.0 {
            requests.sort_unstable();
            requests.dedup();
            let mut cell = None;
            for (j, &r) in requests.iter().enumerate() {
                if j == 0 || apart {
                    cell = self.lookup(key);
                }
                let Some(cell) = cell else { continue };
                let r = if first { requests[0] } else { r };
                self.index.count(|c| c.entries += cell.len() as u64);
                cell.each(|i| found.push((r, i)));
            }
        }
        jobs.0.clear();
        found.sort_unstable();
        found.dedup();
    }

    /// The keys at exactly `r` cells from `c` on the axis farthest from it,
    /// within the cells that hold boxes, as jobs of request `q`. There are
    /// [`View::ring_size`] of them.
    pub(crate) fn ring(&self, q: u32, c: Key, r: i64, jobs: &mut Jobs) {
        let Some((lo, hi)) = self.occupied.and_then(|b| within(cube(c, r), b)) else {
            return;
        };
        let at = |i: usize, v: i32| (v as i64 - c[i] as i64).abs() == r;
        let ends = |i: usize| {
            let (a, b) = (c[i] as i64 - r, c[i] as i64 + r);
            let keep =
                move |v: &i64| lo[i] as i64 <= *v && *v <= hi[i] as i64 && (r > 0 || *v == a);
            [a, b].into_iter().filter(keep).map(|v| v as i32)
        };
        for x in lo[0]..=hi[0] {
            if at(0, x) {
                for y in lo[1]..=hi[1] {
                    jobs.extend((lo[2]..=hi[2]).map(|z| ([x, y, z], q)));
                }
                continue;
            }
            for y in ends(1) {
                jobs.extend((lo[2]..=hi[2]).map(|z| ([x, y, z], q)));
            }
            if ends(2).next().is_none() {
                continue;
            }
            let (ya, yb) = (
                (c[1] as i64 - r + 1).max(lo[1] as i64),
                (c[1] as i64 + r - 1).min(hi[1] as i64),
            );
            for y in ya..=yb {
                jobs.extend(ends(2).map(|z| ([x, y as i32, z], q)));
            }
        }
    }

    /// How many keys [`View::ring`] generates.
    pub(crate) fn ring_size(&self, c: Key, r: i64) -> u64 {
        let Some(b) = self.occupied else { return 0 };
        let held = |r: i64| within(cube(c, r), b).map_or(0, volume);
        held(r) - if r > 0 { held(r - 1) } else { 0 }
    }
}

/// A ray's walk through the grid, in stretches of one cell along the axis it
/// moves along most. A stretch reaches the cells within the slack of its part of
/// the ray, less those the stretch before it reached.
pub(crate) struct Walk {
    o: Wide,
    d: Wide,
    t0: f64,
    t1: f64,
    step: f64,
    stretches: u64,
    next: u64,
    before: Option<(Key, Key)>,
    margin: f64,
}

impl Walk {
    /// The walk of a ray from `o` along the unit `d` within `max`, or `None` when
    /// it reaches no cell the grid holds.
    pub fn new(view: &View, o: Wide, d: Wide, max: f64) -> Option<Walk> {
        let (lo, hi) = view.occupied?;
        let size = f64::from(view.index.size);
        let corner = |k: Key, add: i32| k.map(|c| f64::from(c + add) * size);
        let (glo, ghi) = (corner(lo, -1), corner(hi, 2));
        let margin = (magnitude(o) + magnitude(glo).max(magnitude(ghi))) * SLACK;
        let (glo, ghi) = (glo.map(|x| x - margin), ghi.map(|x| x + margin));
        let (t0, t1, _) = clip(glo, ghi, o, d, max)?;
        let step = size / magnitude(d);
        let stretches = (((t1 - t0) / step) as u64).saturating_add(1);
        Some(Walk {
            o,
            d,
            t0,
            t1,
            step,
            stretches,
            next: 0,
            before: None,
            margin,
        })
    }

    /// Where the next stretch starts along the ray; past the end once walked.
    pub fn start(&self) -> f64 {
        match self.next < self.stretches {
            true => self.t0 + self.next as f64 * self.step,
            false => f64::INFINITY,
        }
    }

    /// Adds the next stretch's cells to the jobs of request `r`, within its
    /// budget; past the budget, the entries of every cell the grid holds to
    /// `found`, and ends the walk. Says whether there was a stretch.
    pub fn step(
        &mut self,
        view: &View,
        r: u32,
        budget: &mut u64,
        jobs: &mut Jobs,
        fallback: &mut Vec<Fallback>,
    ) -> bool {
        if self.next >= self.stretches {
            return false;
        }
        if self.stretches > view.occupied() && !view.index.seeded(Seed::Unbudgeted) {
            self.next = self.stretches;
            fallback.push((r, None, None));
            return true;
        }
        let ta = self.start();
        let tb = (self.t0 + (self.next + 1) as f64 * self.step).min(self.t1);
        let at = |t: f64| [0, 1, 2].map(|i| self.o[i] + self.d[i] * t);
        let (a, b) = (at(ta), at(tb));
        let lo = [0, 1, 2].map(|i| a[i].min(b[i]) - self.margin);
        let hi = [0, 1, 2].map(|i| a[i].max(b[i]) + self.margin);
        let range = view.index.cells_of(lo, hi);
        self.next += 1;
        if !view.keys(r, range, self.before, budget, jobs) {
            self.next = self.stretches;
            fallback.push((r, None, None));
        }
        self.before = Some(range);
        true
    }
}
