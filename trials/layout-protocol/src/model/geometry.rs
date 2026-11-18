use super::*;

impl Range {
    pub(super) fn exact(value: Length) -> Self {
        Self {
            lower: value,
            upper: Some(value),
        }
    }

    pub(super) fn up_to(upper: Extent) -> Self {
        Self { lower: 0, upper }
    }

    pub(super) fn singleton(self) -> Option<Length> {
        self.upper.filter(|&upper| upper == self.lower)
    }

    pub(super) fn clamp(self, value: Length) -> Length {
        value.max(self.lower).min(self.upper.unwrap_or(Length::MAX))
    }

    pub(super) fn inset(self, total: Length) -> Self {
        Self {
            lower: (self.lower - total).max(0),
            upper: self.upper.map(|n| (n - total).max(0)),
        }
    }
}

impl Offer {
    pub(super) fn bounds(self, axis: Axis) -> Range {
        if self.axis == axis {
            Range::exact(self.definite)
        } else {
            self.cross
        }
    }

    pub(super) fn ranges(self) -> [Range; 2] {
        Axis::ALL.map(|axis| self.bounds(axis))
    }

    pub(super) fn child_context(self) -> Context {
        self.context
            .with_percent(self.ranges().map(Range::singleton))
    }

    pub(super) fn validate(self, node: &Node) -> Result<(), Diagnostic> {
        if self.definite < 0
            || self.cross.lower < 0
            || self
                .cross
                .upper
                .is_some_and(|upper| upper < self.cross.lower)
        {
            return Err(Diagnostic::at(
                node,
                "invalid-range",
                format!("use a nonnegative ordered offer, got {self:?}"),
            ));
        }
        self.context.validate(node)
    }
}

impl Context {
    pub(super) fn validate(self, node: &Node) -> Result<(), Diagnostic> {
        if self.percent.into_iter().flatten().any(|basis| basis < 0)
            || self.quantum.numerator <= 0
            || self.quantum.denominator <= 0
        {
            return Err(Diagnostic::at(
                node,
                "invalid-context",
                format!("use nonnegative bases and a positive quantum, got {self:?}"),
            ));
        }
        Ok(())
    }

    pub(super) fn with_percent(self, percent: PercentageBases) -> Self {
        Self { percent, ..self }
    }
}

pub(super) fn length(node: &Node, number: i128) -> Result<Length, Diagnostic> {
    number.try_into().map_err(|_| {
        Diagnostic::at(
            node,
            "length-overflow",
            format!("reduce the lengths contributing to {number} ticks"),
        )
    })
}

pub(super) fn add(node: &Node, a: Length, b: Length) -> Result<Length, Diagnostic> {
    length(node, i128::from(a) + i128::from(b))
}

pub(super) fn finite(node: &Node, extent: Extent) -> Result<Length, Diagnostic> {
    extent.ok_or_else(|| Diagnostic::at(node, "infinite-size", "only a maximum may be unbounded"))
}

pub(super) fn offset(align: Align, size: Length, child: Length) -> Length {
    let space = (size - child).max(0);
    match align {
        Align::Center => space / 2,
        Align::End => space,
        _ => 0,
    }
}

pub(super) fn child_block_range(align: Align, height: Length, maximum: Extent) -> Range {
    if align == Align::Stretch {
        Range::exact(height.min(maximum.unwrap_or(height)))
    } else {
        Range::up_to(Some(height))
    }
}

pub(super) fn synthetic(block: Length) -> Baseline {
    Baseline {
        distance: block,
        source: BaselineSource::Synthesized,
    }
}

pub(super) fn tagged_baselines(metrics: [Option<Length>; 2], height: Length) -> [Baseline; 2] {
    metrics.map(|distance| {
        distance.map_or(synthetic(height), |distance| Baseline {
            distance,
            source: BaselineSource::Real,
        })
    })
}

pub(super) fn donor_baselines(
    node: &Node,
    block: Length,
    row: bool,
    children: impl IntoIterator<Item = (Length, [Baseline; 2])>,
) -> Result<[Baseline; 2], Diagnostic> {
    let mut real: [Option<Length>; 2] = [None, None];
    for (offset, baselines) in children {
        for (i, baseline) in baselines.into_iter().enumerate() {
            if baseline.source == BaselineSource::Real {
                let distance = add(node, offset, baseline.distance)?;
                real[i] = Some(match (i, real[i], row) {
                    (0, Some(previous), true) => distance.min(previous),
                    (0, Some(previous), false) => previous,
                    (1, Some(previous), true) => distance.max(previous),
                    _ => distance,
                });
            }
        }
    }
    Ok(tagged_baselines(real, block))
}

