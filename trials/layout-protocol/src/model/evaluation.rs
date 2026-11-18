use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Final,
    Dry(Selection),
}

pub(super) struct Layout {
    pub size: Size,
    pub baselines: [Baseline; 2],
    pub visible_overflow: Rect,
    pub scrollable: Option<Rect>,
    pub diagnostics: Vec<Diagnostic>,
    pub provisional: bool,
    pub children: Vec<Placement>,
}

impl Layout {
    pub(super) fn publish(self, node: &Node, offer: Offer) -> Fragment {
        let [first, last] = self.baselines;
        Fragment {
            node: node.id.clone(),
            offer,
            direction: node.direction,
            size: self.size,
            first,
            last,
            children: self.children,
            visible_overflow: self.visible_overflow,
            scrollable: self.scrollable,
            provisional: self.provisional,
            diagnostics: self.diagnostics,
        }
    }
}

pub(super) struct Child<'tree> {
    pub node: &'tree Node,
    pub offer: Offer,
    pub offset: Size,
    pub layout: Layout,
}

impl Child<'_> {
    pub fn publish(self) -> Placement {
        Placement {
            offset: self.offset,
            fragment: self.layout.publish(self.node, self.offer),
        }
    }
}

#[derive(Clone)]
pub(super) struct Dry {
    pub value: Evaluation,
    ink: Rect,
}

impl Dry {
    pub fn intrinsic(inline: Length, block: Extent, metrics: Option<[Baseline; 2]>) -> Self {
        let [first, last] = metrics.map_or([None; 2], |metrics| metrics.map(Some));
        Self {
            value: Evaluation {
                size: [Some(inline), block],
                first,
                last,
                provisional: false,
                diagnostics: Vec::new(),
            },
            ink: Rect {
                start: [0; 2],
                end: [0; 2],
            },
        }
    }

    pub fn baselines(&self) -> Option<[Baseline; 2]> {
        Some([self.value.first?, self.value.last?])
    }

    pub fn into_layout(self) -> Layout {
        Layout {
            size: self
                .value
                .size
                .map(|size| size.expect("range evaluation is finite")),
            baselines: self
                .baselines()
                .expect("range evaluation has both baselines"),
            visible_overflow: self.ink,
            scrollable: None,
            diagnostics: self.value.diagnostics,
            provisional: self.value.provisional,
            children: Vec::new(),
        }
    }
}

impl From<Layout> for Dry {
    fn from(layout: Layout) -> Self {
        let mut result =
            Self::intrinsic(layout.size[0], Some(layout.size[1]), Some(layout.baselines));
        result.value.diagnostics = layout.diagnostics;
        result.value.provisional = layout.provisional;
        result.ink = layout.visible_overflow;
        result
    }
}

pub(super) type EvaluationKey = (*const Node, u64, u64, Offer, Option<Kind>, Selection);

