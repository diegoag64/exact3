use crate::*;
impl Shell {
    /// The kernel validates the whole batch before publication; only success commits the tree.
    pub(crate) fn commit_kernel(&mut self, ops: &[exact_kernel::Op]) -> Result<(), String> {
        self.kernel
            .apply(0, self.turns.len() as u64 + 1, ops)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
