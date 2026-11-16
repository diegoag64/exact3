//! Layouts after a change: each corpus tree laid out through the interface, changed by one edit
//! the kernel lays out incrementally, and laid out again. Three results must be equal: the
//! kernel's publication after the change, the fragments of a fresh solve of the changed tree,
//! and the fragments of a solve offered the previous fragments for reuse.
use crate::contract::*;
use crate::wrap::{compare, root_space, Fault, KernelSolver};
use crate::Case;
use exact_kernel::{Kernel, MonospaceMeasurer, NodeFlags, NodeType, Op, PropId, PropValue, StyleId, StyleProps, StyleValue, ViewId};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Change {
    /// One text leaf's text, longer.
    Text,
    /// One replaced box's intrinsic size, as a host reports an image's.
    Intrinsic,
    /// One box's authored width.
    Width,
    /// A text inserted as the first child of the changed leaf's parent.
    Insert,
    /// That parent's first child removed.
    Remove,
    /// The root's available width and height exchanged, as on rotation.
    Rotate,
    /// The root's available height less 300 px, as a keyboard takes it.
    Keyboard,
}
pub const CHANGES: [Change; 7] =
    [Change::Text, Change::Intrinsic, Change::Width, Change::Insert, Change::Remove, Change::Rotate, Change::Keyboard];

/// One tree under one change.
#[derive(Default)]
pub struct Outcome {
    /// Each as "tree change: which comparison: node: field values".
    pub differences: Vec<String>,
    /// Fragments in the reused solve's trees, and those handed back from the previous trees.
    pub nodes: usize,
    pub reused: usize,
}

fn mono() -> Box<MonospaceMeasurer> {
    Box::new(MonospaceMeasurer::default())
}

/// The median of the shown boxes `keep` accepts, by view id: a node near the middle of the tree.
fn pick(k: &Kernel, keep: impl Fn(u32) -> bool) -> Option<ViewId> {
    let a = k.arena();
    let mut ids: Vec<ViewId> = a
        .iter_live()
        .filter(|&s| a.frame(s).width > 0.0 && !a.flags(s).has(NodeFlags::HIDDEN) && !a.is_inline_run(s))
        .filter(|&s| keep(s))
        .map(|s| a.local_id(s))
        .collect();
    ids.sort();
    ids.get(ids.len() / 2).copied()
}

/// Apply `change` after a layout at `width` by `height`: the offer to lay out at next, or `None`
/// when the tree has no node the change applies to.
fn apply(k: &mut Kernel, change: Change, width: f32, height: Available) -> Result<Option<(f32, Available)>, String> {
    let a = k.arena();
    let text = |s: u32| a.node_type(s) == NodeType::Text && a.children(s).iter().all(|&c| a.is_inline_run(c));
    let leaf = pick(k, |s| text(s) && a.parent(s).is_some());
    let parent = leaf.and_then(|l| a.parent(a.slot_of(l)?)).filter(|&p| a.node_type(p) != NodeType::Text);
    let children: Vec<ViewId> = parent.map_or(vec![], |p| a.children(p).iter().map(|&c| a.local_id(c)).collect());
    let parent = parent.map(|p| a.local_id(p));
    let Available::Definite(h) = height else { return Err("the corpus offers a definite height".into()) };
    let mut ops = vec![];
    let mut offer = (width, height);
    match change {
        Change::Text => {
            let Some(id) = leaf else { return Ok(None) };
            ops.push(Op::SetProp { id, prop: PropId::Text, value: PropValue::Str("A changed text, longer than the text it replaces".into()) });
        }
        Change::Intrinsic => {
            let Some(id) = pick(k, |s| a.intrinsic(s).is_some()) else { return Ok(None) };
            let (w, h) = a.intrinsic(a.slot_of(id).unwrap()).unwrap();
            k.set_intrinsic_size(id, Some((w + 37.0, h + 11.0))).map_err(|e| format!("{e:?}"))?;
        }
        Change::Width => {
            let Some(id) = pick(k, |s| a.node_type(s) != NodeType::Text && a.parent(s).is_some()) else { return Ok(None) };
            let mut patch = StyleProps::default();
            patch.set_dynamic(StyleId::Width, &StyleValue::Number(123.0)).map_err(|e| format!("{e:?}"))?;
            ops.push(Op::SetStyle { id, patch: Box::new(patch) });
        }
        Change::Insert => {
            let Some(id) = parent else { return Ok(None) };
            let new = 0x7fff_0000;
            ops.extend([
                Op::CreateView { id: new, node_type: NodeType::Text },
                Op::SetProp { id: new, prop: PropId::Text, value: PropValue::Str("An inserted line".into()) },
                Op::SetChildren { id, children: [new].into_iter().chain(children).collect() },
            ]);
        }
        Change::Remove => {
            let Some(&first) = children.first() else { return Ok(None) };
            ops.push(Op::DestroyView { id: first });
        }
        Change::Rotate => offer = (h.px(), Available::Definite(Length::solved(width))),
        Change::Keyboard => offer = (width, Available::Definite(Length::solved(h.px() - 300.0))),
    }
    k.apply(0, 1 << 40, &ops).map_err(|e| format!("{e:?}"))?;
    Ok(Some(offer))
}

