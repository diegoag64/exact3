/// The selected stack of a tabbed router, at the same commit as its retained visits.
#[derive(Clone, Copy, Debug)]
pub struct PresentedStack<'a> {
    /// The tab's declared root route, using the same one-based identity as `Entry::route`.
    pub route: u32,
    /// Visit identities in the selected stack, root first.
    pub visits: &'a [u64],
    /// The first visit in each retained tab stack.
    pub roots: &'a std::collections::BTreeSet<u64>,
}

impl crate::Entry {
    /// In a tabbed router's revision, a nonzero `presented_stack` names the selected
    /// stack and `order` orders its rows. A zero marks a retained, unpresented visit.
    /// Untabbed routers use zero throughout and group entries by their explicit outlet.
    pub fn stack(&self) -> Option<u32> {
        (self.presented_stack != 0).then_some(self.presented_stack)
    }

    pub(crate) fn with_selection(mut self, selection: Option<PresentedStack<'_>>) -> Self {
        if let Some(stack) = selection {
            self.order = 0;
            if let Some(order) = stack.visits.iter().position(|visit| *visit == self.visit) {
                self.presented_stack = stack.route;
                self.order = order as u32;
            }
        }
        self
    }
}
