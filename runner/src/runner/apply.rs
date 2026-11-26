use super::*;

impl<D: DataSource> Runner<D> {
    pub(super) fn apply(
        &mut self,
        mut ops: Vec<exact_kernel::Op>,
    ) -> Result<CommitReceipt, RunnerError> {
        let _roles = self.bind_roles(); // Its own (LLP 1121 stage 5).
        let change = self.router_change()?;
        // Keep the queued colours in the runner until this batch marks them.
        let prefix_len = self.reorder_ops.len();
        if prefix_len != 0 {
            self.reorder_ops.append(&mut ops);
            ops = std::mem::take(&mut self.reorder_ops);
        }
        #[cfg(exact_native)]
        if let Err(error) = self.check_dialog_commands(&ops, false) {
            self.restore_reorder_prefix(ops, prefix_len);
            return Err(error);
        }
        let live_undo = self.prepare_live_times(&mut ops);
        let axes = self.prepare_text_axes(&ops);
        let batch = self.batch + 1;
        let (language, direction) = self.document_facts();
        // A refused batch drops the reveals its own turn queued.
        let shown = std::mem::take(&mut self.shown);
        let restore = |runner: &mut Self, ops| {
            live_undo.restore(&mut runner.live_times);
            runner.notes.clear();
            runner.restore_reorder_prefix(ops, prefix_len);
        };
        #[cfg(test)]
        if let Err(error) = self.refusal_checkpoint("apply") {
            restore(self, ops);
            return Err(error);
        }
        let mut receipt =
            match self
                .kernel
                .apply_document(0, batch, &ops, Some((&language, direction)))
            {
                Ok(receipt) => receipt,
                Err(e) => {
                    restore(self, ops);
                    return Err(e.into());
                }
            };
        self.batch = batch;
        if prefix_len != 0 {
            self.reorder_kept = Default::default();
        }
        let renewed = self.settle_shown(shown, &mut receipt);
        self.tally(&ops, &receipt.touched);
        for note in std::mem::take(&mut self.notes) {
            self.log(note);
        }
        let arena = self.kernel.arena();
        receipt.renewed = renewed
            .into_iter()
            .filter_map(|view| arena.key_of(view))
            .collect();
        // Forget destroyed views once they outnumber the live ones (a
        // detached kernel holds none, and its runner asks for none).
        if !self.kernel.is_detached() && self.ids.remembered() > 2 * self.kernel.live_count() + 256
        {
            let kernel = &self.kernel;
            self.ids.retain(|view| kernel.node(view).is_some());
        }
        let cleanup = self.reconcile_reorder()?;
        if !cleanup.is_empty() {
            self.batch += 1;
            let tail = self.kernel.apply(0, self.batch, &cleanup)?;
            self.tally(&cleanup, &tail.touched);
            take_tail(&mut receipt, tail);
        }
        // The font rows' presented values (LLP 1019 §13 D10).
        if let Some(tail) = self.settle_text_axes(axes, &receipt)? {
            take_tail(&mut receipt, tail);
        }
        self.commit_router(change);
        self.retire_holds();
        Ok(receipt)
    }

    #[cold]
    fn restore_reorder_prefix(&mut self, mut ops: Vec<exact_kernel::Op>, prefix_len: usize) {
        if prefix_len != 0 {
            ops.truncate(prefix_len);
            self.reorder_ops = ops;
        }
    }
}

/// One receipt for a commit and the one that followed it in the same apply.
pub(super) fn take_tail(receipt: &mut CommitReceipt, tail: CommitReceipt) {
    receipt.batch = tail.batch;
    receipt.epoch = tail.epoch;
    for key in tail.touched {
        if !receipt.created.contains(&key) && !receipt.touched.contains(&key) {
            receipt.touched.push(key);
        }
    }
    receipt.layout_invalidated |= tail.layout_invalidated;
}
