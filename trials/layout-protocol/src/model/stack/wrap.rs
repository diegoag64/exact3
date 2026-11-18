use super::*;
use std::ops;

impl Wrap {
    fn validate(&self, node: &Node) -> Result<(), Diagnostic> {
        if self.line_gap < 0
            || !matches!(self.last_align, Align::Start | Align::Center | Align::End)
        {
            return Err(Diagnostic::at(
                node,
                "invalid-wrap-style",
                "use a nonnegative line gap and start, center or end last-line alignment",
            ));
        }
        Ok(())
    }
}

impl<'tree> Pass<'tree, '_> {
    fn partitions(
        &mut self,
        _node: &Node,
        style: &Wrap,
        triples: &[Triple],
        width: Extent,
    ) -> Vec<ops::Range<usize>> {
        let mut lines = Vec::new();
        if triples.is_empty() {
            return lines;
        }
        if let Some(width) = width {
            let mut start = 0;
            let mut used = 0;
            for (i, triple) in triples.iter().enumerate() {
                #[cfg(debug_assertions)]
                {
                    self.work.node(_node).wrap_visits += 1;
                }
                let next = used + i128::from(style.line.gap) + i128::from(triple.ideal);
                if i > start && next > i128::from(width) {
                    lines.push(start..i);
                    start = i;
                }
                used = if i == start {
                    i128::from(triple.ideal)
                } else {
                    next
                };
            }
            lines.push(start..triples.len());
        } else {
            lines.push(0..triples.len());
        }
        lines
    }

    pub(in crate::model) fn wrap_answer(
        &mut self,
        node: &'tree Node,
        style: &Wrap,
        q: Question,
    ) -> Result<Extent, Diagnostic> {
        if q.axis == Axis::Inline {
            style.validate(node)?;
            let stack = StackChildren::read(node, &style.line, Axis::Inline, &node.children)?;
            self.inline_extent(
                node,
                &stack,
                q.kind,
                q.context.with_percent([None; 2]),
                q.kind != Kind::Minimum,
            )
        } else {
            Ok(self.wrap_block(node, style, q, None)?.0)
        }
    }

    pub(in crate::model) fn wrap_block(
        &mut self,
        node: &'tree Node,
        style: &Wrap,
        q: Question,
        selection: Option<Selection>,
    ) -> Result<BlockMetrics, Diagnostic> {
        style.validate(node)?;
        let stack = StackChildren::read(node, &style.line, Axis::Inline, &node.children)?;
        let (width, context, triples) = self.dry_inline(node, &stack, q)?;
        let mut block = Some(0);
        let mut donors = Vec::new();
        for (i, span) in self
            .partitions(node, style, &triples, q.cross)
            .into_iter()
            .enumerate()
        {
            let line = StackChildren::read(
                node,
                &style.line,
                Axis::Inline,
                &node.children[span.clone()],
            )?;
            let widths = line.sizes(node, &triples[span], width)?;
            let (next, baselines) = self.line_block(
                node,
                line.nodes,
                &style.line,
                &widths,
                Question { context, ..q },
                selection,
            )?;
            block = match (block, next) {
                (Some(previous), Some(next)) => {
                    let start = if i == 0 {
                        previous
                    } else {
                        add(node, previous, style.line_gap)?
                    };
                    if let Some(baselines) = baselines {
                        donors.push((start, baselines));
                    }
                    Some(add(node, start, next)?)
                }
                _ => None,
            };
        }
        let metrics = block
            .zip(selection)
            .map(|(block, _)| donor_baselines(node, block, false, donors))
            .transpose()?;
        Ok((block, metrics))
    }

    pub(in crate::model) fn measure_wrap(
        &mut self,
        node: &'tree Node,
        style: &Wrap,
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        style.validate(node)?;
        let stack = StackChildren::read(node, &style.line, Axis::Inline, &node.children)?;
        let width_range = offer.bounds(Axis::Inline);
        let context = child_context(offer);
        let mut triples = self.child_triples(node, Axis::Inline, context)?;
        stack.bound_grow(&mut triples, width_range, self.mode)?;
        let width = match width_range.singleton() {
            Some(width) => width,
            None => width_range.clamp(stack.total(node, triples.iter().map(|child| child.ideal))?),
        };
        let bound = width_range.upper.map(|_| width);
        let partitions = self.partitions(node, style, &triples, bound);
        #[cfg(all(test, debug_assertions))]
        if self.repartition_wrap {
            self.partitions(node, style, &triples, bound);
        }
        let mut block = 0;
        let mut minimum = 0;
        let mut children = Vec::new();
        let mut donors = Vec::new();
        for (i, span) in partitions.iter().cloned().enumerate() {
            if i != 0 {
                block = add(node, block, style.line_gap)?;
                minimum = add(node, minimum, style.line_gap)?;
            }
            let mut line_style = style.line;
            if i + 1 == partitions.len() {
                line_style.justify = style.last_align;
            }
            let line = StackChildren::read(
                node,
                &line_style,
                Axis::Inline,
                &node.children[span.clone()],
            )?;
            let widths = line.sizes(node, &triples[span], width)?;
            let line_offer = Offer {
                axis: Axis::Inline,
                definite: width,
                cross: Range::up_to(None),
                context,
            };
            let (height, line_min, mut placed) =
                self.measure_line(node, &line, &line_style, widths, line_offer, phase)?;
            let baselines = donor_baselines(
                node,
                height,
                true,
                placed.iter().map(|c| (c.offset[1], c.layout.baselines)),
            )?;
            donors.push((block, baselines));
            for child in &mut placed {
                child.offset[1] = add(node, block, child.offset[1])?;
            }
            children.extend(placed);
            block = add(node, block, height)?;
            minimum = add(node, minimum, line_min)?;
        }
        let height = offer.bounds(Axis::Block).clamp(block);
        let inline_min = triples.iter().map(|t| t.minimum).max().unwrap_or(0);
        let mut marks = Vec::new();
        self.mark_minimum(node, Axis::Inline, width, inline_min, &mut marks);
        self.mark_minimum(node, Axis::Block, height, minimum, &mut marks);
        let mut layout = self.finish(node, phase, [width, height], children, [0; 2], marks)?;
        layout.baselines = donor_baselines(node, height, false, donors)?;
        Ok(layout)
    }
}
