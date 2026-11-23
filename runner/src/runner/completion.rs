use super::*;
use std::sync::{Arc, Weak};

/// Construction authority to capture when a request or timer is issued.
/// A carrier retains it with the work, including across runner replacement.
#[derive(Clone, Debug)]
pub struct CompletionScope(Weak<()>);

/// The completion was issued by another construction. Use work from this runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaleCompletion;

impl<D: DataSource> Runner<D> {
    /// Capture the issuing runner's identity as part of an outbound binding.
    pub fn completion_scope(&self) -> CompletionScope {
        // Keep the allocation distinct without extending a live owner's lifetime.
        CompletionScope(Arc::downgrade(&self.construction))
    }

    /// Compare constructions before reading a reply, settling a turn or moving the clock.
    pub fn admit_completion(&self, scope: &CompletionScope) -> Result<(), StaleCompletion> {
        std::ptr::eq(Arc::as_ptr(&self.construction), scope.0.as_ptr())
            .then_some(())
            .ok_or(StaleCompletion)
    }

    /// Run a carrier's completion against the construction that issued it.
    /// A stale construction returns before the carrier can run its continuation.
    pub fn deliver_scoped<T>(
        &mut self,
        scope: &CompletionScope,
        complete: impl FnOnce(&mut Self) -> T,
    ) -> Result<T, StaleCompletion> {
        self.admit_completion(scope)?;
        Ok(complete(self))
    }
}
