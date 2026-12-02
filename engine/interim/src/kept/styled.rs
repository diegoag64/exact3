//! The keeping engine whose text the host's styled platform measures.
use super::*;

impl<T: 'static, const CLOCK: bool, const SHOWN: bool> Interim<KeptDeclared<T, CLOCK, SHOWN>>
where
    KeptDeclared<T, CLOCK, SHOWN>: Answering,
{
    /// [`Interim::from_kept_selected`] whose text the host's styled platform measures, as
    /// [`Calling::from_styled_plan_selected`] does: it receives every resolved run and paragraph
    /// fact. Inlined for the same reason. The host selects the input handler from its plan, as
    /// on the styled captured path.
    #[inline(always)]
    pub fn from_kept_styled_selected<const INPUTS: bool>(
        plan: &[u8],
        session: u64,
        platform: Box<dyn StyledPlatform>,
        viewport: Viewport,
        links: SelectedLinks<KeptDeclared<T, CLOCK, SHOWN>>,
    ) -> Result<Self, String> {
        let platform: std::rc::Rc<dyn StyledPlatform> = platform.into();
        let plan = Plan::decode(plan).map_err(|e| e.to_string())?;
        Self::planned(
            plan,
            session,
            Box::new(move || Box::new(host::StyledMeasure(platform.clone()))),
            viewport,
            links,
            Self::select_input::<INPUTS>(Self::host_input::<INPUTS>()),
        )
    }
}
