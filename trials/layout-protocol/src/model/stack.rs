use super::{allocation::*, evaluation::block_question, geometry::*, *};
mod wrap;

struct StackChildren<'tree> {
    nodes: &'tree [Node],
    gaps: Length,
    grow: Vec<Ratio>,
}

impl<'tree> StackChildren<'tree> {
    fn read(
        node: &Node,
        style: &Stack,
        main_axis: Axis,
        nodes: &'tree [Node],
    ) -> Result<Self, Diagnostic> {
        if style.gap < 0 {
            return Err(Diagnostic::at(
                node,
                "negative-gap",
                format!("use a nonnegative gap, got {}", style.gap),
            ));
        }
        if !matches!(style.justify, Align::Start | Align::Center | Align::End) {
            return Err(Diagnostic::at(
                node,
                "invalid-main-alignment",
                "use start, center or end on the allocation axis",
            ));
        }
        if main_axis == Axis::Block && baseline_group(style.align).is_some() {
            return Err(Diagnostic::at(
                node,
                "column-baseline-axis",
                "use start, center, end or stretch on the inline axis",
            ));
        }
        let gaps = length(
            node,
            i128::from(style.gap) * nodes.len().saturating_sub(1) as i128,
        )?;
        let grow = nodes
            .iter()
            .map(|child| {
                let default = if matches!(child.builtin, Builtin::Spacer) {
                    Ratio::ONE
                } else {
                    Ratio::ZERO
                };
                let grow = child.grow.unwrap_or(default);
                if grow.numerator < 0 || grow.denominator <= 0 {
                    return Err(Diagnostic::at(
                        child,
                        "negative-weight",
                        format!("use a nonnegative rational grow weight, got {grow:?}"),
                    ));
                }
                Ok(grow)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { nodes, gaps, grow })
    }

    fn total(
        &self,
        node: &Node,
        sizes: impl Iterator<Item = Length>,
    ) -> Result<Length, Diagnostic> {
        add(node, self.gaps, sum(node, sizes)?)
    }

    fn sizes(
        &self,
        node: &Node,
        triples: &[Triple],
        size: Length,
    ) -> Result<Vec<Length>, Diagnostic> {
        allocate(node, triples, &self.grow, (size - self.gaps).max(0))
    }

    fn final_sizes(
        &self,
        node: &Node,
        triples: &mut [Triple],
        range: Range,
        mode: Mode,
    ) -> Result<(Length, Vec<Length>), Diagnostic> {
        self.bound_grow(triples, range, mode)?;
        let size = match range.singleton() {
            Some(assigned) => assigned,
            None => range.clamp(self.total(node, triples.iter().map(|child| child.ideal))?),
        };
        Ok((size, self.sizes(node, triples, size)?))
    }

    fn bound_grow(
        &self,
        triples: &mut [Triple],
        range: Range,
        mode: Mode,
    ) -> Result<(), Diagnostic> {
        if range.upper.is_none() {
            for ((child, grow), triple) in self.nodes.iter().zip(&self.grow).zip(triples.iter_mut())
            {
                if grow.numerator > 0 {
                    if mode == Mode::Development {
                        return Err(Diagnostic::at(
                            child,
                            "unbounded-grow",
                            "bound the ancestor on the allocation axis or remove grow",
                        ));
                    }
                    triple.ideal = triple.minimum;
                    triple.maximum = Some(triple.minimum);
                }
            }
        }
        Ok(())
    }

    fn positions(
        &self,
        node: &Node,
        style: &Stack,
        main: Length,
        sizes: &[Length],
    ) -> Result<Vec<Length>, Diagnostic> {
        let used = self.total(node, sizes.iter().copied())?;
        let mut position = offset(style.justify, main, used);
        let mut positions = Vec::with_capacity(sizes.len());
        for (index, &size) in sizes.iter().enumerate() {
            positions.push(position);
            if index + 1 < sizes.len() {
                position = add(node, add(node, position, size)?, style.gap)?;
            }
        }
        Ok(positions)
    }
}

type BlockMetrics = (Extent, Option<[Baseline; 2]>);

struct RowPart {
    align: Align,
    block: Extent,
    baselines: Option<[Baseline; 2]>,
}

fn baseline_group(align: Align) -> Option<usize> {
    match align {
        Align::FirstBaseline => Some(0),
        Align::LastBaseline => Some(1),
        _ => None,
    }
}

fn peaks(parts: impl IntoIterator<Item = (Align, [Baseline; 2])>) -> [Option<Length>; 2] {
    let mut peaks: [Option<Length>; 2] = [None; 2];
    for (align, baselines) in parts {
        if let Some(i) = baseline_group(align) {
            let distance = baselines[i].distance;
            peaks[i] = Some(peaks[i].map_or(distance, |peak| peak.max(distance)));
        }
    }
    peaks
}

fn row_shift(
    node: &Node,
    align: Align,
    height: Length,
    block: Length,
    baselines: Option<[Baseline; 2]>,
    peaks: [Option<Length>; 2],
) -> Result<Length, Diagnostic> {
    if let Some(group) = baseline_group(align) {
        let baseline = baselines.expect("baseline participant has finite metrics")[group].distance;
        let peak = peaks[group].expect("group includes this baseline participant");
        length(node, i128::from(peak) - i128::from(baseline))
    } else {
        Ok(offset(align, height, block))
    }
}

fn row_height(node: &Node, parts: &[RowPart]) -> Result<Extent, Diagnostic> {
    let peaks = peaks(parts.iter().filter_map(|p| Some((p.align, p.baselines?))));
    let mut height = 0;
    for part in parts {
        let Some(block) = part.block else {
            return Ok(None);
        };
        let shift = row_shift(node, part.align, 0, block, part.baselines, peaks)?;
        height = height.max(add(node, shift, block)?);
    }
    Ok(Some(height))
}

impl<'tree> Pass<'tree, '_> {
    fn child_answer(
        &mut self,
        node: &'tree Node,
        axis: Axis,
        kind: Kind,
        cross: Option<Length>,
        context: Context,
    ) -> Result<Extent, Diagnostic> {
        Ok(self
            .ask(
                node,
                Question {
                    axis,
                    kind,
                    cross,
                    context,
                },
            )?
            .size)
    }

