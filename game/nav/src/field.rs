use crate::domain::{Bounds, Domain, NavCell};
use exact_game_core::{Data, PagedMap};

/// Canonical queue entry ordered strictly by `(dist, y, x)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct OpenEntry {
    pub dist: u32,
    pub y: i32,
    pub x: i32,
}

impl Ord for OpenEntry {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.dist
            .cmp(&other.dist)
            .then(self.y.cmp(&other.y))
            .then(self.x.cmp(&other.x))
    }
}

impl PartialOrd for OpenEntry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// CoW-paged deterministic distance field (`#[derive(Data)]` — saveable mid-repair)
/// supporting bounded per-tick updates and localized incremental obstacle repair
/// (LLP 1183.008.005 N3–N4, LLP 1183.025 G3).
#[derive(Clone, PartialEq, Data)]
pub struct DistanceField {
    pub goal: NavCell,
    pub bounds: Bounds,
    distances: PagedMap<NavCell, u32>,
    /// Priority-ordered unsupported cells to clear strictly before expanding `open_queue`.
    clear_queue: PagedMap<OpenEntry, ()>,
    /// Priority-ordered frontier cells awaiting budgeted Dijkstra expansion.
    open_queue: PagedMap<OpenEntry, ()>,
}

impl DistanceField {
    pub fn new(goal: NavCell, bounds: Bounds) -> Self {
        let mut distances = PagedMap::new();
        let mut open_queue = PagedMap::new();
        if bounds.contains(goal) {
            distances.insert(goal, 0);
            open_queue.insert(
                OpenEntry {
                    dist: 0,
                    y: goal.y,
                    x: goal.x,
                },
                (),
            );
        }
        Self {
            goal,
            bounds,
            distances,
            clear_queue: PagedMap::new(),
            open_queue,
        }
    }

    pub fn distance(&self, cell: NavCell) -> Option<u32> {
        self.distances.get(&cell).copied()
    }

    pub fn is_settled(&self) -> bool {
        self.clear_queue.is_empty() && self.open_queue.is_empty()
    }

    /// Chooses the outgoing step minimizing `step_cost + dist(neighbor)`,
    /// with fixed `(y, x)` tie-breaking.
    pub fn toward<D: Domain>(&self, domain: &D, cell: NavCell) -> Option<NavCell> {
        let mut neighbors = Vec::with_capacity(8);
        domain.neighbors(cell, &mut neighbors);
        let mut best: Option<(u64, NavCell)> = None;
        for (next, cost) in neighbors {
            if let Some(&d) = self.distances.get(&next) {
                let total = u64::from(d).saturating_add(u64::from(cost));
                match best {
                    None => best = Some((total, next)),
                    Some((b_cost, b_cell)) if (total, next) < (b_cost, b_cell) => {
                        best = Some((total, next));
                    }
                    _ => {}
                }
            }
        }
        best.map(|(_, c)| c)
    }

    /// Notifies the field that `changed` became blocked or costlier.
    /// Enqueues `changed` into `clear_queue` (if previously reached) for localized
    /// priority-ordered repair on subsequent [`Self::advance`] ticks.
    pub fn on_cell_blocked(&mut self, changed: NavCell) {
        if !self.bounds.contains(changed) {
            return;
        }
        if let Some(&old_d) = self.distances.get(&changed) {
            self.clear_queue.insert(
                OpenEntry {
                    dist: old_d,
                    y: changed.y,
                    x: changed.x,
                },
                (),
            );
        }
    }

    /// Notifies the field that `changed` opened or became cheaper.
    /// Computes its immediate best distance from already-solved outgoing neighbors
    /// and enqueues it (plus its outgoing neighbors if they can now improve through it).
    pub fn on_cell_opened<D: Domain>(&mut self, domain: &D, changed: NavCell) {
        if !self.bounds.contains(changed) {
            return;
        }
        if changed == self.goal {
            self.distances.insert(changed, 0);
            self.open_queue.insert(
                OpenEntry {
                    dist: 0,
                    y: changed.y,
                    x: changed.x,
                },
                (),
            );
            return;
        }
        let mut neighbors = Vec::with_capacity(8);
        domain.neighbors(changed, &mut neighbors);
        let mut best: Option<u32> = None;
        for (next, cost) in neighbors {
            if let Some(&d) = self.distances.get(&next) {
                let cand = d.saturating_add(u32::from(cost));
                best = Some(best.map_or(cand, |b| b.min(cand)));
            }
        }
        if let Some(d) = best {
            let improves = self.distances.get(&changed).is_none_or(|&old| d < old);
            if improves {
                self.distances.insert(changed, d);
                self.open_queue.insert(
                    OpenEntry {
                        dist: d,
                        y: changed.y,
                        x: changed.x,
                    },
                    (),
                );
            }
        }
    }

