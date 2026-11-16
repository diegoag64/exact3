//! The copied kernel as the interface's first solver, whole and without resumption: a space in,
//! the kernel's layout and publication run to the end, a fragment tree out, reusing every
//! fragment of the previous tree whose node, space and inputs still hold. `compare` is the
//! acceptance check: the fragments, composed back to absolute positions as the scene and its
//! hit test compose them, equal what the kernel published, bit for bit, for every node.
use crate::contract::*;
use exact_kernel::{AxisOffer, Kernel, NodeFlags, NodeType, Offer, ViewId};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::Hasher;
use std::rc::Rc;
use taffy::hook::Event;
use taffy::tree::{LayoutInput, RunMode, SizingMode};
use taffy::AvailableSpace;

/// A seeded fault in reuse (LLP 1177.010 W1). The check runs with `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fault {
    #[default]
    None,
    /// The inputs digest omits each box's content (its text and intrinsic size).
    StaleInputs,
    /// A child handed back keeps the offset its parent gave it in the previous tree, however it
    /// moved.
    StaleOffsets,
    /// Reuse ignores that a box moved (see `origins`).
    Moved,
}

pub struct KernelSolver {
    pub kernel: Kernel,
    pub session: u64,
    serial: u64,
    environment: u64,
    /// The space each box was last laid out under: the copied solver's last layout question.
    spaces: HashMap<ViewId, Space>,
    /// Where each fragment built was, absolute, as bits. The wrapper's offsets are differences of
    /// the kernel's absolute `f32` frames, and the kernel places a child at parent + its own
    /// offset: a difference taken at one origin need not compose back exactly at another. So
    /// the wrapper hands back only a fragment whose box has not moved, which a solver that
    /// produces its offsets itself, or a length that subtracts exactly, does not need.
    origins: RefCell<HashMap<NodeKey, [u32; 2]>>,
    pub fault: Fault,
}

fn axis(a: Available) -> AxisOffer {
    match a {
        Available::Definite(v) => AxisOffer::Definite(v.px()),
        Available::Indefinite | Available::MaxContent => AxisOffer::MaxContent,
        Available::MinContent => AxisOffer::MinContent,
    }
}

/// The space the kernel's root offer is: percentages resolve against the definite axes.
pub fn root_space(width: Available, height: Available, environment: u64) -> Space {
    let basis = |a| match a {
        Available::Definite(v) => Some(v),
        _ => None,
    };
    Space {
        inline: width,
        block: height,
        fixed: [None, None],
        fixed_definite: [true, true],
        content_only: false,
        percent: [basis(width), basis(height)],
        collapse_margins: [false, false],
        exclusions: Rc::new([]),
        fragmentainer: None,
        environment,
    }
}

/// The copied solver's question as a space. Exclusions are the ones the kernel resolved for
/// the box after the solver, which is where a box's flow is decided today.
fn space_of(i: &LayoutInput, exclusions: &[Exclusion], environment: u64) -> Space {
    let available = |a| match a {
        AvailableSpace::Definite(v) => Available::Definite(Length::solved(v)),
        AvailableSpace::MinContent => Available::MinContent,
        AvailableSpace::MaxContent => Available::MaxContent,
    };
    let len = |v: Option<f32>| v.map(Length::solved);
    Space {
        inline: available(i.available_space.width),
        block: available(i.available_space.height),
        fixed: [len(i.known_dimensions.width), len(i.known_dimensions.height)],
        fixed_definite: [i.known_dimensions_are_definite.width, i.known_dimensions_are_definite.height],
        content_only: i.sizing_mode == SizingMode::ContentSize,
        percent: [len(i.parent_size.width), len(i.parent_size.height)],
        collapse_margins: [i.vertical_margins_are_collapsible.start, i.vertical_margins_are_collapsible.end],
        exclusions: exclusions.into(),
        fragmentainer: None,
        environment,
    }
}