    fn child_triples(
        &mut self,
        node: &'tree Node,
        axis: Axis,
        context: Context,
    ) -> Result<Vec<Triple>, Diagnostic> {
        node.children
            .iter()
            .map(|child| self.triple(child, axis, None, context))
            .collect()
    }

    fn inline_extent(
        &mut self,
        node: &Node,
        stack: &StackChildren<'tree>,
        kind: Kind,
        context: Context,
        sum: bool,
    ) -> Result<Extent, Diagnostic> {
        let mut size = Some(if sum { stack.gaps } else { 0 });
        for (child, grow) in stack.nodes.iter().zip(&stack.grow) {
            let kind = if sum && kind == Kind::Maximum && grow.numerator == 0 {
                Kind::Ideal
            } else {
                kind
            };
            let next = self.child_answer(child, Axis::Inline, kind, None, context)?;
            size = match (size, next) {
                (Some(a), Some(b)) if sum => Some(add(node, a, b)?),
                (Some(a), Some(b)) => Some(a.max(b)),
                _ => None,
            };
        }
        Ok(size)
    }

    pub(super) fn stack_answer(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        question: Question,
        axis: Axis,
    ) -> Result<Extent, Diagnostic> {
        let stack = StackChildren::read(node, style, axis, &node.children)?;
        if question.axis == Axis::Inline {
            let context = question.context.with_percent([None; 2]);
            return self.inline_extent(node, &stack, question.kind, context, axis == Axis::Inline);
        }
        let result = match axis {
            Axis::Inline => self.row_block(node, style, stack, question, None)?,
            Axis::Block => self.column_block(node, style, stack, question, None)?,
        };
        Ok(result.0)
    }

