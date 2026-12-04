use crate::domain::{Domain, NavCell};
use exact_game_data::{KeyMap, OrderedSet};

/// Outcome of a budgeted deterministic search (`LLP 1183.008.005` N2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathResult {
    Found {
        cells: Vec<NavCell>,
        cost: u32,
        expanded: u32,
    },
    /// Every reachable cell was expanded; no path exists.
    Closed { expanded: u32 },
    /// Budget ran out before concluding (strictly distinct from `Closed`).
    Spent { expanded: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OpenNode {
    f: u64,
    h: u64,
    y: i32,
    x: i32,
}

impl Ord for OpenNode {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.f
            .cmp(&other.f)
            .then(self.h.cmp(&other.h))
            .then(self.y.cmp(&other.y))
            .then(self.x.cmp(&other.x))
    }
}

impl PartialOrd for OpenNode {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Deterministic best-first search ordered strictly by `(f_cost, h_cost, y, x)`.
/// Uses `KeyMap` and `OrderedSet` (zero `BTreeMap`/`HashMap`, zero floats).
pub fn find_path<D: Domain>(domain: &D, from: NavCell, to: NavCell, budget: u32) -> PathResult {
    let (res, _) = find_path_with_closed(domain, from, to, budget);
    res
}

pub(crate) fn find_path_with_closed<D: Domain>(
    domain: &D,
    from: NavCell,
    to: NavCell,
    budget: u32,
) -> (PathResult, Vec<NavCell>) {
    let bounds = domain.bounds();
    if bounds.is_empty() || !bounds.contains(from) || !bounds.contains(to) {
        return (PathResult::Closed { expanded: 0 }, Vec::new());
    }
    if from == to {
        return (
            PathResult::Found {
                cells: vec![from],
                cost: 0,
                expanded: 0,
            },
            vec![from],
        );
    }

    let mut open: OrderedSet<OpenNode> = OrderedSet::new();
    let mut g_score: KeyMap<u64, u64> = KeyMap::new();
    let mut came_from: KeyMap<u64, NavCell> = KeyMap::new();
    let mut closed_cells = Vec::new();
    let mut neighbors = Vec::with_capacity(8);

    let h0 = u64::from(domain.heuristic(from, to));
    g_score.set(from.pack(), 0);
    open.insert(OpenNode {
        f: h0,
        h: h0,
        y: from.y,
        x: from.x,
    });

    let mut expanded = 0u32;
    while let Some(node) = pop_min(&mut open) {
        let cur = NavCell::new(node.x, node.y);
        let cur_key = cur.pack();
        let cur_g = match g_score.get(cur_key) {
            Some(&g) => g,
            None => continue,
        };
        let cur_h = u64::from(domain.heuristic(cur, to));
        if cur_g.saturating_add(cur_h) != node.f {
            // Stale entry superseded by a strictly cheaper path.
            continue;
        }
        if cur == to {
            let mut cells = vec![cur];
            let mut walk = cur;
            while let Some(&prev) = came_from.get(walk.pack()) {
                cells.push(prev);
                walk = prev;
                if walk == from {
                    break;
                }
            }
            cells.reverse();
            return (
                PathResult::Found {
                    cells,
                    cost: cur_g.min(u64::from(u32::MAX)) as u32,
                    expanded,
                },
                closed_cells,
            );
        }
        if expanded >= budget {
            return (PathResult::Spent { expanded }, closed_cells);
        }
        expanded += 1;
        closed_cells.push(cur);

        domain.neighbors(cur, &mut neighbors);
        for &(next, step) in &neighbors {
            if step == 0 || !bounds.contains(next) {
                continue;
            }
            let tentative_g = cur_g.saturating_add(u64::from(step));
            let next_key = next.pack();
            if g_score.get(next_key).is_none_or(|&best| tentative_g < best) {
                g_score.set(next_key, tentative_g);
                came_from.set(next_key, cur);
                let h = u64::from(domain.heuristic(next, to));
                open.insert(OpenNode {
                    f: tentative_g.saturating_add(h),
                    h,
                    y: next.y,
                    x: next.x,
                });
            }
        }
    }

    (PathResult::Closed { expanded }, closed_cells)
}

fn pop_min(set: &mut OrderedSet<OpenNode>) -> Option<OpenNode> {
    let first = set.iter().next().copied()?;
    set.remove(&first);
    Some(first)
}
