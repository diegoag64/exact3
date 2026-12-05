//! Checked routing metadata shared by the independent boots of a publication.

use super::{Plan, RouterMeta, RouterMetadata, RouterSession, Routing, RunnerError};
use std::sync::Arc;

/// A publication's immutable routing metadata, bound to the program it checks.
pub struct RouterContext {
    pub(in crate::runner) program: crate::Program,
    metadata: Option<Arc<RouterMetadata>>,
}

impl RouterContext {
    /// Check the plan's routing metadata once for any number of fresh boots.
    pub fn new(plan: Plan) -> Result<Self, RunnerError> {
        Self::with_work(
            plan,
            #[cfg(debug_assertions)]
            None,
        )
    }

    /// Count work only for a publication that requests observations.
    #[cfg(debug_assertions)]
    pub fn observed(plan: Plan, work: &RouterWork) -> Result<Self, RunnerError> {
        Self::with_work(plan, Some(work))
    }

    fn with_work(
        plan: Plan,
        #[cfg(debug_assertions)] work: Option<&RouterWork>,
    ) -> Result<Self, RunnerError> {
        let metadata = RouterMetadata::from_plan_with_work(
            &plan,
            true,
            #[cfg(debug_assertions)]
            work,
        )?
        .map(Arc::new);
        Ok(Self {
            program: plan.into(),
            metadata,
        })
    }

    /// Create an independent session over the checked metadata.
    pub fn session(&self) -> Option<Box<dyn Routing>> {
        self.metadata
            .as_ref()
            .map(|metadata| RouterSession::boxed(RouterMeta::Shared(Arc::clone(metadata))))
    }
}

/// Development observations owned by one publication.
#[cfg(debug_assertions)]
#[derive(Default)]
pub struct RouterWork {
    pub(super) metadata: std::sync::atomic::AtomicUsize,
    pub(super) table: Arc<exact_route::TableWork>,
}

#[cfg(debug_assertions)]
impl RouterWork {
    /// Metadata constructions, table checks, and index and matching visits.
    pub fn counts(&self) -> (usize, usize, usize) {
        let (checks, visits) = self.table.counts();
        (
            self.metadata.load(std::sync::atomic::Ordering::Relaxed),
            checks,
            visits,
        )
    }
}
