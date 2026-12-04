//! Row pairs (LLP 1078): with pairing on ([`crate::Runner::set_row_pairing`]),
//! a list destroys a retiring row and builds an entering one exactly as with
//! it off, and names which destroyed row root the built row root may take
//! its views from. A host that keeps views moves them; one that does not
//! sees the same revision as with pairing off.
//!
//! A pair is offered only where today's rule would rebind ([`Reuse`]): the
//! retiring row admits a rebind, and which retiring row goes with which built
//! one is the rebind's choice ([`super::reuse::take_spare`]). It is emitted
//! only when the two subtrees have the same shape: the same plan site at
//! every node, the same arm of every `if`, the same count of rows in every
//! `for`, in the same order. Equal sites give equal node kinds, and a row's
//! kernel subtree is its instance tree flattened, so a host can pair the
//! descendants by walking both in order. The comparison visits each node of
//! the two rows once, and only rows built in this update.
use super::reuse::{steer, Reuse};
use super::*;

/// What a list does with a row leaving its window (LLP 1078): destroy it, rebind it to the
/// item the window needs next ([`crate::Runner::set_row_reuse`]), or destroy it and name the
/// built row that may take its views ([`crate::Runner::set_row_pairing`]). Rebinding wins
/// when both are on. One byte, as the rebind switch alone was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowPolicy(u8);

impl RowPolicy {
    /// Neither: every retiring row is destroyed and every needed one built.
    pub const NONE: Self = Self(0);
    const REBIND: u8 = 1;
    const PAIR: u8 = 2;

    /// The policy with rebinding on or off.
    pub fn rebinding(self, on: bool) -> Self {
        Self(if on {
            self.0 | Self::REBIND
        } else {
            self.0 & !Self::REBIND
        })
    }

    /// The policy with pairing on or off.
    pub fn pairing(self, on: bool) -> Self {
        Self(if on {
            self.0 | Self::PAIR
        } else {
            self.0 & !Self::PAIR
        })
    }

    /// Whether retiring rows are rebound.
    pub fn rebinds(self) -> bool {
        self.0 & Self::REBIND != 0
    }

    /// Whether retiring rows are paired: pairing on and rebinding off.
    pub fn pairs(self) -> bool {
        self.0 == Self::PAIR
    }

    /// The byte, for the canonical encoding: `0` and `1` as the rebind switch was.
    pub fn bits(self) -> u8 {
        self.0
    }
}

impl Collection {
    /// Whether this update pairs: rows of a list today's rule could rebind,
    /// pairing on and rebinding off, in a kernel that keeps what it is sent.
    pub(super) fn pairing(&self, u: &Update<'_>) -> bool {
        self.reuse.is_some() && u.reuse.pairs() && !u.discard
    }

    /// Pair the rows built in this update (`built`, their places in
    /// [`Self::mounted`], in the order they were built) with the `retiring`
    /// rows this update destroys: each takes the latest retiring row whose
    /// item steers the arms as its own does, else the latest, as a rebind
    /// would; a pair is kept when the two rows have the same shape. Each pair
    /// goes into [`Update::renewed`] as the retiring row's wrapper and then the
    /// built row's, for the lists entry's commit to take out and record.
    pub(super) fn pair(&self, u: &mut Update<'_>, built: &[usize], retiring: &[Mounted]) {
        let Some(reuse) = self.reuse.as_deref() else {
            return;
        };
        let mut spares: Vec<&Mounted> = retiring
            .iter()
            .filter(|m| reuse.admits(&m.row.roots))
            .collect();
        for &at in built {
            let Some(new) = self.mounted.get(at) else {
                continue;
            };
            let want = steer(self.items.get(new.position));
            let Some(old) = spares
                .iter()
                .rposition(|m| steer(m.row.frame.item.as_ref()) == want)
                .or(spares.len().checked_sub(1))
                .map(|i| spares.remove(i))
            else {
                return;
            };
            let mut visited = 0;
            let same = same_shape(reuse, &old.row.roots, &new.row.roots, &mut visited);
            #[cfg(any(test, debug_assertions))]
            reuse.steps.set(reuse.steps.get() + visited);
            if same {
                u.renewed.extend([old.wrapper, new.wrapper]);
            }
        }
    }

    /// Steps this list's pair comparisons took; development builds count.
    #[cfg(any(test, debug_assertions))]
    pub(crate) fn pair_steps(&self) -> usize {
        self.reuse.as_deref().map_or(0, |r| r.steps.get())
    }
}

/// Whether two rows' children have the same shape: one walk of both, in
/// order, stopping at the first difference. `visited` counts the nodes.
fn same_shape(reuse: &Reuse, a: &[Child], b: &[Child], visited: &mut usize) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (Child::Node(m), Child::Node(n)) => {
                *visited += 1;
                m.node == n.node
                    && m.collection().is_none()
                    && n.collection().is_none()
                    && !reuse.refuses(m.node)
                    && same_shape(reuse, &m.children, &n.children, visited)
            }
            (Child::Region(p), Child::Region(q)) => match (&p.active, &q.active) {
                (
                    Active::Arm {
                        arm: x, roots: a, ..
                    },
                    Active::Arm {
                        arm: y, roots: b, ..
                    },
                ) => x == y && same_shape(reuse, a, b, visited),
                (Active::Rows { rows: a, .. }, Active::Rows { rows: b, .. }) => {
                    a.len() == b.len()
                        && a.iter()
                            .zip(b)
                            .all(|(x, y)| same_shape(reuse, &x.roots, &y.roots, visited))
                }
                _ => false,
            },
            _ => false,
        })
}
