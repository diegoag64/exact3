//! Track B's reference protocol and solver.
mod allocation;
mod environment;
pub use environment::inset_edges;
mod evaluation;
mod fits;
mod frame;
mod geometry;
mod grid;
pub use grid::{Grid, GridItem, GridWork};
mod interface;
mod layer;
mod padding;
mod scroll;
pub use scroll::{Sticky, StickyPlacement};
mod stack;
mod text;
pub use interface::*;

use evaluation::{Child, Dry, EvaluationKey, Layout, Phase};
use geometry::*;
use std::collections::HashMap;

#[cfg(debug_assertions)]
mod counts;
#[cfg(debug_assertions)]
pub use counts::{Counts, Work};
#[cfg(debug_assertions)]
use std::collections::HashSet;

#[cfg(test)]
mod acceptance;

/// One immutable tree snapshot and its pass-local answers.
pub struct Pass<'tree, 'text> {
    root: &'tree Node,
    text: &'text mut dyn TextMeasurer,
    mode: Mode,
    answers: HashMap<AnswerKey, Answer>,
    evaluations: HashMap<EvaluationKey, Dry>,
    settled: Option<SettledMemo>,
    grid_probes: HashMap<grid::ProbeKey, grid::ProbeResult>,
    text_metrics: HashMap<text::MetricKey, exact_kernel::TextMetrics>,
    measurement_revision: u64,
    provisional: bool,
    #[cfg(debug_assertions)]
    work: Work,
    #[cfg(debug_assertions)]
    requested_keys: HashSet<AnswerKey>,
    #[cfg(debug_assertions)]
    requested_evaluations: HashSet<EvaluationKey>,
    #[cfg(all(test, debug_assertions))]
    double_child_measurement: bool,
    #[cfg(all(test, debug_assertions))]
    repeat_text_question: bool,
    #[cfg(all(test, debug_assertions))]
    repartition_wrap: bool,
    #[cfg(all(test, debug_assertions))]
    repeat_child_question: bool,
    #[cfg(test)]
    retain_provisional_answers: bool,
    #[cfg(test)]
    grid_seed: grid::GridSeed,
    #[cfg(test)]
    grid_trace: Option<grid::GridTrace>,
    #[cfg(all(test, debug_assertions))]
    repeat_grid_probe: bool,
}

type AnswerKey = (*const Node, u64, u64, Question);

#[derive(Default)]
struct SettledMemo {
    answers: HashMap<AnswerKey, Answer>,
    evaluations: HashMap<EvaluationKey, Dry>,
}

impl<'tree, 'text> Pass<'tree, 'text> {
    pub fn new(root: &'tree Node, text: &'text mut dyn TextMeasurer, mode: Mode) -> Self {
        Self {
            root,
            text,
            mode,
            answers: HashMap::new(),
            evaluations: HashMap::new(),
            settled: None,
            grid_probes: HashMap::new(),
            text_metrics: HashMap::new(),
            measurement_revision: 0,
            provisional: false,
            #[cfg(debug_assertions)]
            work: Work::default(),
            #[cfg(debug_assertions)]
            requested_keys: HashSet::new(),
            #[cfg(debug_assertions)]
            requested_evaluations: HashSet::new(),
            #[cfg(all(test, debug_assertions))]
            double_child_measurement: false,
            #[cfg(all(test, debug_assertions))]
            repeat_text_question: false,
            #[cfg(all(test, debug_assertions))]
            repartition_wrap: false,
            #[cfg(all(test, debug_assertions))]
            repeat_child_question: false,
            #[cfg(test)]
            retain_provisional_answers: false,
            #[cfg(test)]
            grid_seed: grid::GridSeed::None,
            #[cfg(test)]
            grid_trace: None,
            #[cfg(all(test, debug_assertions))]
            repeat_grid_probe: false,
        }
    }

    /// Keep accepted geometry answers across snapshots of this immutable tree.
    /// The caller supplies a new environment revision when geometry inputs change.
    pub fn with_settled_cache(mut self) -> Self {
        self.settled = Some(SettledMemo::default());
        self
    }

    #[cfg(debug_assertions)]
    pub fn work(&self) -> &Work {
        &self.work
    }

    pub fn measure(&mut self, offer: Offer) -> Result<Fragment, Diagnostic> {
        self.snapshot(|pass| {
            pass.measure_node(pass.root, offer)
                .map(|layout| layout.publish(pass.root, offer))
        })
    }

    pub fn intrinsic(
        &mut self,
        node: &'tree Node,
        question: Question,
    ) -> Result<Answer, Diagnostic> {
        self.snapshot(|pass| pass.ask(node, question))
    }

