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

    pub(crate) fn with_selection(
        self,
        selection: Option<PresentedStack<'_>>,
    ) -> crate::Refused<Self> {
        self.select(selection, || {})
    }

    #[inline(always)]
    fn select(
        mut self,
        selection: Option<PresentedStack<'_>>,
        mut compared: impl FnMut(),
    ) -> crate::Refused<Self> {
        if let Some(stack) = selection {
            self.order = 0;
            if let Some(order) = stack.visits.iter().position(|visit| {
                compared();
                *visit == self.visit
            }) {
                self.presented_stack = stack.route;
                self.order = crate::entry_order(order)?;
            }
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, time::Instant};

    #[test]
    #[ignore = "Return's matched-stack reader searches the selected visits for each retained visit"]
    fn selection_comparisons_for_return_scale_with_retained_visits() {
        let mut readings = Vec::new();
        for count in [8_u64, 64] {
            let visits = (1..=count).collect::<Vec<_>>();
            let roots = BTreeSet::from([1]);
            let selected = PresentedStack { route: 1, visits: &visits, roots: &roots };
            let mut comparisons = 0;
            let start = Instant::now();
            // The matched-stack reader calls Entry::with_selection for each retained visit.
            for (order, &visit) in visits.iter().enumerate() {
                let entry = crate::Entry::new(visit, 1, 0, order as u32, 0, 1)
                    .select(Some(selected), || comparisons += 1)
                    .unwrap();
                assert_eq!((entry.stack(), entry.order), (Some(1), order as u32));
            }
            eprintln!(
                "{count} retained visits: {comparisons} selection comparisons in {:?}",
                start.elapsed()
            );
            readings.push((count, comparisons));
        }
        assert!(
            readings.iter().all(|&(visits, comparisons)| comparisons <= 2 * visits),
            "one Return spends at most two selection comparisons per retained visit: {readings:?}"
        );
    }
}
