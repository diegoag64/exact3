use super::{geometry::*, *};

fn content(node: &Node, cap: [Extent; 2]) -> Result<&Node, Diagnostic> {
    if cap.into_iter().flatten().any(|cap| cap < 0) {
        return Err(Diagnostic::at(
            node,
            "negative-length",
            "use nonnegative scroll caps",
        ));
    }
    match node.children.as_slice() {
        [child] => Ok(child),
        _ => Err(Diagnostic::at(
            node,
            "scroll-arity",
            "give the scroll one content child",
        )),
    }
}

fn capped(value: Length, cap: Extent) -> Length {
    cap.map_or(value, |cap| value.min(cap))
}

impl<'tree> Pass<'tree, '_> {
    fn content_ideal(
        &mut self,
        node: &'tree Node,
        axis: Axis,
        cross: Extent,
        context: Context,
    ) -> Result<Length, Diagnostic> {
        let size = self.child_answer(node, axis, Kind::Ideal, cross, context)?;
        #[cfg(all(test, debug_assertions))]
        if self.repeat_child_question {
            self.child_answer(node, axis, Kind::Ideal, cross, context)?;
        }
        finite(node, size)
    }

    fn scroll_block_ideal(
        &mut self,
        child: &'tree Node,
        axis: Axis,
        cap: [Extent; 2],
        width: Extent,
        context: Context,
    ) -> Result<Length, Diagnostic> {
        let (width, base) = match (axis, width) {
            (Axis::Block, Some(width)) => (width, Some(width)),
            (axis, _) => {
                let ideal = self.content_ideal(child, Axis::Inline, None, context)?;
                if axis == Axis::Block {
                    let width = capped(ideal, cap[0]);
                    (width, Some(width))
                } else {
                    (ideal, None)
                }
            }
        };
        let context = context.with_percent([base, None]);
        Ok(capped(
            self.content_ideal(child, Axis::Block, Some(width), context)?,
            cap[1],
        ))
    }

    pub(super) fn scroll_answer(
        &mut self,
        node: &'tree Node,
        axis: Axis,
        cap: [Extent; 2],
        q: Question,
    ) -> Result<Extent, Diagnostic> {
        let child = content(node, cap)?;
        let context = q.context.with_percent([None; 2]);
        match (q.kind, q.axis) {
            (Kind::Minimum, _) => Ok(Some(0)),
            (Kind::Maximum, axis) => Ok(cap[axis.index()]),
            (Kind::Ideal, Axis::Inline) => Ok(Some(capped(
                self.content_ideal(child, Axis::Inline, None, context)?,
                cap[0],
            ))),
            (Kind::Ideal, Axis::Block) => self
                .scroll_block_ideal(child, axis, cap, q.cross, context)
                .map(Some),
        }
    }

    pub(super) fn measure_scroll(
        &mut self,
        node: &'tree Node,
        axis: Axis,
        cap: [Extent; 2],
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        let child = content(node, cap)?;
        let [inline, block] = offer.ranges();
        let block_base = if axis == Axis::Inline {
            block.singleton()
        } else {
            None
        };
        let context = offer.context.with_percent([None, block_base]);
        let width = match inline.singleton() {
            Some(width) => width,
            None => inline.clamp(capped(
                self.content_ideal(child, Axis::Inline, None, context)?,
                cap[0],
            )),
        };
        let height = match block.singleton() {
            Some(height) => height,
            None => block.clamp(self.scroll_block_ideal(child, axis, cap, Some(width), context)?),
        };
        let size = [width, height];

        let cross_axis = axis.other();
        let definite = size[cross_axis.index()];
        let mut bases = [None; 2];
        bases[cross_axis.index()] = Some(definite);
        let context = context.with_percent(bases);
        let mut cross = Range::up_to(None);
        if grow_weight(child)?.numerator > 0 {
            check_unbounded_grow(child, self.mode)?;
            let size = self.child_answer(child, axis, Kind::Minimum, bases[0], context)?;
            cross = Range::exact(finite(child, size)?);
        }
        let child = self.place(
            child,
            Offer {
                axis: cross_axis,
                definite,
                cross,
                context,
            },
            [0; 2],
            phase,
        )?;
        self.finish(node, phase, size, vec![child], [0; 2], Vec::new())
    }
}

impl Fragment {
    pub fn scroll_range(&self, axis: Axis) -> Option<Size> {
        let i = axis.index();
        self.scrollable.map(|content| {
            [
                content.start[i].min(0),
                (content.end[i] - self.size[i]).max(0),
            ]
        })
    }
}

/// One logical axis, relative to the nearest scrollport's content origin.
pub struct Sticky {
    pub viewport: Length,
    pub scroll_offset: Length,
    pub containing: Size,
    pub normal: Length,
    pub size: Length,
    pub insets: [Extent; 2],
}

pub struct StickyPlacement {
    pub start: Length,
    pub view: Size,
    pub insets: Size,
}

impl Sticky {
    pub fn present(self, node: &Node) -> Result<StickyPlacement, Diagnostic> {
        let [start, end] = self.insets;
        let start_inset = i128::from(start.unwrap_or(0));
        let end_inset = i128::from(end.unwrap_or(0))
            .min(i128::from(self.viewport) - start_inset - i128::from(self.size));
        let view_end = i128::from(self.viewport) - end_inset;
        let scroll = i128::from(self.scroll_offset);
        let normal = i128::from(self.normal);
        let lower = i128::from(self.containing[0]).min(normal);
        let upper = (i128::from(self.containing[1]) - i128::from(self.size)).max(normal);
        let mut position = normal;
        if start.is_some() {
            position = position.max(scroll + start_inset);
        }
        if end.is_some() {
            position = position.min(scroll + view_end - i128::from(self.size));
        }
        Ok(StickyPlacement {
            start: length(node, position.clamp(lower, upper))?,
            view: [length(node, start_inset)?, length(node, view_end)?],
            insets: [length(node, start_inset)?, length(node, end_inset)?],
        })
    }
}