    fn dry_inline(
        &mut self,
        node: &'tree Node,
        stack: &StackChildren<'tree>,
        q: Question,
    ) -> Result<(Length, Context, Vec<Triple>), Diagnostic> {
        let context = q.context.with_percent([None; 2]);
        let width = match q.cross {
            Some(width) => width,
            None => finite(
                node,
                self.inline_extent(node, stack, Kind::Ideal, context, true)?,
            )?,
        };
        let context = q.context.with_percent([Some(width), None]);
        let triples = self.child_triples(node, Axis::Inline, context)?;
        #[cfg(debug_assertions)]
        {
            self.work.node(node).dry_allocations += 1;
        }
        Ok((width, context, triples))
    }

    fn row_block(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        stack: StackChildren<'tree>,
        question: Question,
        selection: Option<Selection>,
    ) -> Result<BlockMetrics, Diagnostic> {
        let (width, context, triples) = self.dry_inline(node, &stack, question)?;
        let widths = stack.sizes(node, &triples, width)?;
        self.line_block(
            node,
            stack.nodes,
            style,
            &widths,
            Question {
                context,
                ..question
            },
            selection,
        )
    }

    fn line_block(
        &mut self,
        node: &Node,
        children: &'tree [Node],
        style: &Stack,
        widths: &[Length],
        question: Question,
        selection: Option<Selection>,
    ) -> Result<BlockMetrics, Diagnostic> {
        let parts = self.row_parts(
            children,
            style,
            widths,
            question.context,
            question.kind,
            selection,
        )?;
        let height = row_height(node, &parts)?;
        let metrics = match (height, selection) {
            (Some(height), Some(_)) => {
                let peaks = peaks(parts.iter().filter_map(|p| Some((p.align, p.baselines?))));
                let donors = parts
                    .iter()
                    .filter_map(|part| {
                        let baselines = part.baselines?;
                        Some(
                            row_shift(
                                node,
                                part.align,
                                height,
                                part.block?,
                                Some(baselines),
                                peaks,
                            )
                            .map(|shift| (shift, baselines)),
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Some(donor_baselines(node, height, true, donors)?)
            }
            _ => None,
        };
        Ok((height, metrics))
    }

    pub(super) fn stack_kind(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        q: Evaluate,
        kind: Kind,
        axis: Axis,
    ) -> Result<BlockMetrics, Diagnostic> {
        let stack = StackChildren::read(node, style, axis, &node.children)?;
        let question = block_question(q, kind);
        let selection = Some(q.selection);
        match axis {
            Axis::Inline => self.row_block(node, style, stack, question, selection),
            Axis::Block => self.column_block(node, style, stack, question, selection),
        }
    }

    fn row_parts(
        &mut self,
        children: &'tree [Node],
        style: &Stack,
        widths: &[Length],
        context: Context,
        kind: Kind,
        selection: Option<Selection>,
    ) -> Result<Vec<RowPart>, Diagnostic> {
        children
            .iter()
            .zip(widths)
            .map(|(child, &width)| {
                let align = child.align_self.unwrap_or(style.align);
                let selection = selection.or(baseline_group(align).map(|_| Selection::Intrinsic));
                let (block, baselines) = self.block_at(child, width, context, kind, selection)?;
                Ok(RowPart {
                    align,
                    block,
                    baselines,
                })
            })
            .collect()
    }

    fn block_at(
        &mut self,
        child: &'tree Node,
        inline: Length,
        context: Context,
        kind: Kind,
        selection: Option<Selection>,
    ) -> Result<BlockMetrics, Diagnostic> {
        if let Some(selection) = selection {
            let dry = self.eval(
                child,
                Evaluate {
                    inline,
                    block: BlockQuestion::Kind(kind),
                    context,
                    selection,
                },
            )?;
            Ok((dry.value.size[1], dry.baselines()))
        } else {
            Ok((
                self.child_answer(child, Axis::Block, kind, Some(inline), context)?,
                None,
            ))
        }
    }

    pub(super) fn measure_row(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        let stack = StackChildren::read(node, style, Axis::Inline, &node.children)?;
        let width_range = offer.bounds(Axis::Inline);
        let height_range = offer.bounds(Axis::Block);
        let context = child_context(offer);
        let mut triples = self.child_triples(node, Axis::Inline, context)?;
        let (width, widths) = stack.final_sizes(node, &mut triples, width_range, self.mode)?;
        let line_offer = Offer {
            axis: Axis::Inline,
            definite: width,
            cross: height_range,
            context,
        };
        let (height, minimum, children) =
            self.measure_line(node, &stack, style, widths, line_offer, phase)?;

        let mut marks = Vec::new();
        self.mark_minimum(
            node,
            Axis::Inline,
            width,
            stack.total(node, triples.iter().map(|child| child.minimum))?,
            &mut marks,
        );
        self.mark_minimum(node, Axis::Block, height, minimum, &mut marks);
        self.finish(node, phase, [width, height], children, [0; 2], marks)
    }
    fn measure_line(
        &mut self,
        node: &Node,
        stack: &StackChildren<'tree>,
        style: &Stack,
        widths: Vec<Length>,
        offer: Offer,
        phase: Phase,
    ) -> Result<(Length, Length, Vec<Child<'tree>>), Diagnostic> {
        let Offer {
            definite: width,
            cross: height_range,
            context,
            ..
        } = offer;
        let fixed_height = stretch_preference(style.align, height_range);

        let minimum_parts =
            self.row_parts(stack.nodes, style, &widths, context, Kind::Minimum, None)?;
        let minimum = finite(node, row_height(node, &minimum_parts)?)?;
        let height = if let Some(height) = fixed_height {
            height
        } else {
            let ideal = self.row_parts(stack.nodes, style, &widths, context, Kind::Ideal, None)?;
            height_range.clamp(finite(node, row_height(node, &ideal)?)?)
        };
        let positions = stack.positions(node, style, width, &widths)?;
        let mut children = Vec::with_capacity(stack.nodes.len());
        for ((child, width), position) in stack.nodes.iter().zip(widths).zip(positions) {
            let align = child.align_self.unwrap_or(style.align);
            let range = if align == Align::Stretch {
                let maximum =
                    self.child_answer(child, Axis::Block, Kind::Maximum, Some(width), context)?;
                Range::exact(height.min(maximum.unwrap_or(Length::MAX)))
            } else {
                Range::up_to(Some(height))
            };
            let placed = self.place(
                child,
                Offer {
                    axis: Axis::Inline,
                    definite: width,
                    cross: range,
                    context,
                },
                [position, 0],
                phase,
            )?;
            children.push(placed);
        }

        let peaks = peaks(children.iter().map(|child| {
            (
                child.node.align_self.unwrap_or(style.align),
                child.layout.baselines,
            )
        }));
        for child in &mut children {
            child.offset[1] = row_shift(
                node,
                child.node.align_self.unwrap_or(style.align),
                height,
                child.layout.size[1],
                Some(child.layout.baselines),
                peaks,
            )?;
        }

        Ok((height, minimum, children))
    }

    fn column_block(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        stack: StackChildren<'tree>,
        question: Question,
        selection: Option<Selection>,
    ) -> Result<BlockMetrics, Diagnostic> {
        let width = match question.cross {
            Some(width) => width,
            None => finite(
                node,
                self.inline_extent(
                    node,
                    &stack,
                    Kind::Ideal,
                    question.context.with_percent([None; 2]),
                    false,
                )?,
            )?,
        };
        let context = question.context.with_percent([Some(width), None]);
        #[cfg(debug_assertions)]
        {
            self.work.node(node).dry_allocations += 1;
        }
        let mut height = Some(0);
        let mut donors = Vec::new();
        for (i, (child, grow)) in node.children.iter().zip(stack.grow).enumerate() {
            let width = self.column_child_width(child, style, width, context)?;
            let kind = if question.kind == Kind::Maximum && grow.numerator == 0 {
                Kind::Ideal
            } else {
                question.kind
            };
            let (block, baselines) = self.block_at(child, width, context, kind, selection)?;
            height = match (height, block) {
                (Some(previous), Some(block)) => {
                    let start = if i == 0 {
                        previous
                    } else {
                        add(node, previous, style.gap)?
                    };
                    if let Some(baselines) = baselines {
                        donors.push((start, baselines));
                    }
                    Some(add(node, start, block)?)
                }
                _ => None,
            };
        }
        let Some(height) = height else {
            return Ok((None, None));
        };
        let metrics = selection
            .map(|_| donor_baselines(node, height, false, donors))
            .transpose()?;
        Ok((Some(height), metrics))
    }

    pub(super) fn measure_column(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        let stack = StackChildren::read(node, style, Axis::Block, &node.children)?;
        let width_range = offer.bounds(Axis::Inline);
        let height_range = offer.bounds(Axis::Block);
        let context = child_context(offer);
        let width = match stretch_preference(style.align, width_range) {
            Some(width) => width,
            None => width_range.clamp(finite(
                node,
                self.inline_extent(node, &stack, Kind::Ideal, context, false)?,
            )?),
        };

        let mut widths = Vec::with_capacity(node.children.len());
        let mut triples = Vec::with_capacity(node.children.len());
        let mut minimum = 0;
        for child in &node.children {
            let child_width = self.column_child_width(child, style, width, context)?;
            let min = self.child_answer(child, Axis::Inline, Kind::Minimum, None, context)?;
            minimum = minimum.max(finite(child, min)?);
            widths.push(child_width);
            triples.push(self.triple(child, Axis::Block, Some(child_width), context)?);
            #[cfg(all(test, debug_assertions))]
            if self.repeat_text_question && matches!(child.builtin, Builtin::Text(_)) {
                self.child_answer(child, Axis::Block, Kind::Ideal, Some(child_width), context)?;
            }
        }
        let (height, heights) = stack.final_sizes(node, &mut triples, height_range, self.mode)?;
        let positions = stack.positions(node, style, height, &heights)?;
        let mut children = Vec::with_capacity(node.children.len());
        for (((child, child_width), height), position) in
            node.children.iter().zip(widths).zip(heights).zip(positions)
        {
            let range = if style.align == Align::Stretch {
                Range::exact(child_width)
            } else {
                Range::up_to(Some(width))
            };
            let child_offer = match phase {
                Phase::Final => Offer {
                    axis: Axis::Block,
                    definite: height,
                    cross: range,
                    context,
                },
                Phase::Dry(_) => Offer {
                    axis: Axis::Inline,
                    definite: child_width,
                    cross: Range::exact(height),
                    context,
                },
            };
            let mut placed = self.place(child, child_offer, [0, position], phase)?;
            placed.offset[0] = offset(style.align, width, placed.layout.size[0]);
            children.push(placed);
        }

        let mut marks = Vec::new();
        self.mark_minimum(node, Axis::Inline, width, minimum, &mut marks);
        self.mark_minimum(
            node,
            Axis::Block,
            height,
            stack.total(node, triples.iter().map(|child| child.minimum))?,
            &mut marks,
        );
        self.finish(node, phase, [width, height], children, [0; 2], marks)
    }

    fn column_child_width(
        &mut self,
        child: &'tree Node,
        style: &Stack,
        width: Length,
        context: Context,
    ) -> Result<Length, Diagnostic> {
        let kind = if style.align == Align::Stretch {
            Kind::Maximum
        } else {
            Kind::Ideal
        };
        Ok(width.min(
            self.child_answer(child, Axis::Inline, kind, None, context)?
                .unwrap_or(Length::MAX),
        ))
    }
}

fn child_context(offer: Offer) -> Context {
    offer
        .context
        .with_percent(Axis::ALL.map(|axis| offer.bounds(axis).singleton()))
}

fn stretch_preference(align: Align, range: Range) -> Option<Length> {
    match align {
        Align::Stretch => range.upper,
        _ => range.singleton(),
    }
}