fn lay_out(s: &mut KernelSolver, root: ViewId, space: &Space, previous: Option<&Rc<Fragment>>) -> Result<Rc<Fragment>, String> {
    let generation = s.kernel.node(root).ok_or("root gone")?.key.generation;
    match s.start(NodeKey { id: root, generation }, space, previous, Budget(u32::MAX)) {
        Step::Done { fragment, .. } => Ok(fragment),
        other => Err(format!("root {root}: {other:?}")),
    }
}

/// Every difference between two fragment trees, field by field, bit for bit (a value's
/// shortest round-trip text differs exactly when its bits do). The basis is not compared: a
/// reused fragment keeps the space it was laid out under, which equals the current one.
pub fn same(a: &Fragment, b: &Fragment, out: &mut Vec<String>) {
    let id = a.node.id;
    let mut field = |what: &str, x: String, y: String| {
        if x != y {
            out.push(format!("{id}: {what} {x} != {y}"));
        }
    };
    field("node", format!("{:?}", a.node), format!("{:?}", b.node));
    field("size", format!("{:?}", a.size), format!("{:?}", b.size));
    field("overflow", format!("{:?}", a.overflow), format!("{:?}", b.overflow));
    field("padding", format!("{:?}", a.padding), format!("{:?}", b.padding));
    field("border", format!("{:?}", a.border), format!("{:?}", b.border));
    field("baseline", format!("{:?}", a.baseline), format!("{:?}", b.baseline));
    field("field content", format!("{:?}", a.field_content), format!("{:?}", b.field_content));
    field("flow", format!("{:?}", a.flow), format!("{:?}", b.flow));
    field("hidden, provisional", format!("{:?}", (a.hidden, a.provisional)), format!("{:?}", (b.hidden, b.provisional)));
    let ids = |f: &Fragment| f.children.iter().map(|c| c.fragment.node.id).collect::<Vec<_>>();
    field("children", format!("{:?}", ids(a)), format!("{:?}", ids(b)));
    if ids(a) != ids(b) {
        return;
    }
    for (x, y) in a.children.iter().zip(&b.children) {
        let child = x.fragment.node.id;
        if format!("{:?}", x.offset) != format!("{:?}", y.offset) {
            out.push(format!("{child}: offset {:?} != {:?}", x.offset, y.offset));
        }
        same(&x.fragment, &y.fragment, out);
    }
}

