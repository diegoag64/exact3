use super::{geometry::*, *};

impl Edges {
    fn totals(self, node: &Node) -> Result<Size, Diagnostic> {
        if self.start.into_iter().chain(self.end).any(|edge| edge < 0) {
            return Err(Diagnostic::at(
                node,
                "negative-length",
                format!("use nonnegative edges, got {self:?}"),
            ));
        }
        Ok([
            add(node, self.start[0], self.end[0])?,
            add(node, self.start[1], self.end[1])?,
        ])
    }

    fn child(node: &Node) -> Result<&Node, Diagnostic> {
        match node.children.as_slice() {
            [child] => Ok(child),
            _ => Err(Diagnostic::at(
                node,
                "edge-wrapper-arity",
                "give the wrapper one child",
            )),
        }
    }
}

impl<'tree> Pass<'tree, '_> {
    pub(super) fn padding_answer(
        &mut self,
        node: &'tree Node,
        edges: Edges,
        q: Question,
    ) -> Result<Extent, Diagnostic> {
        let totals = edges.totals(node)?;
        let child = Edges::child(node)?;
        let cross = q.cross.map(|width| (width - totals[0]).max(0));
        let answer = self.ask(
            child,
            Question {
                cross,
                context: q.context.with_percent([cross, None]),
                ..q
            },
        )?;
        answer
            .size
            .map(|size| add(node, size, totals[q.axis.index()]))
            .transpose()
    }

    pub(super) fn padding_kind(
        &mut self,
        node: &'tree Node,
        edges: Edges,
        q: Evaluate,
    ) -> Result<(Extent, Option<[Baseline; 2]>), Diagnostic> {
        let totals = edges.totals(node)?;
        let child = Edges::child(node)?;
        let width = (q.inline - totals[0]).max(0);
        let child = self.eval(
            child,
            Evaluate {
                inline: width,
                context: q.context.with_percent([Some(width), None]),
                ..q
            },
        )?;
        let Some(child_block) = child.value.size[1] else {
            return Ok((None, None));
        };
        let block = add(node, child_block, totals[1])?;
        let metrics = child
            .baselines()
            .expect("finite child evaluation has baselines");
        Ok((
            Some(block),
            Some(donor_baselines(
                node,
                block,
                false,
                [(edges.start[1], metrics)],
            )?),
        ))
    }

    pub(super) fn measure_padding(
        &mut self,
        node: &'tree Node,
        edges: Edges,
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        let totals = edges.totals(node)?;
        let child = Edges::child(node)?;
        let axis = offer.axis.index();
        let cross = offer.axis.other().index();
        let child_offer = Offer {
            definite: (offer.definite - totals[axis]).max(0),
            cross: offer.cross.inset(totals[cross]),
            context: offer.context.with_percent(Axis::ALL.map(|axis| {
                offer
                    .bounds(axis)
                    .singleton()
                    .map(|n| (n - totals[axis.index()]).max(0))
            })),
            ..offer
        };
        let child = self.place(child, child_offer, edges.start, phase)?;
        let mut size = [0; 2];
        size[axis] = offer.definite;
        size[cross] = offer
            .cross
            .clamp(add(node, child.layout.size[cross], totals[cross])?);
        let mut marks = Vec::new();
        for (i, (axis, code)) in Axis::ALL
            .into_iter()
            .zip(["inline-minimum", "block-minimum"])
            .enumerate()
        {
            if child
                .layout
                .diagnostics
                .iter()
                .any(|mark| mark.code == code)
            {
                marks.push(Diagnostic::at(
                    node,
                    code,
                    "increase the offer to make room for the content and edges",
                ));
            } else {
                self.mark_minimum(node, axis, size[i], totals[i], &mut marks);
            }
        }
        self.finish(node, phase, size, vec![child], edges.end, marks)
    }
}
