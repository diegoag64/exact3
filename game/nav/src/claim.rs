use crate::domain::{Domain, NavCell};
use crate::path::{find_path_with_closed, PathResult};
use exact_game_data::{KeySet, OrderedSet};

/// Declarative reachability claim checked against a domain and real `Sim` replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReachClaim {
    pub from: NavCell,
    pub to: NavCell,
    pub budget: u32,
}

/// Verdict returned by [`verify_reach`] (`LLP 1183.008.005` N5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimVerdict {
    Witnessed {
        path: Vec<NavCell>,
        cost: u32,
    },
    /// Every reachable cell was expanded without reaching `to`.
    /// `cut_cells` lists canonical `(y, x)`-sorted blocked cells bordering the closed set.
    Refuted {
        cut_cells: Vec<NavCell>,
    },
    Unknown {
        expanded: u32,
    },
    /// The geometric domain found a path, but real `Sim` replay diverged at `planned_step`.
    ModelMismatch {
        planned_step: usize,
        expected: NavCell,
        actual: NavCell,
    },
}

/// Verifies `claim` over `domain`, then replays the planned path through
/// `replay_check(path) -> Result<(), (usize, NavCell)>` (returning `Err((step, actual_cell))`
/// if the real simulation diverged from the planned path).
pub fn verify_reach<D: Domain>(
    domain: &D,
    claim: ReachClaim,
    mut replay_check: impl FnMut(&[NavCell]) -> Result<(), (usize, NavCell)>,
) -> ClaimVerdict {
    let (res, closed) = find_path_with_closed(domain, claim.from, claim.to, claim.budget);
    match res {
        PathResult::Found { cells, cost, .. } => match replay_check(&cells) {
            Ok(()) => ClaimVerdict::Witnessed { path: cells, cost },
            Err((step, actual)) => {
                let expected = cells.get(step).copied().unwrap_or(claim.to);
                ClaimVerdict::ModelMismatch {
                    planned_step: step,
                    expected,
                    actual,
                }
            }
        },
        PathResult::Spent { expanded } => ClaimVerdict::Unknown { expanded },
        PathResult::Closed { .. } => {
            let bounds = domain.bounds();
            let mut closed_set = KeySet::new();
            for &c in &closed {
                closed_set.insert(c.pack());
            }
            let mut cut: OrderedSet<NavCell> = OrderedSet::new();
            for &c in &closed {
                for &(dx, dy) in &[(0, -1), (-1, 0), (1, 0), (0, 1)] {
                    if let (Some(nx), Some(ny)) = (c.x.checked_add(dx), c.y.checked_add(dy)) {
                        let nb = NavCell::new(nx, ny);
                        if bounds.contains(nb)
                            && !closed_set.contains(nb.pack())
                            && domain.step_cost(c, nb).is_none()
                        {
                            cut.insert(nb);
                        }
                    }
                }
            }
            ClaimVerdict::Refuted {
                cut_cells: cut.iter().copied().collect(),
            }
        }
    }
}