    /// Advances clearing and expansion by at most `budget` cell visits.
    /// Drains `clear_queue` completely in strictly increasing `(old_dist, y, x)`
    /// order before popping from `open_queue`, so stale distances never leak.
    /// Returns the number of cell visits spent (`<= budget`).
    pub fn advance<D: Domain>(&mut self, domain: &D, budget: u32) -> u32 {
        let mut spent = 0u32;
        let mut scratch_in = Vec::with_capacity(8);
        let mut scratch_out = Vec::with_capacity(8);
        let mut scratch_adj = Vec::with_capacity(8);

        // Phase 1: localized unsupported-cell clearing in strictly increasing old_dist order.
        while spent < budget {
            let Some(entry) = pop_first_entry(&mut self.clear_queue) else {
                break;
            };
            let cell = NavCell::new(entry.x, entry.y);
            let Some(&cur_dist) = self.distances.get(&cell) else {
                continue;
            };
            if cur_dist != entry.dist {
                continue;
            }
            spent += 1;

            // A cell (other than goal when unobstructed) stays supported iff some
            // outgoing neighbor `n` has `dist(n) + step_cost(cell, n) == cur_dist`.
            let supported = if cell == self.goal {
                // Goal is supported unless explicitly removed; treat blocked goal as unsupported if caller blocked it.
                false
            } else {
                domain.neighbors(cell, &mut scratch_out);
                scratch_out.iter().any(|&(n, cost)| {
                    self.distances
                        .get(&n)
                        .is_some_and(|&dn| dn.saturating_add(u32::from(cost)) == cur_dist)
                })
            };

            if supported {
                continue;
            }

            // Clear `cell` and inspect all cells that may have routed through `cell`
            // (including neighbors whose edge into `cell` was just severed by a solid tile).
            self.distances.remove(&cell);
            domain.incident_candidates(cell, &mut scratch_adj);
            for &pred in &scratch_adj {
                if !self.bounds.contains(pred) {
                    continue;
                }
                if let Some(&pd) = self.distances.get(&pred) {
                    if pd > cur_dist {
                        self.clear_queue.insert(
                            OpenEntry {
                                dist: pd,
                                y: pred.y,
                                x: pred.x,
                            },
                            (),
                        );
                    }
                }
            }
            // Any still-reached outgoing neighbor of `cell` is a valid boundary seed for re-expansion.
            domain.neighbors(cell, &mut scratch_out);
            for &(n, _) in &scratch_out {
                if let Some(&dn) = self.distances.get(&n) {
                    self.open_queue.insert(
                        OpenEntry {
                            dist: dn,
                            y: n.y,
                            x: n.x,
                        },
                        (),
                    );
                }
            }
            // Also seed any incident neighbor that kept its distance so Phase 2 can re-expand
            // around the severed edge into cleared cells.
            for &pred in &scratch_adj {
                if let Some(&pd) = self.distances.get(&pred) {
                    if pd <= cur_dist {
                        self.open_queue.insert(
                            OpenEntry {
                                dist: pd,
                                y: pred.y,
                                x: pred.x,
                            },
                            (),
                        );
                    }
                }
            }
        }

        if !self.clear_queue.is_empty() {
            return spent;
        }

        // Phase 2: bounded Dijkstra expansion backward from `goal` / boundary seeds.
        while spent < budget {
            let Some(entry) = pop_first_entry(&mut self.open_queue) else {
                break;
            };
            let cell = NavCell::new(entry.x, entry.y);
            let Some(&cur_dist) = self.distances.get(&cell) else {
                continue;
            };
            if cur_dist != entry.dist {
                continue;
            }
            spent += 1;

            domain.predecessors(cell, &mut scratch_in);
            for &(pred, cost) in &scratch_in {
                if cost == 0 || !self.bounds.contains(pred) {
                    continue;
                }
                let cand = cur_dist.saturating_add(u32::from(cost));
                if self.distances.get(&pred).is_none_or(|&old| cand < old) {
                    self.distances.insert(pred, cand);
                    self.open_queue.insert(
                        OpenEntry {
                            dist: cand,
                            y: pred.y,
                            x: pred.x,
                        },
                        (),
                    );
                }
            }
        }

        spent
    }
}

fn pop_first_entry(map: &mut PagedMap<OpenEntry, ()>) -> Option<OpenEntry> {
    let first = map.iter().next().map(|(k, _)| *k)?;
    map.remove(&first);
    Some(first)
}
