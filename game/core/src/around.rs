//! An advance with a hook around each tick (LLP 1183.008.000 W2): a host that records
//! each tick, or supplies it, advances as one that does neither, and presents the same.
use super::Sim;
use crate::present::{PresentReport, Settings};
use crate::view::View;

impl Sim {
    /// As [`Sim::advance_views`], calling `around` with the simulation before each tick
    /// (`false`) and after it (`true`): it runs the ticks one at a time and presents the
    /// last two, as `advance_views` does. A tick a pause holds back is not run, nor
    /// presented. When `around` answers `false` the advance stops there, and presents
    /// what ran since its last present, or the world as it is when nothing was presented.
    /// Both advances use one generic body; an untaped advance gives it a no-op hook.
    pub fn advance_around(
        &mut self,
        views: &mut [&mut View],
        n: u64,
        settings: &Settings,
        each: &mut dyn FnMut(&Sim, &mut [&mut View]),
        around: &mut impl FnMut(&mut Sim, bool) -> bool,
    ) -> PresentReport {
        self.advance_body(views, n, settings, each, around)
    }
}
