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
            scrollable: None,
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

pub(super) type EvaluationKey = (*const Node, u64, Evaluate);

impl<'tree> Pass<'tree, '_> {
    pub(super) fn eval(&mut self, node: &'tree Node, q: Evaluate) -> Result<Dry, Diagnostic> {
        let offer = Offer {
            axis: Axis::Inline,
            definite: q.inline,
            cross: match q.block {
                BlockQuestion::Kind(_) => Range::up_to(None),
                BlockQuestion::Range(range) => range,
            },
            context: q.context,
        };
        offer.validate(node)?;
        let key = (std::ptr::from_ref(node), node.subtree_stamp, q);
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
        #[cfg(debug_assertions)]
        {
            let counts = self.work.node(node);
            counts.computed += 1;
            counts.computed_evaluations += 1;
        }
        let result = self.with_provisional(
            |pass| match q.block {
                BlockQuestion::Range(_) => pass
                    .arrange(node, offer, Phase::Dry(q.selection))
                    .map(Into::into),
                BlockQuestion::Kind(kind) => pass.evaluate_kind(node, q, kind),
            },
            |dry| &mut dry.value.provisional,
        )?;
        self.evaluations.insert(key, result.clone());
        Ok(result)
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
            Builtin::Text(text) => self.text_kind(node, text, q)?,
            Builtin::Padding(edges) => self.padding_kind(node, *edges, q)?,
            Builtin::Frame(frame) => self.frame_kind(node, frame, q, kind)?,
            Builtin::Row(style) => self.stack_kind(node, style, q, kind, Axis::Inline)?,
            Builtin::Column(style) => self.stack_kind(node, style, q, kind, Axis::Block)?,
            Builtin::Wrap(style) => {
                self.wrap_block(node, style, block_question(q, kind), Some(q.selection))?
            }
            _ => return Err(pending(node)),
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
