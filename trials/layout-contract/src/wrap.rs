//! The copied kernel as the interface's first solver, whole and without resumption: a space in,
//! the kernel's layout and publication run to the end, a fragment tree out. `compare` is the
//! acceptance check: the fragments, composed back to absolute positions as the scene and its
//! hit test compose them, equal what the kernel published, bit for bit, for every node.
use crate::contract::*;
use exact_kernel::{AxisOffer, Kernel, NodeFlags, Offer, ViewId};
use std::rc::Rc;

pub struct KernelSolver {
    pub kernel: Kernel,
    pub session: u64,
    serial: u64,
    environment: u64,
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
        collapse_margins: false,
        exclusions: Rc::new([]),
        fragmentainer: None,
        environment,
    }
}

impl KernelSolver {
    pub fn new(kernel: Kernel, session: u64, environment: u64) -> Self {
        KernelSolver { kernel, session, serial: 0, environment }
    }

    /// What the copied kernel can take at a root, or the refusal that names why not.
    fn offer(&self, space: &Space) -> Result<Offer, String> {
        let root = root_space(space.inline, space.block, space.environment);
        if space.percent != root.percent {
            return Err("the copied kernel resolves a root's percentages against its definite \
                        available size; offer the basis as the available size"
                .into());
        }
        if space.fixed != [None, None] || space.content_only || space.collapse_margins {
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

    /// The published layout as fragments, from `id` down. Inline runs are text inside their
    /// paragraph's fragment, not boxes, as the scene treats them.
    pub fn fragment(&self, id: ViewId) -> Rc<Fragment> {
        let k = &self.kernel;
        let n = k.node(id).expect("a laid out node");
        let flags = k.arena().flags(k.arena().slot_of(id).expect("live"));
        let sides = |s: Option<(f32, f32, f32, f32)>| {
            let (l, t, r, b) = s.unwrap_or_default();
            [t, r, b, l].map(Length::solved)
        };
        let point = |x, y| Point { x: Length::solved(x), y: Length::solved(y) };
        let size = |w, h| Size { inline: Length::solved(w), block: Length::solved(h) };
        let children = n
            .children()
            .into_iter()
            .filter(|&c| !k.node(c).expect("child").is_inline_run())
            .map(|c| {
                let f = k.node(c).expect("child").frame;
                Placed {
                    offset: point(f.x - n.frame.x, f.y - n.frame.y),
                    fragment: self.fragment(c),
                }
            })
            .collect();
        Rc::new(Fragment {
            node: NodeKey { id, generation: n.key.generation },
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
    fn start(&mut self, node: NodeKey, space: &Space, _budget: Budget) -> Step {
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
        if let Err(e) = self.kernel.compute_layout(node.id, offer) {
            return Step::Refused(format!("the kernel refused the layout: {e:?}"));
        }
        self.serial += 1;
        let job = JobId { session: self.session, serial: self.serial };
        Step::Done { job, fragment: self.fragment(node.id), spent: 1 }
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
