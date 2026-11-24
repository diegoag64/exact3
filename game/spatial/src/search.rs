//! How a query reaches cells: in rounds, each of which looks every cell its
//! requests reach up once, from keys it generates only while they number no
//! more than the cells the grid holds, and otherwise from the cells it holds.
//! Where the dense table is laid, a round reads each request's range of slots
//! instead, row by row, with no key held and none probed for.

use crate::index::Key;
use crate::members::Members;
use crate::query::View;
use crate::shape::{axes, clip, magnitude, Wide};
use crate::Seed;

/// A cell a request of a batch reaches, and the request's place in the batch.
pub(crate) type Job = (Key, u32);
/// A request's range of the dense table, and what of it the request skips.
type Rows = (u32, (Key, Key), Option<(Key, Key)>);
/// The cells requests reach, gathered before the round reads them, and what the
/// round puts them in order with; kept between queries.
#[derive(Clone, Default)]
pub(crate) struct Jobs {
    list: Vec<Job>,
    rows: Vec<Rows>,
}
impl Jobs {
    pub fn clear(&mut self) {
        self.list.clear();
        self.rows.clear();
    }
}
/// A cell looked up, and the union of its runs' masks as far as is known.
pub(crate) type Held<'a> = (&'a Members, u32);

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
    let lo = axes(|i| lo[i].max(blo[i]));
    let hi = axes(|i| hi[i].min(bhi[i]));
    (0..3).all(|i| lo[i] <= hi[i]).then_some((lo, hi))
}

pub(crate) fn inside(k: &Key, (lo, hi): (Key, Key)) -> bool {
    (0..3).all(|i| lo[i] <= k[i] && k[i] <= hi[i])
}

/// The cells within `r` of `c` on every axis.
pub(crate) fn cube(c: Key, r: i64) -> (Key, Key) {
    let at = |i: usize, by: i64| (c[i] as i64 + by).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    (axes(|i| at(i, -r)), axes(|i| at(i, r)))
}

/// How many cells, on the axis farthest from it, a range lies from `c`.
pub(crate) fn apart(c: Key, (lo, hi): (Key, Key)) -> i64 {
    let gap = |i: usize| (lo[i] as i64 - c[i] as i64).max(c[i] as i64 - hi[i] as i64);
    gap(0).max(gap(1)).max(gap(2)).max(0)
}

impl<'a> View<'a> {
    /// The cells the grid holds: what every request may reach at most.
    pub(crate) fn occupied(&self) -> u64 {
        self.index.cells.len() as u64
    }

