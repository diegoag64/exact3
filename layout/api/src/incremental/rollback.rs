//! Completing a turn a bounded group of undo records or release edges at a time.
use super::{TxnEnd, TxnUndo};
use crate::*;

impl LayoutJob {
    /// Each unit discards up to 32 records. Poll until the committed turn is closed.
    #[must_use]
    pub fn commit_txn(&mut self, budget: &mut Budget) -> bool {
        if !self.state.txn.active {
            return true;
        }
        assert!(
            !self.state.txn.validating,
            "abandoned revalidation requires rollback"
        );
        assert!(matches!(self.state.txn.ending, None | Some(TxnEnd::Commit)));
        self.state.txn.ending = Some(TxnEnd::Commit);
        while budget.charge(1) {
            for _ in 0..32 {
                // A turn that asked for no layout after an edit retired one.
                if self.retire_one(true) {
                    continue;
                }
                if let Some(key) = self.state.txn.removed_on_commit.pop() {
                    self.state.caches.remove(&key);
                    if let Some((s, _, f)) = self.state.accepted_roots.remove(&key) {
                        self.state.arena.release_space(s);
                        self.state.arena.release(f);
                    }
                    self.set_patched(key, None);
                } else if let Some(item) = self.state.txn.undo.pop() {
                    item.release(&self.state.arena);
                } else if self.state.txn.dirty.pop().is_some() {
                    // A box of an edit no layout was asked for.
                } else if !self
                    .tree
                    .leaves
                    .as_mut()
                    .is_some_and(|table| table.retire_saved())
                {
                    if self.drain_releases(RELEASE_PER_CHARGE) == 0 {
                        self.finish_end();
                        return true;
                    }
                    break;
                }
            }
        }
        false
    }

    fn finish_end(&mut self) {
        if let Some(removed) = &mut self.tree.removed {
            removed.clear();
        }
        self.clear_txn();
    }

    /// A suspended rollback resumes at its next undo record. Epochs remain monotone.
    #[must_use]
    pub fn rollback_txn(&mut self, budget: &mut Budget) -> Option<usize> {
        if !self.state.txn.active {
            return Some(0);
        }
        let replayed = match self.state.txn.ending {
            Some(TxnEnd::Rollback(count)) => count,
            Some(TxnEnd::Commit) => panic!("commit in progress"),
            None => {
                self.cancel();
                self.state.txn.retired.clear();
                let count = self.state.txn.undo.len();
                self.state.txn.ending = Some(TxnEnd::Rollback(count));
                count
            }
        };
        while budget.charge(1) {
            for _ in 0..32 {
                // A removed box's children are restored 64 a record, before it is.
                if let Some(TxnUndo::Remove { removed, .. }) = self.state.txn.undo.last_mut() {
                    if self.tree.restore_children(removed) {
                        continue;
                    }
                }
                if let Some(item) = self.state.txn.undo.pop() {
                    self.undo_record(item);
                } else if self.state.txn.dirty.pop().is_some() {
                    // A box the turn edited and no layout read.
                } else if self.retire_one(false) {
                    // The walks of the layouts the turn retired, dropped unread.
                } else if self.tree.calc.expressions.len() > self.state.txn.calculations {
                    self.tree.calc.expressions.pop();
                } else {
                    if self.drain_releases(RELEASE_PER_CHARGE) == 0 {
                        self.finish_end();
                        return Some(replayed);
                    }
                    break;
                }
            }
        }
        None
    }

    fn undo_record(&mut self, item: TxnUndo) {
        match item {
            TxnUndo::Insert {
                key,
                grew_slots,
                parent_epoch,
            } => {
                self.tree.undo_insert(key, grew_slots);
                self.state.bookmarks.remove(&self.state.arena, &key);
                if let Some((p, ep)) = parent_epoch {
                    if self.tree.contains(p) {
                        self.tree.set_epoch(p, ep);
                    }
                }
                self.state.caches.remove(&key);
                if let Some((s, _, f)) = self.state.accepted_roots.remove(&key) {
                    self.state.arena.release_space(s);
                    self.state.arena.release(f);
                }
            }
            TxnUndo::Fields {
                key,
                snapshot,
                parent_epoch,
            } => {
                self.tree.restore_fields(key, *snapshot);
                if let Some((p, ep)) = parent_epoch {
                    if self.tree.contains(p) {
                        self.tree.set_epoch(p, ep);
                    }
                }
            }
            TxnUndo::Epoch { key, old_epoch } => {
                if self.tree.contains(key) {
                    self.tree.set_epoch(key, old_epoch);
                }
            }
            TxnUndo::Reparent {
                key,
                old_parent,
                old_index,
                old_parent_epoch,
                new_parent,
                new_parent_epoch,
            } => {
                let mut ignored = Vec::new();
                if let (Some(op), Some(idx)) = (old_parent, old_index) {
                    self.tree.reparent_local(key, op, idx, &mut ignored);
                    if let Some(ep) = old_parent_epoch {
                        self.tree.set_epoch(op, ep);
                    }
                } else {
                    // A root before the turn: the box the turn put it under may
                    // be one whose insertion is undone next.
                    self.tree.undo_adoption(key);
                }
                if self.tree.contains(new_parent) {
                    self.tree.set_epoch(new_parent, new_parent_epoch);
                }
            }
            TxnUndo::Remove {
                removed,
                observed,
                accepted_root,
            } => {
                let key = removed.key;
                self.tree.restore_removed(*removed);
                if let Some(obs) = observed {
                    if let Some(mut cur) = self
                        .state
                        .caches
                        .cache_for(&self.state.arena, key)
                        .observed
                        .replace(obs)
                    {
                        cur.release_all(&self.state.arena);
                    }
                }
                if let Some(root) = accepted_root {
                    if let Some((s, _, f)) = self.state.accepted_roots.insert(key, root) {
                        self.state.arena.release_space(s);
                        self.state.arena.release(f);
                    }
                }
            }
            TxnUndo::Observed { key, old } => match old {
                Some(obs) => {
                    if let Some(mut cur) = self
                        .state
                        .caches
                        .cache_for(&self.state.arena, key)
                        .observed
                        .replace(obs)
                    {
                        cur.release_all(&self.state.arena);
                    }
                }
                None => {
                    if let Some(mut cur) = self.state.caches.take_observation(&key) {
                        cur.release_all(&self.state.arena);
                    }
                }
            },
            TxnUndo::AcceptedRoot { key, old } => match old {
                Some(entry) => {
                    if let Some((s, _, f)) = self.state.accepted_roots.insert(key, entry) {
                        self.state.arena.release_space(s);
                        self.state.arena.release(f);
                    }
                }
                None => {
                    if let Some((s, _, f)) = self.state.accepted_roots.remove(&key) {
                        self.state.arena.release_space(s);
                        self.state.arena.release(f);
                    }
                }
            },
            TxnUndo::PatchedLive { key, old } => self.set_patched(key, old),
            TxnUndo::AcceptedLegacy(old) => {
                if let Some(cur) = self.state.accepted.take() {
                    self.state.arena.release(cur);
                }
                self.state.accepted = old;
            }
        }
    }
}
