//! The origin engine whose text the host's styled platform measures, over the product's typed
//! registry.
use super::*;
use exact_engine_interim::SelectedLinks;

impl Collecting {
    /// [`Collecting::new`] with the host's styled measurer and the product's typed registry,
    /// as [`Calling::from_styled_plan_selected`] constructs: the same check of the links on
    /// the collection plan first. Inlined into the host, so its constant links decide the
    /// runner's entries where they are formed.
    #[inline(always)]
    pub fn from_styled_selected<const INPUTS: bool>(
        envelope: &[u8],
        session: u64,
        platform: Box<dyn StyledPlatform>,
        viewport: Viewport,
        links: SelectedLinks<OriginSource>,
        origin: Origin,
    ) -> Result<Self, String> {
        let inner = |plan: Plan, opened: &CollectionPlan| {
            // The inner plan's check reads no write argument: the collection plan's reads each.
            links.check(opened)?;
            Calling::from_styled_plan_selected::<INPUTS>(
                &plan.encode(),
                session,
                platform,
                viewport,
                links,
            )
        };
        Self::opened(envelope, session, viewport, origin, inner)
    }
}

#[cfg(test)]
#[path = "styled_tests.rs"]
mod tests;