thread_local! {
    /// One layout's questions: (solver node, whether answered by computing, the question).
    static ASKED: RefCell<Vec<(u64, bool, LayoutInput)>> = const { RefCell::new(Vec::new()) };
}

fn ask(node: taffy::NodeId, input: &LayoutInput, event: Event) {
    if input.run_mode == RunMode::PerformLayout && event != Event::Hit {
        ASKED.with(|a| a.borrow_mut().push((node.into(), event == Event::Computed, *input)));
    }
}

/// Writes formatted values into a hash.
struct Digest(std::collections::hash_map::DefaultHasher);
impl std::fmt::Write for Digest {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.write(s.as_bytes());
        Ok(())
    }
}

impl KernelSolver {
    pub fn new(kernel: Kernel, session: u64, environment: u64) -> Self {
        KernelSolver { kernel, session, serial: 0, environment, spaces: HashMap::new(), origins: Default::default(), fault: Fault::None }
    }

    /// What the copied kernel can take at a root, or the refusal that names why not.
    fn offer(&self, space: &Space) -> Result<Offer, String> {
        let root = root_space(space.inline, space.block, space.environment);
        if space.percent != root.percent {
            return Err("the copied kernel resolves a root's percentages against its definite \
                        available size; offer the basis as the available size"
                .into());
        }
        if space.fixed != [None, None] || space.content_only || space.collapse_margins != [false, false] {
            return Err("a fixed size or collapsing margins come from a parent the copied \
                        kernel lays out itself; lay out the parent"
                .into());
        }
        if !space.exclusions.is_empty() || space.fragmentainer.is_some() {
            return Err("the copied kernel resolves exclusions and columns inside its own \
                        tree; an inherited one needs a fresh block solver"
                .into());
        }
        if space.environment != self.environment {
            return Err(format!(
                "environment {} is not the kernel's {}; set the region's environment first",
                space.environment, self.environment
            ));
        }
        Ok(Offer { width: axis(space.inline), height: axis(space.block) })
    }

    /// Lay `root` out, recording the space of each box the solver laid out. A box it laid out
    /// again under a box it computed afresh, or not at all there, loses its old space.
    fn lay_out(&mut self, root: ViewId, offer: Offer) -> Result<(), String> {
        ASKED.with(|a| a.borrow_mut().clear());
        taffy::hook::set(Some(ask));
        let result = self.kernel.compute_layout(root, offer);
        taffy::hook::set(None);
        result.map_err(|e| format!("the kernel refused the layout: {e:?}"))?;
        let a = self.kernel.arena();
        let views: HashMap<u64, u32> = a.iter_live().filter_map(|s| a.taffy(s).map(|t| (u64::from(t), s))).collect();
        let (mut asked, mut computed) = (HashMap::new(), HashSet::new());
        for (node, done, input) in ASKED.with(|a| std::mem::take(&mut *a.borrow_mut())) {
            let Some(&slot) = views.get(&node) else { continue };
            if done {
                computed.insert(slot);
            } else {
                asked.insert(a.local_id(slot), space_of(&input, a.flow_shapes(slot), self.environment));
            }
        }
        for slot in computed {
            for &c in a.children(slot) {
                self.spaces.remove(&a.local_id(c));
            }
        }
        self.spaces.extend(asked);
        Ok(())
    }

    /// The digest of everything under `id` its fragment depends on besides its space.
    pub fn inputs(&self, id: ViewId, memo: &mut HashMap<ViewId, Inputs>) -> Inputs {
        use std::fmt::Write;
        if let Some(&i) = memo.get(&id) {
            return i;
        }
        let (k, a) = (&self.kernel, self.kernel.arena());
        let slot = a.slot_of(id).expect("live");
        let mut d = Digest(Default::default());
        let kind = a.node_type(slot);
        let _ = write!(d, "{kind:?}{:?}", a.style(slot).to_taffy(kind, &k.env_of(id)));
        if kind == NodeType::Text {
            let _ = write!(d, "{:?}", a.paragraph(slot));
        }
        if self.fault != Fault::StaleInputs {
            let _ = write!(d, "{:?}{:?}", a.props(slot), a.intrinsic(slot));
        }
        for &c in a.children(slot) {
            d.0.write_u64(self.inputs(a.local_id(c), memo).0);
        }
        let i = Inputs(d.0.finish());
        memo.insert(id, i);
        i
    }

