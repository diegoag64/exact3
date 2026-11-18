use super::{frame::inline_assignment, geometry::*, *};

pub(super) fn sizing_child<'tree>(
    node: &'tree Node,
    sizing: &[usize],
) -> Result<&'tree Node, Diagnostic> {
    match sizing {
        [index] if *index < node.children.len() => Ok(&node.children[*index]),
        _ => Err(Diagnostic::at(
            node,
            "layer-requires-one-sizing-child",
            "mark exactly one immediate child as sizing",
        )),
    }
}

impl<'tree> Pass<'tree, '_> {
    pub(super) fn measure_layer(
        &mut self,
        node: &'tree Node,
        sizing: &[usize],
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        let sizing_node = sizing_child(node, sizing)?;
        let sizing = sizing[0];
        let context = offer.child_context();
        let sizing_offer = Offer { context, ..offer };
        let sizing_placement = self.place(sizing_node, sizing_offer, [0; 2], phase)?;
        let size = sizing_placement.layout.size;
        let mut sizing_placement = Some(sizing_placement);
        let mut children = Vec::with_capacity(node.children.len());
        for (i, child) in node.children.iter().enumerate() {
            #[cfg(debug_assertions)]
            {
                self.work.node(node).child_visits += 1;
            }
            let placed = if i == sizing {
                sizing_placement.take().expect("one sizing placement")
            } else {
                self.overlay(child, size, context, phase)?
            };
            children.push(placed);
        }
        self.finish(node, phase, size, children, [0; 2], Vec::new())
    }

    fn overlay(
        &mut self,
        node: &'tree Node,
        [width, height]: Size,
        context: Context,
        phase: Phase,
    ) -> Result<Child<'tree>, Diagnostic> {
        let [inline, block] = node.layer_align;
        let natural = self.triple(node, Axis::Inline, None, context)?;
        let assigned = inline_assignment(inline, width, natural);
        let cap = if block == Align::Stretch {
            self.child_answer(node, Axis::Block, Kind::Maximum, Some(assigned), context)?
        } else {
            None
        };
        #[cfg(all(test, debug_assertions))]
        if self.repeat_child_question {
            self.child_answer(node, Axis::Inline, Kind::Minimum, None, context)?;
        }
        let offer = Offer {
            axis: Axis::Inline,
            definite: assigned,
            cross: child_block_range(block, height, cap),
            context,
        };
        let mut child = self.place(node, offer, [offset(inline, width, assigned), 0], phase)?;
        child.offset[1] = offset(block, height, child.layout.size[1]);
        Ok(child)
    }
}
