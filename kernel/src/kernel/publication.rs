//! Bounded layout candidates for independent scene readers. Expiry requires a fresh walk.
use super::*;

#[derive(Debug, Default)]
pub(super) struct Publication {
    serial: u64,
    pub(super) commit_floor: u64,
    layouts: VecDeque<(u64, Vec<NodeKey>)>,
}
impl Publication {
    pub(super) fn record(&mut self, receipt: &LayoutReceipt) {
        if receipt.updated.is_empty() && receipt.changed.is_empty() {
            return;
        }
        self.serial += 1;
        if self.layouts.len() == RECEIPT_RING {
            self.layouts.pop_front();
        }
        let mut keys = receipt.updated.clone();
        keys.extend(&receipt.changed);
        self.layouts.push_back((self.serial, keys));
    }
}
impl Kernel {
    /// Whether ordinary layout has unsettled inputs. This is conservative across roots
    /// and host blocks; paint-only exports do not dirty the layout projection.
    pub fn needs_layout(&self, root: ViewId, offer: Offer) -> Result<bool, KernelError> {
        let slot = self.layout_root_slot(root, offer)?;
        let Some(tree) = self.layout.as_deref().and_then(LayoutMirror::tree_ref) else {
            return Ok(true);
        };
        let Some(node) = self.arena.taffy(slot) else { return Ok(true) };
        Ok(!self.arena.layout_dirty.is_empty()
            || self.symbols_pending()
            || tree.has_presented_height()
            || tree.last_offer(node) != Some(offer)
            || tree.is_dirty(node)
            || self.arena.env().with_viewport(offer) != *self.arena.env())
    }
    /// Last retained layout publication. Unchanged layout passes do not advance it.
    pub fn publication_serial(&self) -> u64 {
        self.publication.serial
    }

    /// Commit receipts newer than `epoch`, without decoding older receipts. `None`
    /// means coverage expired; rebuild from the settled kernel before advancing a reader.
    pub fn receipts_since(&self, epoch: u64) -> Option<impl Iterator<Item = CommitReceipt> + '_> {
        if epoch > self.epoch
            || epoch < self.publication.commit_floor
            || (epoch < self.epoch && self.receipts.is_empty())
        {
            return None;
        }
        Some(
            self.receipts
                .iter()
                .filter(move |r| r.epoch() > epoch)
                .map(RetainedReceipt::receipt),
        )
    }

    /// Layout candidates since a reader's serial. Several passes and roots accumulate;
    /// the keys remain generation checked. `None` requires a fresh walk.
    pub fn layouts_since(&self, serial: u64) -> Option<impl Iterator<Item = NodeKey> + '_> {
        if serial > self.publication.serial
            || self
                .publication
                .layouts
                .front()
                .is_some_and(|r| r.0 > serial + 1)
        {
            return None;
        }
        Some(
            self.publication
                .layouts
                .iter()
                .filter(move |r| r.0 > serial)
                .flat_map(|r| r.1.iter().copied()),
        )
    }
}
