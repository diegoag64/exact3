use super::{geometry::*, *};

#[derive(Clone, Copy)]
struct Limits {
    minimum: Option<Length>,
    ideal: Option<Length>,
    maximum: Option<Extent>,
    fill: bool,
}

impl Limits {
    fn resolve(
        node: &Node,
        frame: &Frame,
        axis: Axis,
        context: Context,
    ) -> Result<Self, Diagnostic> {
        let i = axis.index();
        let ticks = |rule| match rule {
            Sizing::Ticks(n) if n >= 0 => Ok(n),
            Sizing::Ticks(n) => Err(Diagnostic::at(
                node,
                "negative-length",
                format!("use a nonnegative frame size, got {n}"),
            )),
            Sizing::Percent(ratio) => {
                let Some(basis) = context.percent[i] else {
                    return Err(Diagnostic::at(
                        node,
                        "percentage-needs-definite-base",
                        format!("supply a definite {axis:?} percentage base for {ratio:?}"),
                    ));
                };
                if ratio.numerator < 0 || ratio.denominator <= 0 {
                    return Err(Diagnostic::at(
                        node,
                        "negative-length",
                        format!("use a nonnegative percentage, got {ratio:?}"),
                    ));
                }
                length(
                    node,
                    i128::from(basis) * i128::from(ratio.numerator) / i128::from(ratio.denominator),
                )
            }
            _ => Err(Diagnostic::at(
                node,
                "invalid-sizing-marker",
                "use fill only as ideal and infinity only as maximum",
            )),
        };
        let minimum = frame.minimum[i].map(ticks).transpose()?;
        let fill = frame.ideal[i] == Some(Sizing::Fill);
        if fill && frame.maximum[i].is_some() {
            return Err(Diagnostic::at(
                node,
                "conflicting-sizing-markers",
                format!("remove fill or the authored {axis:?} maximum"),
            ));
        }
        let ideal = frame.ideal[i].filter(|_| !fill).map(ticks).transpose()?;
        let maximum = frame.maximum[i]
            .map(|rule| {
                if rule == Sizing::Infinity {
                    Ok(None)
                } else {
                    ticks(rule).map(Some)
                }
            })
            .transpose()?;
        let result = Self {
            minimum,
            ideal,
            maximum,
            fill,
        };
        if let (Some(minimum), Some(Some(maximum))) = (minimum, maximum) {
            ordered(node, minimum, maximum)?;
        }
        Ok(result)
    }

    fn fixed(self) -> Option<Length> {
        self.minimum
            .filter(|&n| self.ideal == Some(n) && self.maximum == Some(Some(n)))
    }

    fn needs_child(self) -> bool {
        self.minimum.is_none() || self.ideal.is_none() || self.maximum.is_none()
    }

    fn apply(self, node: &Node, child: Triple) -> Result<Triple, Diagnostic> {
        let minimum = self.minimum.unwrap_or(child.minimum);
        let maximum = self
            .maximum
            .unwrap_or(child.maximum.map(|cap| cap.max(minimum)));
        if let Some(maximum) = maximum {
            ordered(node, minimum, maximum)?;
        }
        let ideal = self
            .ideal
            .unwrap_or(child.ideal)
            .max(minimum)
            .min(maximum.unwrap_or(Length::MAX));
        Ok(Triple {
            minimum,
            ideal,
            maximum: if self.fill { None } else { maximum },
        })
    }

    fn choose(
        self,
        node: &Node,
        range: Range,
        triple: Triple,
        mode: Mode,
    ) -> Result<Length, Diagnostic> {
        if self.fill {
            if let Some(upper) = range.upper {
                return Ok(upper);
            }
            if mode == Mode::Development {
                return Err(Diagnostic::at(
                    node,
                    "unbounded-fill",
                    "bound the ancestor on this axis or remove fill",
                ));
            }
            return Ok(range.clamp(triple.minimum));
        }
        Ok(range.clamp(triple.ideal))
    }
}

fn ordered(node: &Node, minimum: Length, maximum: Length) -> Result<(), Diagnostic> {
    if minimum > maximum {
        return Err(Diagnostic::at(
            node,
            "minimum-exceeds-maximum",
            format!("use a maximum at least {minimum} ticks, got {maximum}"),
        ));
    }
    Ok(())
}