    /// Query one snapshot. A refused question discards new answers from the entire batch.
    pub fn intrinsic_batch(
        &mut self,
        questions: &[(&'tree Node, Question)],
    ) -> Result<Vec<Answer>, Diagnostic> {
        self.snapshot(|pass| {
            questions
                .iter()
                .map(|&(node, q)| pass.ask(node, q))
                .collect()
        })
    }

    fn snapshot<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<T, Diagnostic> {
        #[cfg(debug_assertions)]
        self.reset_work();
        self.measurement_revision = self.text.measure_revision();
        let result = run(self);
        #[cfg(test)]
        let retain_provisional = self.retain_provisional_answers;
        #[cfg(not(test))]
        let retain_provisional = false;
        if let Some(settled) = self.settled.as_mut().filter(|_| result.is_ok()) {
            for (key, answer) in self.answers.drain() {
                if !answer.provisional || retain_provisional {
                    settled.answers.entry(key).or_insert(answer);
                }
            }
            for (key, dry) in self.evaluations.drain() {
                if !dry.value.provisional {
                    settled.evaluations.entry(key).or_insert(dry);
                }
            }
        } else {
            self.answers.clear();
            self.evaluations.clear();
        }
        self.text_metrics.clear();
        self.grid_probes.clear();
        self.provisional = false;
        result
    }

    fn with_provisional<T>(
        &mut self,
        compute: impl FnOnce(&mut Self) -> Result<T, Diagnostic>,
        flag: impl FnOnce(&mut T) -> &mut bool,
    ) -> Result<T, Diagnostic> {
        let outer = std::mem::take(&mut self.provisional);
        let mut result = compute(self);
        let pending = std::mem::replace(&mut self.provisional, outer);
        if let Ok(value) = &mut result {
            let flag = flag(value);
            *flag |= pending;
            self.provisional |= *flag;
        }
        result
    }

    pub fn evaluate(
        &mut self,
        node: &'tree Node,
        request: Evaluate,
    ) -> Result<Evaluation, Diagnostic> {
        self.snapshot(|pass| pass.eval(node, request).map(|dry| dry.value))
    }

    #[cfg(debug_assertions)]
    fn reset_work(&mut self) {
        self.work.0.clear();
        self.requested_keys.clear();
        self.requested_evaluations.clear();
    }

    fn ask(&mut self, node: &'tree Node, mut question: Question) -> Result<Answer, Diagnostic> {
        question.context.validate(node)?;
        if question.cross.is_some_and(|cross| cross < 0) {
            return Err(Diagnostic::at(
                node,
                "negative-length",
                format!("use a nonnegative cross size, got {:?}", question.cross),
            ));
        }
        if question.axis == Axis::Inline && !matches!(node.builtin, Builtin::Grid(_)) {
            question.cross = None;
        }
        let key = (
            std::ptr::from_ref(node),
            node.subtree_stamp,
            self.measurement_revision,
            question,
        );
        #[cfg(debug_assertions)]
        {
            let counts = self.work.node(node);
            counts.requests += 1;
            counts.distinct_keys += usize::from(self.requested_keys.insert(key));
        }
        if let Some(&answer) = self.answers.get(&key) {
            #[cfg(debug_assertions)]
            {
                self.work.node(node).hits += 1;
            }
            self.provisional |= answer.provisional;
            return Ok(answer);
        }
        if let Some(&answer) = self
            .settled
            .as_ref()
            .and_then(|cache| cache.answers.get(&key))
        {
            #[cfg(debug_assertions)]
            {
                let counts = self.work.node(node);
                counts.hits += 1;
                counts.settled_hits += 1;
            }
            self.answers.insert(key, answer);
            self.provisional |= answer.provisional;
            return Ok(answer);
        }
        #[cfg(debug_assertions)]
        {
            self.work.node(node).computed += 1;
        }
        let answer = self.with_provisional(
            |pass| {
                let size = pass.answer_size(node, question)?;
                Ok(Answer {
                    size,
                    provisional: false,
                })
            },
            |answer| &mut answer.provisional,
        )?;
        self.answers.insert(key, answer);
        Ok(answer)
    }

    fn answer_size(&mut self, node: &'tree Node, q: Question) -> Result<Extent, Diagnostic> {
        match &node.builtin {
            Builtin::FixedBox(size) | Builtin::Control { size, .. } => {
                Ok(Some(fixed_box(node, *size)?[q.axis.index()]))
            }
            Builtin::Padding(edges) => self.padding_answer(node, *edges, q),
            Builtin::Frame(frame) => self.frame_answer(node, frame, q),
            Builtin::Spacer => Ok(spacer(node)?.get(q.kind)),
            Builtin::Row(style) => self.stack_answer(node, style, q, Axis::Inline),
            Builtin::Column(style) => self.stack_answer(node, style, q, Axis::Block),
            Builtin::Wrap(style) => self.wrap_answer(node, style, q),
            Builtin::Layer { sizing } => {
                self.delegated_answer(layer::sizing_child(node, sizing)?, q)
            }
            Builtin::Fits => self.delegated_answer(fits::first_alternative(node)?, q),
            Builtin::Scroll { axis, cap } => self.scroll_answer(node, *axis, *cap, q),
            Builtin::Grid(grid) => self.grid_answer(node, grid, q),
            Builtin::Text(text) => self.text_answer(node, text, q),
        }
    }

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

    fn triple(
        &mut self,
        node: &'tree Node,
        axis: Axis,
        cross: Option<Length>,
        context: Context,
    ) -> Result<Triple, Diagnostic> {
        let mut values = [None; 3];
        for kind in Kind::ALL {
            values[kind as usize] = self
                .ask(
                    node,
                    Question {
                        axis,
                        kind,
                        cross,
                        context,
                    },
                )?
                .size;
        }
        Ok(Triple {
            minimum: finite(node, values[0])?,
            ideal: finite(node, values[1])?,
            maximum: values[2],
        })
    }

    fn measure_node(&mut self, node: &'tree Node, offer: Offer) -> Result<Layout, Diagnostic> {
        offer.validate(node)?;
        #[cfg(debug_assertions)]
        {
            self.work.node(node).measurements += 1;
        }
        self.with_provisional(
            |pass| pass.arrange(node, offer, Phase::Final),
            |f| &mut f.provisional,
        )
    }

    fn arrange(
        &mut self,
        node: &'tree Node,
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        match &node.builtin {
            Builtin::Padding(edges) => self.measure_padding(node, *edges, offer, phase),
            Builtin::Frame(frame) => self.measure_frame(node, frame, offer, phase),
            Builtin::Spacer => {
                spacer(node)?;
                self.measure_fixed_box(node, offer, phase, [0; 2])
            }
            Builtin::Row(style) => self.measure_row(node, style, offer, phase),
            Builtin::Column(style) => self.measure_column(node, style, offer, phase),
            Builtin::Wrap(style) => self.measure_wrap(node, style, offer, phase),
            Builtin::FixedBox(size) => {
                self.measure_fixed_box(node, offer, phase, fixed_box(node, *size)?)
            }
            Builtin::Control { size, baselines } => {
                let mut layout =
                    self.measure_fixed_box(node, offer, phase, fixed_box(node, *size)?)?;
                layout.baselines = tagged_baselines(*baselines, layout.size[1]);
                Ok(layout)
            }
            Builtin::Layer { sizing } => self.measure_layer(node, sizing, offer, phase),
            Builtin::Fits => self.measure_fits(node, offer, phase),
            Builtin::Scroll { axis, cap } => self.measure_scroll(node, *axis, *cap, offer, phase),
            Builtin::Grid(grid) => self.measure_grid(node, grid, offer, phase),
            Builtin::Text(text) => self.measure_text(node, text, offer, phase),
        }
    }

    fn measure_fixed_box(
        &self,
        node: &Node,
        offer: Offer,
        phase: Phase,
        natural: Size,
    ) -> Result<Layout, Diagnostic> {
        let size = Axis::ALL.map(|axis| offer.bounds(axis).clamp(natural[axis.index()]));
        self.finish_box(node, phase, size, natural, Vec::new())
    }

    fn place(
        &mut self,
        node: &'tree Node,
        offer: Offer,
        offset: Size,
        phase: Phase,
    ) -> Result<Child<'tree>, Diagnostic> {
        let layout = match phase {
            Phase::Final => self.measure_node(node, offer)?,
            Phase::Dry(selection) => self.eval_offer(node, offer, None, selection)?.into_layout(),
        };
        #[cfg(all(test, debug_assertions))]
        if phase == Phase::Final && self.double_child_measurement {
            self.measure_node(node, offer)?;
        }
        Ok(Child {
            node,
            offer,
            offset,
            layout,
        })
    }
}

#[derive(Clone, Copy)]
struct Triple {
    minimum: Length,
    ideal: Length,
    maximum: Extent,
}

impl Triple {
    const ZERO: Self = Self {
        minimum: 0,
        ideal: 0,
        maximum: Some(0),
    };

    fn get(self, kind: Kind) -> Extent {
        match kind {
            Kind::Minimum => Some(self.minimum),
            Kind::Ideal => Some(self.ideal),
            Kind::Maximum => self.maximum,
        }
    }
}

fn fixed_box(node: &Node, size: Size) -> Result<Size, Diagnostic> {
    if size.into_iter().any(|size| size < 0) {
        return Err(Diagnostic::at(
            node,
            "negative-length",
            format!("use nonnegative box sizes, got {size:?}"),
        ));
    }
    Ok(size)
}

fn spacer(node: &Node) -> Result<Triple, Diagnostic> {
    if !node.children.is_empty() {
        return Err(Diagnostic::at(
            node,
            "spacer-arity",
            "remove the spacer's children",
        ));
    }
    Ok(Triple {
        maximum: None,
        ..Triple::ZERO
    })
}