/// Fragments in `f`, and those that are the previous tree's own, shared.
fn reuse(f: &Rc<Fragment>, before: &HashMap<NodeKey, *const Fragment>) -> (usize, usize) {
    fn count(f: &Fragment) -> usize {
        1 + f.children.iter().map(|c| count(&c.fragment)).sum::<usize>()
    }
    if before.get(&f.node) == Some(&Rc::as_ptr(f)) {
        let n = count(f);
        return (n, n);
    }
    f.children.iter().map(|c| reuse(&c.fragment, before)).fold((1, 0), |s, r| (s.0 + r.0, s.1 + r.1))
}

/// Lay a case out, apply `change`, and compare the three results. `None` when the change does
/// not apply to the tree.
pub fn after(c: &Case, change: Change, fault: Fault) -> Option<Outcome> {
    let name = format!("{} {change:?}", c.name);
    let failed = |e: String| Some(Outcome { differences: vec![format!("{name}: {e}")], ..Default::default() });
    let mut s = KernelSolver::new(c.kernel.rehydrate(mono()), 1, 0);
    s.fault = fault;
    let roots = s.kernel.roots();
    let space = root_space(Available::Definite(Length::solved(c.width)), c.height, 0);
    let mut before = Vec::new();
    for &r in &roots {
        match lay_out(&mut s, r, &space, None) {
            Ok(f) => before.push(f),
            Err(e) => return failed(e),
        }
    }
    let (width, height) = match apply(&mut s.kernel, change, c.width, c.height) {
        Ok(Some(offer)) => offer,
        Ok(None) => return None,
        Err(e) => return failed(format!("the change was refused: {e}")),
    };
    let space = root_space(Available::Definite(Length::solved(width)), height, 0);
    let mut fresh = KernelSolver::new(s.kernel.rehydrate(mono()), 2, 0);
    let mut out = Outcome::default();
    for (&r, previous) in roots.iter().zip(&before) {
        let mut held = HashMap::new();
        let mut index = vec![previous];
        while let Some(f) = index.pop() {
            held.insert(f.node, Rc::as_ptr(f));
            index.extend(f.children.iter().map(|c| &c.fragment));
        }
        let (b, reused) = match (lay_out(&mut fresh, r, &space, None), lay_out(&mut s, r, &space, Some(previous))) {
            (Ok(b), Ok(reused)) => (b, reused),
            (Err(e), _) | (_, Err(e)) => return failed(e),
        };
        let (n, kept) = reuse(&reused, &held);
        out.nodes += n;
        out.reused += kept;
        let mut d = Vec::new();
        same(&b, &reused, &mut d);
        for (what, d) in [("fresh", compare(&s.kernel, &b).0), ("reused", compare(&s.kernel, &reused).0), ("fresh against reused", d)] {
            out.differences.extend(d.into_iter().map(|d| format!("{name}: {what}: {d}")));
        }
    }
    Some(out)
}

/// One kind of change over a corpus.
pub struct Tally {
    pub change: Change,
    pub pairs: usize,
    /// Trees with no node the change applies to.
    pub skipped: usize,
    pub nodes: usize,
    pub reused: usize,
    pub differences: Vec<String>,
}

impl std::fmt::Display for Tally {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "{:?}: {} trees ({} without a node it applies to), {} fragments, {} reused ({:.1} %), {} differences",
            self.change, self.pairs, self.skipped, self.nodes, self.reused,
            100.0 * self.reused as f64 / self.nodes.max(1) as f64, self.differences.len()
        )
    }
}

/// Every tree of `all` under every change.
pub fn run(all: &[Case], fault: Fault) -> Vec<Tally> {
    CHANGES
        .map(|change| {
            let mut t = Tally { change, pairs: 0, skipped: 0, nodes: 0, reused: 0, differences: vec![] };
            for c in all {
                let Some(o) = after(c, change, fault) else {
                    t.skipped += 1;
                    continue;
                };
                t.pairs += 1;
                t.nodes += o.nodes;
                t.reused += o.reused;
                t.differences.extend(o.differences);
            }
            t
        })
        .into()
}
