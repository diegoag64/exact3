//! The search for what is nearest a point: each request walks out from its
//! point's cell ring by ring, together with the others of its batch, until no
//! box past the ring can be nearer than what it holds.

use crate::index::Key;
use crate::members::{Item, Members};
use crate::query::{Nearest, Scratch, View};
use crate::search::{apart, cube, within, SLACK};
use crate::shape::{gap, reach, wide, Wide};
use crate::{Filter, Seed};
use std::collections::BinaryHeap;

/// A box a `nearest` request keeps: the bits of the square of its distance,
/// which order as the distances do, what breaks a tie, and its index.
type Pick = (u64, u32, u32);

/// One nearest request's search: the cell of its point, the next ring and the
/// last read, the keys it may still generate, and what it keeps. For `nearest`
/// that is the `k` best boxes so far, by the square of their distance and then
/// by index, in order, the worst last. For candidates it is every box
/// within the greatest distance, with the square of its distance, and the `k`
/// least distances to the farthest point of a box.
#[derive(Clone, Default)]
pub(crate) struct Front {
    p: Wide,
    c: Key,
    ring: i64,
    read: i64,
    budget: u64,
    max: f64,
    /// What a box must be within to be offered to the selection: the greatest
    /// distance, and once there are `k` kept, the `k`th's; squared.
    limit: f64,
    k: usize,
    best: Vec<Pick>,
    arrived: u32,
    far: BinaryHeap<u64>,
    found: Vec<(u32, f64)>,
    open: bool,
    last: bool,
}

/// How a search keeps what it finds: the `k` best alone (`select`), or every
/// candidate; under seeds, every box before it cuts to `k`, ties by arrival,
/// and the candidates bounded by the nearest points of boxes.
#[derive(Clone, Copy)]
struct Keep {
    select: bool,
    cut: bool,
    ties: bool,
    by_near: bool,
}

impl Front {
    /// What a box must be within to be kept: the greatest distance, and the
    /// `k`th least distance to the nearest point of a box kept (for `nearest`)
    /// or to the farthest point of a box within it (for candidates); squared.
    fn bound(&self, select: bool, cut: bool) -> f64 {
        let kth = match select {
            true if !cut => None,
            true => self.worst().map(|w| w.0),
            false => (self.far.len() == self.k).then(|| *self.far.peek().expect("k of them")),
        };
        self.max.min(kth.map_or(f64::INFINITY, f64::from_bits))
    }

    /// The `k`th best kept, once there are `k`.
    fn worst(&self) -> Option<Pick> {
        (self.best.len() == self.k).then(|| *self.best.last().expect("k of them"))
    }

    /// How many boxes the selection holds.
    pub fn held(&self) -> usize {
        self.best.len()
    }

    /// Offers each box of a run to the selection or the candidates. The
    /// selection keeps one only when it is better than the `k`th kept, so a
    /// box farther than that is refused by one comparison, before anything else
    /// is asked of it or anything moves.
    #[inline]
    fn scan(
        &mut self,
        items: &[Item],
        narrow: bool,
        keep: Keep,
        admit: impl Fn(&Self, &Item) -> bool,
    ) {
        let p = self.p;
        if keep.select {
            for item in items {
                let near = gap(&item.min, &item.max, p, narrow);
                if near <= self.limit && admit(self, item) {
                    self.choose(item.index, near, keep);
                }
            }
            return;
        }
        for item in items {
            let (near, far) = reach(&item.min, &item.max, p, narrow);
            if near <= self.max && admit(self, item) {
                self.collect(item.index, (near, far), keep);
            }
        }
    }