    /// Looks a cell up, with the union of its runs' masks where its dense slot
    /// says it, and every mask where it was probed for.
    #[inline]
    pub(crate) fn held(&self, key: &Key) -> Option<Held<'a>> {
        self.index.count(|c| c.cells += 1);
        let cells = &self.index.cells;
        match cells.slot(key) {
            Some(slot) => Some((cells.kept(slot)?, slot.layers)),
            None => {
                self.index.count(|c| c.probes += 1);
                cells.get(key).map(|cell| (cell, u32::MAX))
            }
        }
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
        if self.dense {
            jobs.rows.push((r, (lo, hi), skip));
            return true;
        }
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                let column = (lo[2]..=hi[2]).map(|z| [x, y, z]);
                let kept = column.filter(|k| !skip.is_some_and(|s| inside(k, s)));
                jobs.list.extend(kept.map(|k| (k, r)));
            }
        }
        true
    }

    /// Walks held cells once for all fallback requests in the round, handing
    /// `each` the cell's key, the request and the cell.
    pub(crate) fn fallback(
        &self,
        requests: &[Fallback],
        each: &mut dyn FnMut(&Key, u32, Held<'a>),
    ) {
        if requests.is_empty() {
            return;
        }
        let separate =
            self.index.seeded(Seed::FallbackPerRequest) || self.index.seeded(Seed::RepeatQueryWork);
        for group in requests.chunks(if separate { 1 } else { requests.len() }) {
            for (key, cell) in self.index.cells.iter() {
                self.index.count(|c| {
                    c.cells += 1;
                    c.fallback_cells += 1;
                });
                for &(r, range, skip) in group {
                    if range.is_none_or(|s| inside(key, s)) && !skip.is_some_and(|s| inside(key, s))
                    {
                        each(key, r, (cell, u32::MAX));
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
        if self.index.seeded(Seed::RepeatQueryWork) {
            fallback.extend((0..512).map(|_| (r, Some(range), None)));
        } else if self.index.seeded(Seed::QueryScansAll) {
            fallback.push((r, None, None));
        } else if !self.keys(r, range, None, &mut budget, jobs) {
            fallback.push((r, Some(range), None));
        }
    }

    /// The coarse list, which every request walks; under its seed, none.
    pub(crate) fn coarse(&self) -> Option<&'a Members> {
        (!self.index.seeded(Seed::NoCoarse)).then_some(&self.index.coarse)
    }

    /// One round: reads each request's ranges of the dense table, and looks
    /// each cell of the jobs up once (under its seed, once for each
    /// request); and hands `each` the cell's key, the request and the cell,
    /// once for each request that reaches it. A batch's jobs are sorted, and
    /// each cell found from the last.
    pub(crate) fn round(&self, jobs: &mut Jobs, each: &mut dyn FnMut(&Key, u32, Held<'a>)) {
        let cells = &self.index.cells;
        for &(r, range, skip) in &jobs.rows {
            let read = cells.rows(range, |key, slot| {
                if !skip.is_some_and(|s| inside(&key, s)) {
                    let cell = cells.kept(slot).expect("a slot's cell");
                    each(&key, r, (cell, slot.layers));
                }
            });
            self.index.count(|c| c.cells += read);
        }
        jobs.rows.clear();
        let (apart, first) = (
            self.index.seeded(Seed::BatchPerRequest),
            self.index.seeded(Seed::BatchFirstOwner),
        );
        let mut keys = 0u64;
        // A cell's jobs are in request order: they were made so, and the
        // sort below keeps it.
        let mut hand = |key: &Key, held: Held<'a>, group: &[Job]| {
            for (j, &(_, r)) in group.iter().enumerate() {
                if j > 0 && group[j - 1].1 == r {
                    continue;
                }
                let r = if first { group[0].1 } else { r };
                each(key, r, held);
            }
        };
        // One request's keys are each once; a batch's are put together.
        let list = &mut jobs.list;
        if list
            .first()
            .is_some_and(|f| list.iter().any(|j| j.1 != f.1))
        {
            list.sort_unstable();
        }
        for group in list.chunk_by(|a, b| a.0 == b.0) {
            let key = group[0].0;
            keys += 1;
            if !apart {
                if let Some(held) = self.held(&key) {
                    hand(&key, held, group);
                }
                continue;
            }
            for one in group.chunk_by(|a, b| a.1 == b.1) {
                if let Some(held) = self.held(&key) {
                    hand(&key, held, one);
                }
            }
        }
        self.index
            .count(|c| c.queued_keys = c.queued_keys.max(keys));
        list.clear();
    }

    /// The keys at exactly `r` cells from `c` on the axis farthest from it,
    /// within the cells that hold boxes, handed to `each` in ascending order
    /// of their coordinates, the last fastest; so a cell's neighbour below it
    /// on an axis, where in the ring too, comes first. There are
    /// [`View::ring_size`] of them.
    pub(crate) fn ring(&self, c: Key, r: i64, mut each: impl FnMut(Key)) {
        let Some((lo, hi)) = self.occupied.and_then(|b| within(cube(c, r), b)) else {
            return;
        };
        let at = |i: usize, v: i32| (v as i64 - c[i] as i64).abs() == r;
        // Only a ring past the first has two faces on an axis, and only it
        // reaches a cell not at a face of the first axis.
        let face = |i: usize, v: i64| (lo[i] as i64..=hi[i] as i64).contains(&v);
        let ends = |i: usize| [c[i] as i64 - r, c[i] as i64 + r];
        let middle = ends(2).into_iter().any(|z| face(2, z));
        for x in lo[0]..=hi[0] {
            // Past the first axis's faces, a flat ring is its faces on the second.
            let (ys, step) = match at(0, x) || middle {
                true => ([lo[1] as i64, hi[1] as i64], 1),
                false => (ends(1), 2 * r as usize),
            };
            let ys = (ys[0]..=ys[1]).step_by(step).filter(|&y| face(1, y));
            for y in ys.map(|y| y as i32) {
                if at(0, x) || at(1, y) {
                    (lo[2]..=hi[2]).for_each(|z| each([x, y, z]));
                } else if middle {
                    for z in ends(2).into_iter().filter(|&z| face(2, z)) {
                        each([x, y, z as i32]);
                    }
                }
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
#[derive(Clone)]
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
        let corner = |k: Key, add: i32| axes(|i| f64::from(k[i] + add) * size);
        let (glo, ghi) = (corner(lo, -1), corner(hi, 2));
        let margin = (magnitude(o) + magnitude(glo).max(magnitude(ghi))) * SLACK;
        let (glo, ghi) = (axes(|i| glo[i] - margin), axes(|i| ghi[i] + margin));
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
        let at = |t: f64| axes(|i| self.o[i] + self.d[i] * t);
        let (a, b) = (at(ta), at(tb));
        let lo = axes(|i| a[i].min(b[i]) - self.margin);
        let hi = axes(|i| a[i].max(b[i]) + self.margin);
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
