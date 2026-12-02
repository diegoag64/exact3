//! A registry's selection checked against every code unit a plan runs.
use super::*;

impl<S: Answering> SelectedLinks<S> {
    /// [`Links::check`] of the registry's selection: a selected router stands for the
    /// runner's, which construction resolves from it.
    pub fn check(&self, units: &(impl exact_runner::uses::Units + ?Sized)) -> Result<(), String> {
        let router = self.router.map(|_| standing_router as _);
        self.runner.check_units(router, units)
    }
}

/// What a check of links holds for a selected router: the check reads only whether one is
/// selected. Naming the runner's router there would link it into every product whose
/// registry is filled at run time, with routes or none. Construction never calls this.
#[inline]
pub(super) fn standing_router(_: &Plan) -> Result<Option<Box<dyn Routing>>, RunnerError> {
    Err(RunnerError::Router(
        "a check's stand-in for the selected router builds none; construct the engine".into(),
    ))
}