    /// Puts a box within the limit among the `k` best, unless it ties the
    /// `k`th and comes after it.
    #[inline(never)]
    fn choose(&mut self, i: u32, near: f64, keep: Keep) {
        let tie = if keep.ties { self.arrived } else { i };
        self.arrived += 1;
        let pick = (near.to_bits(), tie, i);
        if !keep.cut {
            return self.best.push(pick);
        }
        if self.worst().is_some_and(|w| pick >= w) {
            return;
        }
        self.best.truncate(self.k - 1);
        let at = self.best.partition_point(|b| *b < pick);
        self.best.insert(at, pick);
        if let Some(worst) = self.worst() {
            self.limit = self.max.min(f64::from_bits(worst.0));
        }
    }

    /// Keeps a box within the greatest distance as a candidate, and its
    /// farthest point's distance among the `k` least.
    fn collect(&mut self, i: u32, (near, far): (f64, f64), keep: Keep) {
        self.found.push((i, near));
        self.far
            .push(if keep.by_near { near } else { far }.to_bits());
        if self.far.len() > self.k {
            self.far.pop();
        }
    }

    /// Hands `each` the `k` best, nearest first, with the squares of their
    /// distances, and empties the selection, keeping its storage.
    pub fn chosen(&mut self, mut each: impl FnMut(f64, u32)) {
        let best = self.best.iter().take(self.k);
        best.for_each(|&(d, _, i)| each(f64::from_bits(d), i));
        self.best.clear();
    }

    /// Hands `each` the index of every candidate within the bound.
    pub fn candidates(&self, mut each: impl FnMut(u32)) {
        let bound = self.bound(false, true);
        for &(i, d) in &self.found {
            if d <= bound {
                each(i);
            }
        }
    }
}

