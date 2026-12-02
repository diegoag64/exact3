//! A registry's selection checked against every code unit a plan runs.
use super::*;

impl<S: Answering> SelectedLinks<S> {
    /// [`Links::check`] of the registry's selection: a selected router stands for the
    /// runner's, which construction resolves from it.
    pub fn check(&self, units: &(impl exact_runner::uses::Units + ?Sized)) -> Result<(), String> {
        let router = self.router.and(RunnerLinks::ALL.router);
        self.runner.check_units(router, units)
    }
}