    /// The published layout as fragments, from `root` (laid out under `space`) down, handing
    /// back each fragment of `previous` whose node, space and inputs still hold.
    pub fn fragments(&self, root: ViewId, space: &Space, previous: Option<&Rc<Fragment>>) -> Rc<Fragment> {
        fn index(f: &Rc<Fragment>, held: &mut HashMap<NodeKey, Rc<Fragment>>) {
            held.insert(f.node, f.clone());
            f.children.iter().for_each(|c| index(&c.fragment, held));
        }
        let mut held = HashMap::new();
        previous.into_iter().for_each(|p| index(p, &mut held));
        self.build(root, Some(space.clone()), &held, &mut HashMap::new())
    }

    /// Inline runs are text inside their paragraph's fragment, not boxes, as the scene treats them.
    fn build(&self, id: ViewId, space: Option<Space>, held: &HashMap<NodeKey, Rc<Fragment>>, memo: &mut HashMap<ViewId, Inputs>) -> Rc<Fragment> {
        let k = &self.kernel;
        let n = k.node(id).expect("a laid out node");
        let node = NodeKey { id, generation: n.key.generation };
        let inputs = self.inputs(id, memo);
        let before = held.get(&node);
        let origin = [n.frame.x.to_bits(), n.frame.y.to_bits()];
        let stayed = matches!(self.fault, Fault::Moved | Fault::StaleOffsets) || self.origins.borrow().get(&node) == Some(&origin);
        if let Some(p) = before.filter(|p| space.is_some() && p.space == space && p.inputs == inputs && stayed) {
            return p.clone();
        }
        self.origins.borrow_mut().insert(node, origin);
        let flags = k.arena().flags(k.arena().slot_of(id).expect("live"));
        let sides = |s: Option<(f32, f32, f32, f32)>| {
            let (l, t, r, b) = s.unwrap_or_default();
            [t, r, b, l].map(Length::solved)
        };
        let point = |x, y| Point { x: Length::solved(x), y: Length::solved(y) };
        let size = |w, h| Size { inline: Length::solved(w), block: Length::solved(h) };
        let mut children = Vec::new();
        for c in n.children().into_iter().filter(|&c| !k.node(c).expect("child").is_inline_run()) {
            let f = k.node(c).expect("child").frame;
            let own = space.as_ref().and_then(|_| self.spaces.get(&c).cloned());
            let fragment = self.build(c, own, held, memo);
            let mut offset = point(f.x - n.frame.x, f.y - n.frame.y);
            if self.fault == Fault::StaleOffsets && held.get(&fragment.node).is_some_and(|h| Rc::ptr_eq(h, &fragment)) {
                let old = before.and_then(|p| p.children.iter().find(|o| Rc::ptr_eq(&o.fragment, &fragment)));
                offset = old.map_or(offset, |o| o.offset);
            }
            children.push(Placed { offset, fragment });
        }
        Rc::new(Fragment {
            node,
            space,
            inputs,
            size: size(n.frame.width, n.frame.height),
            overflow: size(n.content.0, n.content.1),
            padding: sides(k.layout_padding(n.key)),
            border: sides(k.resolved_border(n.key)),
            baseline: None,
            field_content: n.field_content_rect().map(|r| (point(r.x, r.y), size(r.width, r.height))),
            flow: n.flow_shapes().into(),
            hidden: flags.has(NodeFlags::HIDDEN),
            provisional: flags.has(NodeFlags::TEXT_PENDING),
            children,
        })
    }
}

