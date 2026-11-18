//! Track B's reference protocol and solver.
mod allocation;
mod frame;
mod geometry;
mod interface;
mod padding;
mod stack;
pub use interface::*;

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
    _text: &'text mut dyn TextMeasurer,
    mode: Mode,
    answers: HashMap<AnswerKey, Answer>,
    #[cfg(debug_assertions)]
    work: Work,
    #[cfg(debug_assertions)]
    requested_keys: HashSet<AnswerKey>,
    #[cfg(all(test, debug_assertions))]
    double_child_measurement: bool,
}

type AnswerKey = (*const Node, u64, Question);

impl<'tree, 'text> Pass<'tree, 'text> {
    pub fn new(root: &'tree Node, text: &'text mut dyn TextMeasurer, mode: Mode) -> Self {
        Self {
            root,
            _text: text,
            mode,
            answers: HashMap::new(),
            #[cfg(debug_assertions)]
            work: Work::default(),
            #[cfg(debug_assertions)]
            requested_keys: HashSet::new(),
            #[cfg(all(test, debug_assertions))]
            double_child_measurement: false,
        }
    }

    #[cfg(debug_assertions)]
    pub fn work(&self) -> &Work {
        &self.work
    }

    pub fn measure(&mut self, offer: Offer) -> Result<Fragment, Diagnostic> {
        #[cfg(debug_assertions)]
        self.reset_work();
        let result = self.measure_node(self.root, offer);
        self.answers.clear();
        result
    }

    pub fn intrinsic(
        &mut self,
        node: &'tree Node,
        question: Question,
    ) -> Result<Answer, Diagnostic> {
        #[cfg(debug_assertions)]
        self.reset_work();
        let result = self.ask(node, question);
        self.answers.clear();
        result
    }

    pub fn evaluate(
        &mut self,
        node: &'tree Node,
        request: Evaluate,
    ) -> Result<Evaluation, Diagnostic> {
        #[cfg(debug_assertions)]
        self.reset_work();
        let _ = request;
        Err(pending(node))
    }

    #[cfg(debug_assertions)]
    fn reset_work(&mut self) {
        self.work.0.clear();
        self.requested_keys.clear();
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
        if question.axis == Axis::Inline {
            question.cross = None;
        }
        let key = (std::ptr::from_ref(node), node.subtree_stamp, question);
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
            return Ok(answer);
        }
        #[cfg(debug_assertions)]
        {
            self.work.node(node).computed += 1;
        }
        let answer = match &node.builtin {
            Builtin::FixedBox(size) => Answer {
                size: Some(fixed_box(node, *size)?[question.axis.index()]),
                provisional: false,
            },
            Builtin::Padding(edges) => self.padding_answer(node, *edges, question)?,
            Builtin::Frame(frame) => self.frame_answer(node, frame, question)?,
            Builtin::Spacer => Answer {
                size: spacer(node)?.get(question.kind),
                provisional: false,
            },
            Builtin::Row(style) => self.row_answer(node, style, question)?,
            Builtin::Column(style) => self.column_answer(node, style, question)?,
            _ => return Err(pending(node)),
        };
        self.answers.insert(key, answer);
        Ok(answer)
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

    fn measure_node(&mut self, node: &'tree Node, offer: Offer) -> Result<Fragment, Diagnostic> {
        offer.validate(node)?;
        #[cfg(debug_assertions)]
        {
            self.work.node(node).measurements += 1;
        }
        match &node.builtin {
            Builtin::Padding(edges) => self.measure_padding(node, *edges, offer),
            Builtin::Frame(frame) => self.measure_frame(node, frame, offer),
            Builtin::Spacer => {
                spacer(node)?;
                self.measure_fixed_box(node, offer, [0; 2])
            }
            Builtin::Row(style) => self.measure_row(node, style, offer),
            Builtin::Column(style) => self.measure_column(node, style, offer),
            Builtin::FixedBox(size) => self.measure_fixed_box(node, offer, fixed_box(node, *size)?),
            _ => Err(pending(node)),
        }
    }

    fn measure_fixed_box(
        &self,
        node: &Node,
        offer: Offer,
        natural: Size,
    ) -> Result<Fragment, Diagnostic> {
        let size = Axis::ALL.map(|axis| offer.bounds(axis).clamp(natural[axis.index()]));
        let mut diagnostics = Vec::new();
        for axis in Axis::ALL {
            self.mark_minimum(
                node,
                axis,
                size[axis.index()],
                natural[axis.index()],
                &mut diagnostics,
            );
        }
        self.finish(node, offer, size, Vec::new(), [0; 2], diagnostics)
    }

    fn place(
        &mut self,
        node: &'tree Node,
        offer: Offer,
        offset: Size,
    ) -> Result<Placement, Diagnostic> {
        let fragment = self.measure_node(node, offer)?;
        #[cfg(all(test, debug_assertions))]
        if self.double_child_measurement {
            self.measure_node(node, offer)?;
        }
        Ok(Placement { offset, fragment })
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

fn pending(node: &Node) -> Diagnostic {
    Diagnostic::at(node, "pending-builtin", format!("{:?}", node.builtin))
}
