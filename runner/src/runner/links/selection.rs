//! The origin path's check of a registry's selection: generic, so only a crate that calls it
//! compiles it.
use super::*;

impl<D: DataSource> RunnerSelection<D> {
    /// [`RunnerLinks::check_units`] of these links, `router` standing for theirs.
    pub fn check_units(
        &self,
        router: RouterLink,
        units: &(impl crate::uses::Units + ?Sized),
    ) -> Result<(), String> {
        RunnerLinks {
            router,
            ..self.links
        }
        .check_units(units)
    }
}