impl<'tree> Pass<'tree, '_> {
    pub(super) fn eval(&mut self, node: &'tree Node, q: Evaluate) -> Result<Dry, Diagnostic> {
        let (cross, kind) = match q.block {
            BlockQuestion::Kind(kind) => (Range::up_to(None), Some(kind)),
            BlockQuestion::Range(range) => (range, None),
        };
        let offer = Offer {
            axis: Axis::Inline,
            definite: q.inline,
            cross,
            context: q.context,
        };
        self.eval_offer(node, offer, kind, q.selection)
    }

    pub(super) fn eval_offer(
        &mut self,
        node: &'tree Node,
        offer: Offer,
        kind: Option<Kind>,
        selection: Selection,
    ) -> Result<Dry, Diagnostic> {
        offer.validate(node)?;
        let key = (
            std::ptr::from_ref(node),
            node.subtree_stamp,
            self.measurement_revision,
            offer,
            kind,
            selection,
        );
        #[cfg(debug_assertions)]
        {
            let counts = self.work.node(node);
            counts.requests += 1;
            counts.evaluations += 1;
            counts.distinct_keys += usize::from(self.requested_evaluations.insert(key));
        }
        if let Some(result) = self.evaluations.get(&key) {
            #[cfg(debug_assertions)]
            {
                self.work.node(node).hits += 1;
            }
            self.provisional |= result.value.provisional;
            return Ok(result.clone());
        }
        if let Some(result) = self
            .settled
            .as_ref()
            .and_then(|cache| cache.evaluations.get(&key))
        {
            #[cfg(debug_assertions)]
            {
                let counts = self.work.node(node);
                counts.hits += 1;
                counts.settled_hits += 1;
            }
            let replay = result.clone();
            self.evaluations.insert(key, replay.clone());
            return Ok(replay);
        }
        #[cfg(debug_assertions)]
        {
            let counts = self.work.node(node);
            counts.computed += 1;
            counts.computed_evaluations += 1;
        }
        let result = self.with_provisional(
            |pass| match kind {
                None => pass
                    .arrange(node, offer, Phase::Dry(selection))
                    .map(Into::into),
                Some(kind) => pass.evaluate_kind(
                    node,
                    Evaluate {
                        inline: offer.definite,
                        block: BlockQuestion::Kind(kind),
                        context: offer.context,
                        selection,
                    },
                    kind,
                ),
            },
            |dry| &mut dry.value.provisional,
        )?;
        self.evaluations.insert(key, result.clone());
        Ok(result)
    }

    pub(super) fn delegated_answer(
        &mut self,
        child: &'tree Node,
        mut q: Question,
    ) -> Result<Extent, Diagnostic> {
        if q.axis == Axis::Block && q.cross.is_none() {
            let context = q.context.with_percent([None; 2]);
            q.cross = self.child_answer(child, Axis::Inline, Kind::Ideal, None, context)?;
        }
        q.context = q.context.with_percent([q.cross, None]);
        Ok(self.ask(child, q)?.size)
    }

    fn delegated_kind(
        &mut self,
        child: &'tree Node,
        q: Evaluate,
    ) -> Result<(Extent, Option<[Baseline; 2]>), Diagnostic> {
        let dry = self.eval(
            child,
            Evaluate {
                context: q.context.with_percent([Some(q.inline), None]),
                ..q
            },
        )?;
        Ok((dry.value.size[1], dry.baselines()))
    }

    fn evaluate_kind(
        &mut self,
        node: &'tree Node,
        q: Evaluate,
        kind: Kind,
    ) -> Result<Dry, Diagnostic> {
        let (height, metrics) = match &node.builtin {
            Builtin::Spacer => {
                let block = spacer(node)?.get(kind);
                (block, block.map(|height| [synthetic(height); 2]))
            }
            Builtin::FixedBox(size) => {
                let height = fixed_box(node, *size)?[1];
                (Some(height), Some([synthetic(height); 2]))
            }
            Builtin::Control { size, baselines } => {
                let height = fixed_box(node, *size)?[1];
                (Some(height), Some(tagged_baselines(*baselines, height)))
            }
            Builtin::Layer { sizing } => {
                self.delegated_kind(layer::sizing_child(node, sizing)?, q)?
            }
            Builtin::Fits => self.delegated_kind(
                fits::first_alternative(node)?,
                Evaluate {
                    selection: Selection::Intrinsic,
                    ..q
                },
            )?,
            Builtin::Scroll { axis, cap } => {
                let block = self.scroll_answer(node, *axis, *cap, block_question(q, kind))?;
                (block, block.map(|height| [synthetic(height); 2]))
            }
            Builtin::Grid(grid) => return self.grid_kind(node, grid, q, kind),
            Builtin::Text(text) => self.text_kind(node, text, q)?,
            Builtin::Padding(edges) => self.padding_kind(node, *edges, q)?,
            Builtin::Frame(frame) => self.frame_kind(node, frame, q, kind)?,
            Builtin::Row(style) => self.stack_kind(node, style, q, kind, Axis::Inline)?,
            Builtin::Column(style) => self.stack_kind(node, style, q, kind, Axis::Block)?,
            Builtin::Wrap(style) => {
                self.wrap_block(node, style, block_question(q, kind), Some(q.selection))?
            }
        };
        Ok(Dry::intrinsic(q.inline, height, metrics))
    }
}

pub(super) fn block_question(q: Evaluate, kind: Kind) -> Question {
    Question {
        axis: Axis::Block,
        kind,
        cross: Some(q.inline),
        context: q.context,
    }
}
