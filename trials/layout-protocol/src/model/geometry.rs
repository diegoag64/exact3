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

pub(super) fn synthetic(block: Length) -> Baseline {
    Baseline {
        distance: block,
        source: BaselineSource::Synthesized,
    }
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

    pub(super) fn finish(
        &self,
        node: &Node,
        offer: Offer,
        size: Size,
        children: Vec<Placement>,
        end_edges: Size,
        mut diagnostics: Vec<Diagnostic>,
    ) -> Result<Fragment, Diagnostic> {
        let mut visible_overflow = Rect {
            start: [0; 2],
            end: size,
        };
        for child in &children {
            let mut ink = child.fragment.visible_overflow;
            if child.fragment.direction != node.direction {
                let width = i128::from(child.fragment.size[0]);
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
                    add(node, child.offset[i], child.fragment.size[i])?,
                    end_edges[i],
                )?;
                visible_overflow.end[i] = visible_overflow.end[i].max(ink_end).max(edge_end);
            }
        }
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
        let baseline = synthetic(size[1]);
        Ok(Fragment {
            node: node.id.clone(),
            offer,
            direction: node.direction,
            size,
            first: baseline,
            last: baseline,
            provisional: children.iter().any(|child| child.fragment.provisional),
            children,
            visible_overflow,
            scrollable: None,
            diagnostics,
        })
    }
}
