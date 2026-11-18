use super::{allocation::*, geometry::*, *};

struct StackChildren {
    gaps: Length,
    grow: Vec<Ratio>,
}

impl StackChildren {
    fn read(node: &Node, style: &Stack, main_axis: Axis) -> Result<Self, Diagnostic> {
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
        if matches!(style.align, Align::FirstBaseline | Align::LastBaseline) {
            if main_axis == Axis::Block {
                return Err(Diagnostic::at(
                    node,
                    "column-baseline-axis",
                    "use start, center, end or stretch on the inline axis",
                ));
            }
            return Err(Diagnostic::at(
                node,
                "pending-builtin",
                "baseline alignment",
            ));
        }
        let gaps = length(
            node,
            i128::from(style.gap) * node.children.len().saturating_sub(1) as i128,
        )?;
        let grow = node
            .children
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
        Ok(Self { gaps, grow })
    }

    fn ideal(&self, node: &Node, sizes: &[Triple]) -> Result<Length, Diagnostic> {
        add(
            node,
            self.gaps,
            sum(node, sizes.iter().map(|size| size.ideal))?,
        )
    }

    fn minimum(&self, node: &Node, sizes: &[Triple]) -> Result<Length, Diagnostic> {
        add(
            node,
            self.gaps,
            sum(node, sizes.iter().map(|size| size.minimum))?,
        )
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
        let size = match range.singleton() {
            Some(assigned) => assigned,
            None => range.clamp(self.ideal(node, triples)?),
        };
        if range.upper.is_none() {
            for ((child, grow), triple) in
                node.children.iter().zip(&self.grow).zip(triples.iter_mut())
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
        Ok((size, self.sizes(node, triples, size)?))
    }

    fn positions(
        &self,
        node: &Node,
        style: &Stack,
        main: Length,
        sizes: &[Length],
    ) -> Result<Vec<Length>, Diagnostic> {
        let used = add(node, self.gaps, sum(node, sizes.iter().copied())?)?;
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

    pub(super) fn row_answer(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        question: Question,
    ) -> Result<Answer, Diagnostic> {
        let stack = StackChildren::read(node, style, Axis::Inline)?;
        let natural_context = question.context.with_percent([None; 2]);
        if question.axis == Axis::Inline {
            let mut size = Some(stack.gaps);
            for (child, grow) in node.children.iter().zip(stack.grow) {
                let kind = if question.kind == Kind::Maximum && grow.numerator == 0 {
                    Kind::Ideal
                } else {
                    question.kind
                };
                let next = self.child_answer(child, Axis::Inline, kind, None, natural_context)?;
                size = match (size, next) {
                    (Some(size), Some(next)) => Some(add(node, size, next)?),
                    _ => None,
                };
            }
            return Ok(Answer {
                size,
                provisional: false,
            });
        }

        let width = match question.cross {
            Some(width) => width,
            None => {
                let mut size = stack.gaps;
                for child in &node.children {
                    let ideal =
                        self.child_answer(child, Axis::Inline, Kind::Ideal, None, natural_context)?;
                    size = add(node, size, finite(child, ideal)?)?;
                }
                size
            }
        };
        let context = question.context.with_percent([Some(width), None]);
        let triples = self.child_triples(node, Axis::Inline, context)?;
        #[cfg(debug_assertions)]
        {
            self.work.node(node).dry_allocations += 1;
        }
        let widths = stack.sizes(node, &triples, width)?;
        let mut height = Some(0);
        for (child, width) in node.children.iter().zip(widths) {
            let next =
                self.child_answer(child, Axis::Block, question.kind, Some(width), context)?;
            height = match (height, next) {
                (Some(height), Some(next)) => Some(height.max(next)),
                _ => None,
            };
        }
        Ok(Answer {
            size: height,
            provisional: false,
        })
    }

    pub(super) fn measure_row(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        offer: Offer,
    ) -> Result<Fragment, Diagnostic> {
        let stack = StackChildren::read(node, style, Axis::Inline)?;
        let width_range = offer.bounds(Axis::Inline);
        let height_range = offer.bounds(Axis::Block);
        let context = child_context(offer);
        let mut triples = self.child_triples(node, Axis::Inline, context)?;
        let (width, widths) = stack.final_sizes(node, &mut triples, width_range, self.mode)?;
        let fixed_height = stretch_preference(style.align, height_range);

        let mut ideal = 0;
        let mut minimum = 0;
        for (child, &width) in node.children.iter().zip(&widths) {
            if fixed_height.is_none() {
                let height =
                    self.child_answer(child, Axis::Block, Kind::Ideal, Some(width), context)?;
                ideal = ideal.max(finite(child, height)?);
            }
            let height =
                self.child_answer(child, Axis::Block, Kind::Minimum, Some(width), context)?;
            minimum = minimum.max(finite(child, height)?);
        }

        let height = fixed_height.unwrap_or_else(|| height_range.clamp(ideal));
        let positions = stack.positions(node, style, width, &widths)?;
        let mut children = Vec::with_capacity(node.children.len());
        for ((child, width), position) in node.children.iter().zip(widths).zip(positions) {
            let range = if style.align == Align::Stretch {
                let maximum =
                    self.child_answer(child, Axis::Block, Kind::Maximum, Some(width), context)?;
                Range::exact(height.min(maximum.unwrap_or(Length::MAX)))
            } else {
                Range::up_to(Some(height))
            };
            let mut placed = self.place(
                child,
                Offer {
                    axis: Axis::Inline,
                    definite: width,
                    cross: range,
                    context,
                },
                [position, 0],
            )?;
            placed.offset[1] = offset(style.align, height, placed.fragment.size[1]);
            children.push(placed);
        }

        let mut marks = Vec::new();
        self.mark_minimum(
            node,
            Axis::Inline,
            width,
            stack.minimum(node, &triples)?,
            &mut marks,
        );
        self.mark_minimum(node, Axis::Block, height, minimum, &mut marks);
        self.finish(node, offer, [width, height], children, [0; 2], marks)
    }
    pub(super) fn column_answer(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        question: Question,
    ) -> Result<Answer, Diagnostic> {
        let stack = StackChildren::read(node, style, Axis::Block)?;
        let natural_context = question.context.with_percent([None; 2]);
        if question.axis == Axis::Inline {
            let mut size = Some(0);
            for child in &node.children {
                let next =
                    self.child_answer(child, Axis::Inline, question.kind, None, natural_context)?;
                size = match (size, next) {
                    (Some(size), Some(next)) => Some(size.max(next)),
                    _ => None,
                };
            }
            return Ok(Answer {
                size,
                provisional: false,
            });
        }

        let width = match question.cross {
            Some(width) => width,
            None => self.column_ideal_width(node, natural_context)?,
        };
        let context = question.context.with_percent([Some(width), None]);
        #[cfg(debug_assertions)]
        {
            self.work.node(node).dry_allocations += 1;
        }
        let mut height = Some(stack.gaps);
        for (child, grow) in node.children.iter().zip(stack.grow) {
            let width = self.column_child_width(child, style, width, context)?;
            let kind = if question.kind == Kind::Maximum && grow.numerator == 0 {
                Kind::Ideal
            } else {
                question.kind
            };
            let next = self.child_answer(child, Axis::Block, kind, Some(width), context)?;
            height = match (height, next) {
                (Some(height), Some(next)) => Some(add(node, height, next)?),
                _ => None,
            };
        }
        Ok(Answer {
            size: height,
            provisional: false,
        })
    }

    pub(super) fn measure_column(
        &mut self,
        node: &'tree Node,
        style: &Stack,
        offer: Offer,
    ) -> Result<Fragment, Diagnostic> {
        let stack = StackChildren::read(node, style, Axis::Block)?;
        let width_range = offer.bounds(Axis::Inline);
        let height_range = offer.bounds(Axis::Block);
        let context = child_context(offer);
        let width = match stretch_preference(style.align, width_range) {
            Some(width) => width,
            None => width_range.clamp(self.column_ideal_width(node, context)?),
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
            let mut placed = self.place(
                child,
                Offer {
                    axis: Axis::Block,
                    definite: height,
                    cross: range,
                    context,
                },
                [0, position],
            )?;
            placed.offset[0] = offset(style.align, width, placed.fragment.size[0]);
            children.push(placed);
        }

        let mut marks = Vec::new();
        self.mark_minimum(node, Axis::Inline, width, minimum, &mut marks);
        self.mark_minimum(
            node,
            Axis::Block,
            height,
            stack.minimum(node, &triples)?,
            &mut marks,
        );
        self.finish(node, offer, [width, height], children, [0; 2], marks)
    }

    fn column_ideal_width(
        &mut self,
        node: &'tree Node,
        context: Context,
    ) -> Result<Length, Diagnostic> {
        let mut width = 0;
        for child in &node.children {
            let answer = self.child_answer(child, Axis::Inline, Kind::Ideal, None, context)?;
            width = width.max(finite(child, answer)?);
        }
        Ok(width)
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
