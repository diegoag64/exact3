//! The search for what is nearest a point: each request walks out from its
//! point's cell ring by ring, together with the others of its batch, until no
//! box past the ring can be nearer than what it holds.

use crate::index::Key;
use crate::query::{Nearest, Scratch, View};
use crate::search::{apart, cube, within};
use crate::shape::{wide, Wide};
use crate::Seed;
use std::collections::BinaryHeap;

/// One nearest request's search: the cell of its point, the next ring and the
/// last read, the keys it may still generate, and what it keeps. For `nearest`
/// that is the `k` best boxes so far, by the square of their distance and then
/// by index, the worst on top. For candidates it is every box within the
/// greatest distance, with the square of its distance, and the `k` least
/// distances to the farthest point of a box.
#[derive(Clone, Default)]
pub(crate) struct Front {
    p: Wide,
    c: Key,
    ring: i64,
    read: i64,
    budget: u64,
    max: f64,
    k: usize,
    best: BinaryHeap<(u64, u32, u32)>,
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
    pub fn k(&self) -> usize {
        self.k
    }

    /// What a box must be within to be kept: the greatest distance, and the
    /// `k`th least distance to the nearest point of a box kept (for `nearest`)
    /// or to the farthest point of a box within it (for candidates); squared.
    fn bound(&self, keep: Keep) -> f64 {
        let kth = match keep.select {
            true if !keep.cut => None,
            true => (self.best.len() == self.k).then(|| self.best.peek().expect("k of them").0),
            false => (self.far.len() == self.k).then(|| *self.far.peek().expect("k of them")),
        };
        self.max.min(kth.map_or(f64::INFINITY, f64::from_bits))
    }

    fn take(&mut self, i: u32, (near, far): (f64, f64), keep: Keep) {
        if near > self.max {
            return;
        }
        if keep.select {
            let tie = if keep.ties { self.arrived } else { i };
            self.arrived += 1;
            let item = (near.to_bits(), tie, i);
            if self.best.len() < self.k || !keep.cut {
                self.best.push(item);
            } else if let Some(mut worst) = self.best.peek_mut().filter(|w| item < **w) {
                *worst = item;
            }
            return;
        }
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
        let mut best = std::mem::take(&mut self.best).into_sorted_vec();
        best.iter()
            .take(self.k)
            .for_each(|&(d, _, i)| each(f64::from_bits(d), i));
        best.clear();
        self.best = BinaryHeap::from(best);
    }

    /// Hands `each` the index of every candidate within the bound.
    pub fn candidates(&self, mut each: impl FnMut(u32)) {
        let keep = Keep {
            select: false,
            cut: true,
            ties: false,
            by_near: false,
        };
        let bound = self.bound(keep);
        for &(i, d) in &self.found {
            if d <= bound {
                each(i);
            }
        }
    }
}

impl View<'_> {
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
            front.ring = self.occupied.map_or(0, |b| apart(c, b));
            (front.read, front.budget, front.arrived) = (0, self.occupied(), 0);
            (front.open, front.last) = (q.k > 0 && self.occupied.is_some(), false);
        }
        let consider = |front: &mut Front, q: &Nearest, i: u32| {
            let entry = self.index.entry(i).expect("an entry");
            if self.passes(entry, &q.filter) {
                front.take(i, entry.aabb.reach(front.p, narrow), keep);
                let held = front.best.len() as u64;
                self.index.count(|w| w.selected = w.selected.max(held));
            }
        };
        for (front, q) in fronts.iter_mut().zip(requests).filter(|(_, q)| q.k > 0) {
            self.coarse(|i| consider(front, q, i));
        }
        while fronts.iter().any(|f| f.open) {
            for (q, front) in fronts.iter_mut().enumerate().filter(|(_, f)| f.open) {
                let (c, r) = (front.c, front.ring);
                let b = self.occupied.expect("a grid that holds boxes");
                // Every box not read has all its cells `r` or more cells from `c`,
                // so is more than `r - 1` cells, less rounding, from the point.
                let gone = ((r - 1) as f64 - 1.0 / 16_777_216.0).max(0.0) * size;
                let all = within(b, cube(c, r - 1)) == Some(b) && r > 0;
                let bound = front.bound(keep);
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
            // An entry is considered once: in the ring its nearest cell is in, at
            // the least cell of it the ring reaches; or, in a fallback, at its
            // least cell. An entry of one cell is reached there alone.
            let mut visit = |key: &Key, q: u32, i: u32| {
                let (front, request) = (&mut fronts[q as usize], &requests[q as usize]);
                let entry = self.index.entry(i).expect("an entry");
                if let Some((lo, hi)) = entry.span.filter(|(lo, hi)| lo != hi) {
                    if apart(front.c, (lo, hi)) < front.read {
                        return;
                    }
                    let reached = cube(front.c, front.read).0;
                    let least = match front.last {
                        true => lo,
                        false => [0, 1, 2].map(|a| lo[a].max(reached[a])),
                    };
                    if *key != least {
                        return;
                    }
                }
                consider(front, request, i);
            };
            self.fallback(fallback, &mut visit);
            fallback.clear();
            self.round(jobs, &mut visit);
        }
        for front in fronts.iter_mut() {
            if front.k == 0 && self.index.seeded(Seed::EmptyBound) {
                front.bound(keep);
            }
            if !keep.cut {
                let mut best = std::mem::take(&mut front.best).into_sorted_vec();
                best.truncate(front.k);
                front.best = BinaryHeap::from(best);
            }
        }
    }
}