impl Pass<'_, '_> {
    pub(super) fn mark_minimum(
        &self,
        node: &Node,
        axis: Axis,
        actual: Length,
        minimum: Length,
        marks: &mut Vec<Diagnostic>,
    ) {
        if self.mode == Mode::Development && actual < minimum {
            let code = match axis {
                Axis::Inline => "inline-minimum",
                Axis::Block => "block-minimum",
            };
            marks.push(Diagnostic::at(
                node,
                code,
                format!("{actual} ticks below {minimum} ticks; increase the offered size"),
            ));
        }
    }

    pub(super) fn finish_box(
        &self,
        node: &Node,
        phase: Phase,
        size: Size,
        minimum: Size,
        children: Vec<Child<'_>>,
    ) -> Result<Layout, Diagnostic> {
        let mut marks = Vec::new();
        for axis in Axis::ALL {
            let i = axis.index();
            self.mark_minimum(node, axis, size[i], minimum[i], &mut marks);
        }
        self.finish(node, phase, size, children, [0; 2], marks)
    }

    pub(super) fn finish(
        &self,
        node: &Node,
        phase: Phase,
        size: Size,
        children: Vec<Child<'_>>,
        end_edges: Size,
        diagnostics: Vec<Diagnostic>,
    ) -> Result<Layout, Diagnostic> {
        let mut visible_overflow = Rect {
            start: [0; 2],
            end: size,
        };
        for child in &children {
            let mut ink = child.layout.visible_overflow;
            if child.node.direction != node.direction {
                let width = i128::from(child.layout.size[0]);
                let start = length(node, width - i128::from(ink.end[0]))?;
                let end = length(node, width - i128::from(ink.start[0]))?;
                ink.start[0] = start;
                ink.end[0] = end;
            }
            for i in 0..2 {
                visible_overflow.start[i] =
                    visible_overflow.start[i].min(add(node, child.offset[i], ink.start[i])?);
                let ink_end = add(node, child.offset[i], ink.end[i])?;
                let edge_end = add(
                    node,
                    add(node, child.offset[i], child.layout.size[i])?,
                    end_edges[i],
                )?;
                visible_overflow.end[i] = visible_overflow.end[i].max(ink_end).max(edge_end);
            }
        }
        let donors = match &node.builtin {
            Builtin::Layer { sizing } => &children[sizing[0]..=sizing[0]],
            Builtin::Scroll { .. } | Builtin::Grid(_) => &[],
            _ => &children,
        };
        let baselines = donor_baselines(
            node,
            size[1],
            matches!(node.builtin, Builtin::Row(_)),
            donors
                .iter()
                .map(|child| (child.offset[1], child.layout.baselines)),
        )?;
        let scrollable = matches!(node.builtin, Builtin::Scroll { .. }).then_some(visible_overflow);
        if scrollable.is_some() {
            visible_overflow = Rect {
                start: [0; 2],
                end: size,
            };
        }
        let mut layout = Layout {
            size,
            baselines,
            provisional: children.iter().any(|child| child.layout.provisional),
            children: if phase == Phase::Final {
                children.into_iter().map(Child::publish).collect()
            } else {
                Vec::new()
            },
            visible_overflow,
            scrollable,
            diagnostics,
        };
        self.mark_overflow(node, &mut layout);
        Ok(layout)
    }

    pub(super) fn mark_overflow(&self, node: &Node, layout: &mut Layout) {
        let Layout {
            size,
            visible_overflow,
            diagnostics,
            ..
        } = layout;
        if self.mode == Mode::Development {
            for (i, code) in ["inline-overflow", "block-overflow"]
                .into_iter()
                .enumerate()
            {
                if visible_overflow.start[i] < 0 || visible_overflow.end[i] > size[i] {
                    diagnostics.push(Diagnostic::at(
                        node,
                        code,
                        format!("increase the offer to contain {visible_overflow:?}"),
                    ));
                }
            }
        }
    }
}

pub(super) fn grow_weight(node: &Node) -> Result<Ratio, Diagnostic> {
    let default = if matches!(node.builtin, Builtin::Spacer) {
        Ratio::ONE
    } else {
        Ratio::ZERO
    };
    let grow = node.grow.unwrap_or(default);
    if grow.numerator < 0 || grow.denominator <= 0 {
        return Err(Diagnostic::at(
            node,
            "negative-weight",
            format!("use a nonnegative rational grow weight, got {grow:?}"),
        ));
    }
    Ok(grow)
}

pub(super) fn check_unbounded_grow(node: &Node, mode: Mode) -> Result<(), Diagnostic> {
    if mode == Mode::Development {
        return Err(Diagnostic::at(
            node,
            "unbounded-grow",
            "bound the ancestor on the allocation axis or remove grow",
        ));
    }
    Ok(())
}