fn child(node: &Node) -> Result<Option<&Node>, Diagnostic> {
    match node.children.as_slice() {
        [] => Ok(None),
        [child] => Ok(Some(child)),
        _ => Err(Diagnostic::at(
            node,
            "frame-arity",
            "give the frame at most one child",
        )),
    }
}

fn inline_assignment(align: Align, available: Length, child: Triple) -> Length {
    if align == Align::Stretch {
        available.min(child.maximum.unwrap_or(Length::MAX))
    } else {
        available.min(child.ideal).max(child.minimum)
    }
}

impl<'tree> Pass<'tree, '_> {
    fn frame_limits(
        &self,
        node: &Node,
        frame: &Frame,
        context: Context,
    ) -> Result<[Limits; 2], Diagnostic> {
        Ok([
            Limits::resolve(node, frame, Axis::Inline, context)?,
            Limits::resolve(node, frame, Axis::Block, context)?,
        ])
    }

    fn frame_child_triple(
        &mut self,
        child: Option<&'tree Node>,
        axis: Axis,
        width: Option<Length>,
        context: Context,
    ) -> Result<Triple, Diagnostic> {
        child.map_or(Ok(Triple::ZERO), |child| {
            self.triple(child, axis, width, context)
        })
    }

    pub(super) fn frame_answer(
        &mut self,
        node: &'tree Node,
        frame: &Frame,
        q: Question,
    ) -> Result<Extent, Diagnostic> {
        let child = child(node)?;
        let rules = self.frame_limits(node, frame, q.context)?;
        let target = rules[q.axis.index()];
        let fixed = rules.map(Limits::fixed);
        let intrinsic = q.context.with_percent(fixed);
        let child_triple = if !target.needs_child() {
            Triple::ZERO
        } else if q.axis == Axis::Inline {
            self.frame_child_triple(child, q.axis, None, intrinsic)?
        } else {
            let (width, block_context) =
                self.frame_dry_width(node, frame, child, rules, q.cross, q.context)?;
            self.frame_child_triple(child, Axis::Block, Some(width), block_context)?
        };
        Ok(target.apply(node, child_triple)?.get(q.kind))
    }

    fn frame_dry_width(
        &mut self,
        node: &'tree Node,
        frame: &Frame,
        child: Option<&'tree Node>,
        rules: [Limits; 2],
        cross: Option<Length>,
        context: Context,
    ) -> Result<(Length, Context), Diagnostic> {
        let fixed = rules.map(Limits::fixed);
        let definitive = cross.or(fixed[0]);
        let sizing =
            self.frame_inline_sizing(child, definitive, rules[0], context.with_percent(fixed))?;
        let width = match definitive {
            Some(width) => width,
            None => rules[0].apply(node, sizing.unwrap_or(Triple::ZERO))?.ideal,
        };
        let context = context.with_percent([Some(width), fixed[1]]);
        let inline = self.frame_inline_at(child, context, sizing)?;
        Ok((inline_assignment(frame.align[0], width, inline), context))
    }

    fn frame_inline_sizing(
        &mut self,
        child: Option<&'tree Node>,
        definite: Extent,
        limits: Limits,
        context: Context,
    ) -> Result<Option<Triple>, Diagnostic> {
        if definite.is_none() && limits.needs_child() {
            self.frame_child_triple(child, Axis::Inline, None, context)
                .map(Some)
        } else {
            Ok(None)
        }
    }

    fn frame_inline_at(
        &mut self,
        child: Option<&'tree Node>,
        context: Context,
        sizing: Option<Triple>,
    ) -> Result<Triple, Diagnostic> {
        #[cfg(all(test, debug_assertions))]
        let sizing = sizing.filter(|_| !self.repeat_text_question);
        // The text face and paragraph are resolved independently of percentage bases.
        if let (Some(child), Some(sizing)) = (child, sizing) {
            if matches!(child.builtin, Builtin::Text(_)) {
                return Ok(sizing);
            }
        }
        self.frame_child_triple(child, Axis::Inline, None, context)
    }

    pub(super) fn frame_kind(
        &mut self,
        node: &'tree Node,
        frame: &Frame,
        q: Evaluate,
        kind: Kind,
    ) -> Result<(Extent, Option<[Baseline; 2]>), Diagnostic> {
        let child = child(node)?;
        let rules = self.frame_limits(node, frame, q.context)?;
        let block = rules[1];
        let (width, context) =
            self.frame_dry_width(node, frame, child, rules, Some(q.inline), q.context)?;
        let stretch = frame.align[1] == Align::Stretch;
        let natural = if block.needs_child() || stretch {
            Some(self.frame_child_triple(child, Axis::Block, Some(width), context)?)
        } else {
            None
        };
        let answer = block
            .apply(node, natural.unwrap_or(Triple::ZERO))?
            .get(kind);
        let Some(height) = answer else {
            return Ok((None, None));
        };
        let Some(child) = child else {
            return Ok((answer, Some([synthetic(height); 2])));
        };
        let child_block = if stretch {
            let capped = height.min(natural.and_then(|triple| triple.maximum).unwrap_or(height));
            BlockQuestion::Range(Range::exact(capped))
        } else if natural
            .and_then(|triple| triple.get(kind))
            .is_some_and(|size| size <= height)
        {
            BlockQuestion::Kind(kind)
        } else {
            BlockQuestion::Range(Range::up_to(Some(height)))
        };
        let dry = self.eval(
            child,
            Evaluate {
                inline: width,
                block: child_block,
                context,
                ..q
            },
        )?;
        let child_height = finite(child, dry.value.size[1])?;
        let metrics = dry
            .baselines()
            .expect("finite child evaluation has baselines");
        let shift = offset(frame.align[1], height, child_height);
        Ok((
            answer,
            Some(donor_baselines(node, height, false, [(shift, metrics)])?),
        ))
    }

    pub(super) fn measure_frame(
        &mut self,
        node: &'tree Node,
        frame: &Frame,
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        let child = child(node)?;
        let [inline, block] = self.frame_limits(node, frame, offer.context)?;
        let fixed = [inline.fixed(), block.fixed()];
        let inline_range = offer.bounds(Axis::Inline);
        let block_range = offer.bounds(Axis::Block);
        let child_context = offer.context.with_percent([
            inline_range
                .singleton()
                .or_else(|| fixed[0].map(|fixed| inline_range.clamp(fixed))),
            block_range
                .singleton()
                .or_else(|| fixed[1].map(|fixed| block_range.clamp(fixed))),
        ]);

        let sizing = self.frame_inline_sizing(
            child,
            inline_range.singleton(),
            inline,
            offer.context.with_percent(fixed),
        )?;
        let (width, inline_limits) = if let Some(width) = inline_range.singleton() {
            (width, None)
        } else {
            let limits = inline.apply(node, sizing.unwrap_or(Triple::ZERO))?;
            (
                inline.choose(node, inline_range, limits, self.mode)?,
                Some(limits),
            )
        };
        let natural_inline = self.frame_inline_at(child, child_context, sizing)?;
        let inline_limits = match inline_limits {
            Some(limits) => limits,
            None => inline.apply(node, natural_inline)?,
        };
        let child_width = inline_assignment(frame.align[0], width, natural_inline);
        let natural_block = if block.needs_child() || frame.align[1] == Align::Stretch {
            self.frame_child_triple(child, Axis::Block, Some(child_width), child_context)?
        } else {
            Triple::ZERO
        };
        let block_limits = block.apply(node, natural_block)?;
        let height = match block_range.singleton() {
            Some(height) => height,
            None => block.choose(node, block_range, block_limits, self.mode)?,
        };

        let mut children = Vec::new();
        if let Some(child) = child {
            let cross = if frame.align[1] == Align::Stretch {
                Range::exact(height.min(natural_block.maximum.unwrap_or(Length::MAX)))
            } else {
                Range::up_to(Some(height))
            };
            let mut placed = self.place(
                child,
                Offer {
                    axis: Axis::Inline,
                    definite: child_width,
                    cross,
                    context: child_context,
                },
                [offset(frame.align[0], width, child_width), 0],
                phase,
            )?;
            placed.offset[1] = offset(frame.align[1], height, placed.layout.size[1]);
            children.push(placed);
        }
        let mut marks = Vec::new();
        self.mark_minimum(node, Axis::Inline, width, inline_limits.minimum, &mut marks);
        self.mark_minimum(node, Axis::Block, height, block_limits.minimum, &mut marks);
        self.finish(node, phase, [width, height], children, [0; 2], marks)
    }
}