impl View<'_> {
    /// Whether a request takes an entry it found in the cell of `key`: one not
    /// left out by its filter, and, for a box in several cells, found in the one
    /// it is taken at, the least of those the ring that reaches it reaches (or,
    /// in a fallback, its least cell), so that it is taken once.
    #[inline(never)]
    fn admits(&self, item: &Item, key: &Key, front: &Front, filter: &Filter) -> bool {
        if !self.kept(item, filter) {
            return false;
        }
        if !item.spread {
            return true;
        }
        let entry = self.index.entry(item.index).expect("an entry");
        let (lo, hi) = entry.span.expect("a spread box is in cells");
        let reached = cube(front.c, front.read).0;
        let least = match front.last {
            true => lo,
            false => [0, 1, 2].map(|a| lo[a].max(reached[a])),
        };
        apart(front.c, (lo, hi)) >= front.read && *key == least
    }

    /// Whether every box held in the cell of `key` alone is farther from the
    /// request's point than its limit, so the cell need not be walked.
    ///
    /// Such a box has its corners in the cell, `floor(x / size)` in `f64`, so
    /// each lies within the cell's faces widened by 2^-52 of their magnitude,
    /// and the faces widened by 2^-40 of the magnitudes hold it many times
    /// over. Its distance is at least theirs, and the gap test computes either
    /// within 2^-50 of the real one where the squares are past 10^-270, where
    /// no rounding is but relative; so a bound 2^-40 below the faces' distance
    /// that is past the limit, and past 10^-270, is past every such box's.
    fn beyond(&self, key: &Key, front: &Front) -> bool {
        if self.index.seeded(Seed::Unpruned) || self.index.seeded(Seed::QueryScansAll) {
            return false;
        }
        let size = f64::from(self.index.size);
        let p = front.p;
        let gap = |i: usize| {
            let lo = f64::from(key[i]) * size;
            let margin = (lo.abs() + size + p[i].abs()) * SLACK;
            let (lo, hi) = (lo - margin, lo + size + margin);
            (lo - p[i]).max(p[i] - hi).max(0.0)
        };
        let (x, y, z) = (gap(0), gap(1), gap(2));
        let bound = (x * x + y * y + z * z) * (1.0 - SLACK);
        bound > front.limit && bound > 1e-270
    }

    /// Searches outward from each request's point, keeping each request's `k`
    /// best (`select`) or its candidates, in the scratch's fronts.
    pub(crate) fn search(&self, requests: &[Nearest], s: &mut Scratch, select: bool) {
        let narrow = self.narrow();
        let keep = Keep {
            select,
            cut: !self.index.seeded(Seed::CollectThenCut),
            ties: self.index.seeded(Seed::TiesByArrival),
            by_near: self.index.seeded(Seed::NearByNear),
        };
        let size = f64::from(self.index.size);
        let Scratch {
            jobs,
            fallback,
            fronts,
            ..
        } = s;
        if fronts.len() < requests.len() {
            fronts.resize_with(requests.len(), Front::default);
        }
        let fronts = &mut fronts[..requests.len()];
        for (front, q) in fronts.iter_mut().zip(requests) {
            self.point("the point a nearest query asks about", q.point);
            let max = self.greatest("a nearest query's greatest distance", q.max);
            let p = wide(q.point);
            let c = p.map(|x| self.index.cell(x));
            front.best.clear();
            front.far.clear();
            front.found.clear();
            (front.p, front.c, front.max, front.k) = (p, c, max * max, q.k);
            front.limit = front.max;
            front.ring = self.occupied.map_or(0, |b| apart(c, b));
            (front.read, front.budget, front.arrived) = (0, self.occupied(), 0);
            (front.open, front.last) = (q.k > 0 && self.occupied.is_some(), false);
        }
        let held = |front: &Front| {
            self.index
                .count(|w| w.selected = w.selected.max(front.held() as u64));
        };
        if let Some(coarse) = self.coarse() {
            for (front, q) in fronts.iter_mut().zip(requests).filter(|(_, q)| q.k > 0) {
                self.walk(coarse, &q.filter, |items| {
                    front.scan(items, narrow, keep, |_, item| self.kept(item, &q.filter));
                });
                held(front);
            }
        }
        while fronts.iter().any(|f| f.open) {
            for (q, front) in fronts.iter_mut().enumerate().filter(|(_, f)| f.open) {
                let (c, r) = (front.c, front.ring);
                let b = self.occupied.expect("a grid that holds boxes");
                // Every box not read has all its cells `r` or more cells from `c`,
                // so is more than `r - 1` cells, less rounding, from the point.
                let gone = ((r - 1) as f64 - 1.0 / 16_777_216.0).max(0.0) * size;
                let all = within(b, cube(c, r - 1)) == Some(b) && r > 0;
                let bound = front.bound(keep.select, keep.cut);
                if front.last
                    || all
                    || (gone * gone > bound
                        || self.index.seeded(Seed::ClosedBound) && gone * gone == bound)
                {
                    front.open = false;
                    continue;
                }
                let n = self.ring_size(c, r);
                if self.index.seeded(Seed::QueryScansAll)
                    || n > front.budget && !self.index.seeded(Seed::Unbudgeted)
                {
                    fallback.push((q as u32, None, (r > 0).then(|| cube(c, r - 1))));
                    front.last = true;
                } else {
                    front.budget = front.budget.saturating_sub(n);
                    self.index.count(|w| w.keys += n);
                    self.ring(q as u32, c, r, jobs);
                }
                (front.read, front.ring) = (r, r + 1);
            }
            let mut visit = |key: &Key, q: u32, cell: &Members| {
                let (front, filter) = (&mut fronts[q as usize], &requests[q as usize].filter);
                if cell.spread == 0 && self.beyond(key, front) {
                    return self.index.count(|w| w.pruned += 1);
                }
                self.walk(cell, filter, |items| {
                    front.scan(items, narrow, keep, |front, item| {
                        self.admits(item, key, front, filter)
                    });
                });
                held(front);
            };
            self.fallback(fallback, &mut visit);
            fallback.clear();
            self.round(jobs, &mut visit);
        }
        for front in fronts.iter_mut() {
            if front.k == 0 && self.index.seeded(Seed::EmptyBound) {
                front.bound(keep.select, keep.cut);
            }
            if !keep.cut {
                front.best.sort_unstable();
                front.best.truncate(front.k);
            }
        }
    }
}
