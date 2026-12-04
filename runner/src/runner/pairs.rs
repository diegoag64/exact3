//! Row pairs on their way from a list's update to the commit's record beside its receipt
//! ([`Runner::set_row_pairing`]; LLP 1078). Only the lists entry's commits take and record
//! them, so a plan with no list links none of this.
use super::*;
use crate::instance::collection::pair::RowPolicy;
use exact_kernel::NodeKey;

/// Each retiring row's wrapper by the key it had before the commit that destroys it, and the
/// built row's view.
pub(super) type Held = Vec<(NodeKey, ViewId)>;

impl<D: DataSource> Runner<D> {
    /// Rebind a list row that leaves the window to the item the window
    /// needs next, instead of destroying it and building one (LLP 1078; off
    /// by default). The receipts name every view of a rebound row
    /// `renewed`: a host that turns this on resets what it keeps by view
    /// for each of them, as for a new one.
    pub fn set_row_reuse(&mut self, on: bool) {
        self.reuse = self.reuse.rebinding(on);
    }

    /// Destroy a list row that leaves the window and build the one the window needs, as with
    /// this off, and record beside the commit's receipt which destroyed row root the built row
    /// root may take its views from ([`exact_kernel::Kernel::replaced_since`]; LLP 1078; off by
    /// default). Only rows today's rule could rebind are paired, and only when the two subtrees
    /// have the same shape. With row reuse on as well, rows are rebound and none is paired.
    pub fn set_row_pairing(&mut self, on: bool) {
        self.reuse = self.reuse.pairing(on);
    }

    /// The steps row pairs' shape comparisons took in the lists mounted now, a node of one row
    /// beside its place in the other: development builds count.
    #[cfg(any(test, debug_assertions))]
    pub fn row_pair_steps(&self) -> usize {
        let (Some(lists), Some(tree)) = (self.links.lists, self.tree.as_ref()) else {
            return 0;
        };
        (self.collection_data().into_iter())
            .filter_map(|(view, ..)| lists.mounted_collection(tree, view))
            .map(|c| c.pair_steps())
            .sum()
    }

    /// The row policy, pairing once the publisher of row pairs made the kernel's ring and
    /// asked it for them (`exact_engine_host::ROW_PAIRS`): a host turns pairing on by
    /// installing it, and a host that publishes ordinary receipts holds no ring. Rebinding,
    /// where a host sets it, still wins.
    pub(super) fn row_policy(&self) -> RowPolicy {
        match self.kernel.pairs_asked() {
            true => self.reuse.pairing(true),
            false => self.reuse,
        }
    }

    /// Take the pairs the updates since the last commit made out of the views they renewed,
    /// each retiring row by its key while it is still live.
    pub(super) fn take_pairs(&mut self, held: &mut Held) {
        self.reuse = self.row_policy();
        if !self.reuse.pairs() || self.renewed.is_empty() {
            return;
        }
        let arena = self.kernel.arena();
        let pairs = self.renewed.chunks_exact(2);
        held.extend(pairs.filter_map(|p| Some((arena.key_of(p[0])?, p[1]))));
        self.renewed.clear();
    }

    /// Record the held pairs beside the commit just made: those whose retiring row it
    /// destroyed and whose built row it created.
    pub(super) fn record_pairs(&mut self, held: Held) {
        if held.is_empty() {
            return;
        }
        let arena = self.kernel.arena();
        let pairs: Vec<_> = (held.into_iter())
            .filter_map(|(from, to)| Some((from, arena.key_of(to)?)))
            .collect();
        self.kernel.replace(&pairs);
    }
}

#[cfg(test)]
#[path = "pairs_tests.rs"]
mod tests;
