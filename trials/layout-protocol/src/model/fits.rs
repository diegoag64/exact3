use super::{geometry::*, *};

pub(super) fn first_alternative(node: &Node) -> Result<&Node, Diagnostic> {
    node.children.first().ok_or_else(|| {
        Diagnostic::at(
            node,
            "fits-requires-alternative",
            "supply at least one alternative",
        )
    })
}

impl<'tree> Pass<'tree, '_> {
    fn choose_fit(
        &mut self,
        node: &'tree Node,
        offer: Offer,
    ) -> Result<Option<&'tree Node>, Diagnostic> {
        let [inline, block] = offer.ranges();
        for child in &node.children {
            #[cfg(debug_assertions)]
            {
                self.work.node(node).child_visits += 1;
            }
            let context = offer.context;
            let mut width = inline.upper;
            if let Some(bound) = width {
                let minimum =
                    self.child_answer(child, Axis::Inline, Kind::Minimum, None, context)?;
                if finite(child, minimum)? > bound {
                    continue;
                }
            }
            if let Some(bound) = block.upper {
                if width.is_none() {
                    let ideal =
                        self.child_answer(child, Axis::Inline, Kind::Ideal, None, context)?;
                    width = Some(inline.clamp(finite(child, ideal)?));
                }
                let minimum =
                    self.child_answer(child, Axis::Block, Kind::Minimum, width, context)?;
                if finite(child, minimum)? > bound {
                    continue;
                }
            }
            return Ok(Some(child));
        }
        Ok(None)
    }

    pub(super) fn measure_fits(
        &mut self,
        node: &'tree Node,
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        let first = first_alternative(node)?;
        let offer = Offer {
            context: offer.child_context(),
            ..offer
        };
        let choice = if phase == Phase::Dry(Selection::Intrinsic) {
            Some(first)
        } else {
            let choice = self.choose_fit(node, offer)?;
            #[cfg(all(test, debug_assertions))]
            if self.repeat_child_question {
                self.choose_fit(node, offer)?;
            }
            choice
        };
        let mut marks = Vec::new();
        if choice.is_none() && self.mode == Mode::Development {
            marks.push(Diagnostic::at(
                node,
                "fits-overflow",
                "add an alternative whose minima fit the offer or enlarge the offer",
            ));
        }
        let child =
            choice.unwrap_or_else(|| node.children.last().expect("at least one alternative"));
        let placed = self.place(child, offer, [0; 2], phase)?;
        self.finish(node, phase, placed.layout.size, vec![placed], [0; 2], marks)
    }
}