impl Solver for KernelSolver {
    fn start(&mut self, node: NodeKey, space: &Space, previous: Option<&Rc<Fragment>>, _budget: Budget) -> Step {
        let offer = match self.offer(space) {
            Ok(offer) => offer,
            Err(e) => return Step::Refused(e),
        };
        let root = self.kernel.roots().contains(&node.id)
            && self.kernel.node(node.id).is_some_and(|n| n.key.generation == node.generation);
        if !root {
            return Step::Refused(format!(
                "node {} is not a live root; the copied kernel lays a subtree out with its root",
                node.id
            ));
        }
        if let Err(e) = self.lay_out(node.id, offer) {
            return Step::Refused(e);
        }
        self.serial += 1;
        let job = JobId { session: self.session, serial: self.serial };
        Step::Done { job, fragment: self.fragments(node.id, space, previous), spent: 1 }
    }

    fn resume(&mut self, job: JobId, _budget: Budget) -> Step {
        Step::Refused(format!("job {job:?} finished in start; the copied solver never yields"))
    }

    fn cancel(&mut self, _job: JobId) {}

    fn intrinsic(&mut self, node: NodeKey) -> Result<Intrinsic, String> {
        let width = |offer| -> Result<Length, String> {
            let mut trial = self.kernel.rehydrate(Box::new(exact_kernel::MonospaceMeasurer::default()));
            trial.compute_layout(node.id, Offer { width: offer, height: AxisOffer::MaxContent })
                .map_err(|e| format!("{e:?}"))?;
            Ok(Length::solved(trial.node(node.id).ok_or("not live")?.frame.width))
        };
        Ok(Intrinsic { min_content: width(AxisOffer::MinContent)?, max_content: width(AxisOffer::MaxContent)? })
    }
}

/// Every difference between the fragment tree under `root` and the kernel's publication, and
/// the number of nodes compared. Positions are composed parent + offset in the fragment's own
/// length type, as the scene's records and its hit test compose them.
pub fn compare(k: &Kernel, root: &Fragment) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    let mut seen = 0;
    let at = k.node(root.node.id).map(|n| n.frame).unwrap_or_default();
    let mut stack = vec![(root, Length::solved(at.x), Length::solved(at.y))];
    while let Some((f, x, y)) = stack.pop() {
        seen += 1;
        let id = f.node.id;
        let Some(n) = k.node(id).filter(|n| n.key.generation == f.node.generation) else {
            out.push(format!("{id}: no live node"));
            continue;
        };
        let fr = n.frame;
        let got = [x, y, f.size.inline, f.size.block, f.overflow.inline, f.overflow.block];
        let want = [fr.x, fr.y, fr.width, fr.height, n.content.0, n.content.1];
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            if g.bits() != w.to_bits() {
                let what = ["x", "y", "width", "height", "overflow width", "overflow height"][i];
                out.push(format!("{id}: {what} {} != published {w}", g.px()));
            }
        }
        let flags = k.arena().flags(k.arena().slot_of(id).expect("live"));
        if f.hidden != flags.has(NodeFlags::HIDDEN) || f.provisional != flags.has(NodeFlags::TEXT_PENDING) {
            out.push(format!("{id}: hidden or provisional differs"));
        }
        let kids: Vec<_> = n.children().into_iter().filter(|&c| !k.node(c).unwrap().is_inline_run()).collect();
        let placed: Vec<_> = f.children.iter().map(|c| c.fragment.node.id).collect();
        if kids != placed {
            out.push(format!("{id}: children {placed:?} != published {kids:?}"));
        }
        for c in n.children().into_iter().filter(|&c| k.node(c).unwrap().is_inline_run()) {
            let fr = k.node(c).unwrap().frame;
            if fr.width != 0.0 || fr.height != 0.0 {
                out.push(format!("{c}: an inline run published a box"));
            }
        }
        for c in f.children.iter().rev() {
            stack.push((&c.fragment, x + c.offset.x, y + c.offset.y));
        }
    }
    (out, seen)
}
