//! Readings through the trial's observation point in its copy of the solver: every question
//! the copied kernel asks a node in one pass, the hits a fragment cache would add, and the
//! longest stretch of instructions between points where a job could yield.
use exact_kernel::{Kernel, Offer, ViewId};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use taffy::hook::Event;
use taffy::{AvailableSpace, LayoutInput, NodeId, RunMode};

/// Retired instructions of this process (macOS `proc_pid_rusage`, v4).
pub fn instructions() -> u64 {
    let mut r = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    let status = unsafe { libc::proc_pid_rusage(std::process::id() as i32, 4, r.as_mut_ptr().cast()) };
    assert_eq!(status, 0, "proc_pid_rusage failed; run on macOS");
    let n = unsafe { r.assume_init() }.ri_instructions;
    assert!(n > 0, "the instruction counter is unavailable on this host");
    n
}

/// A question's space without what is asked (size or layout, which axis): the parent's
/// fixed sizes and whether they are definite, percentage bases, available space, whether the
/// node's own sizes apply, and margin collapsing.
pub type SpaceKey = [u32; 12];
pub fn space_key(i: &LayoutInput) -> SpaceKey {
    let o = |v: Option<f32>| v.map_or(u32::MAX, f32::to_bits);
    let a = |v: AvailableSpace| match v {
        AvailableSpace::Definite(v) => v.to_bits(),
        AvailableSpace::MinContent => u32::MAX - 1,
        AvailableSpace::MaxContent => u32::MAX - 2,
    };
    [o(i.known_dimensions.width), o(i.known_dimensions.height), i.known_dimensions_are_definite.width as u32,
     i.known_dimensions_are_definite.height as u32, o(i.parent_size.width), o(i.parent_size.height),
     a(i.available_space.width), a(i.available_space.height), i.sizing_mode as u32,
     i.vertical_margins_are_collapsible.start as u32, i.vertical_margins_are_collapsible.end as u32, 0]
}
/// The space and what is asked of it: a cache's key.
pub fn question_key(i: &LayoutInput) -> SpaceKey {
    let mut k = space_key(i);
    k[11] = (i.run_mode as u32) << 4 | i.axis as u32;
    k
}

#[derive(Clone, Copy)]
pub struct Ev {
    pub node: u64,
    pub event: Event,
    pub input: LayoutInput,
}

thread_local! {
    static EVENTS: RefCell<Vec<Ev>> = const { RefCell::new(Vec::new()) };
    static YIELDS: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static EVERY: Cell<bool> = const { Cell::new(false) };
    static READINGS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn record(node: NodeId, input: &LayoutInput, event: Event) {
    EVENTS.with(|e| e.borrow_mut().push(Ev { node: node.into(), event, input: *input }));
}

/// A reading at each question into, and each answer out of, a yield point.
fn mark(node: NodeId, _: &LayoutInput, _: Event) {
    if EVERY.get() || YIELDS.with(|y| y.borrow().contains(&u64::from(node))) {
        READINGS.with(|r| r.borrow_mut().push(instructions()));
    }
}

/// Every question of one layout, in order.
pub fn questions(k: &mut Kernel, root: ViewId, offer: Offer) -> Vec<Ev> {
    EVENTS.with(|e| e.borrow_mut().clear());
    taffy::hook::set(Some(record));
    let result = k.compute_layout(root, offer);
    taffy::hook::set(None);
    result.expect("layout");
    EVENTS.with(|e| std::mem::take(&mut *e.borrow_mut()))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    pub asked: usize,
    pub computed: usize,
    pub layouts: usize,
    pub spaces: usize,
}

/// Per node: questions asked, answers computed (not from the cache), full layouts, and the
/// distinct spaces asked about.
pub fn tally(events: &[Ev]) -> HashMap<u64, Tally> {
    let mut out: HashMap<u64, Tally> = HashMap::new();
    let mut spaces: HashMap<u64, HashSet<SpaceKey>> = HashMap::new();
    for e in events {
        let t = out.entry(e.node).or_default();
        match e.event {
            Event::Enter => {
                t.asked += 1;
                t.layouts += (e.input.run_mode == RunMode::PerformLayout) as usize;
                spaces.entry(e.node).or_default().insert(space_key(&e.input));
            }
            Event::Computed => t.computed += 1,
            Event::Hit => {}
        }
    }
    for (n, s) in spaces {
        out.get_mut(&n).unwrap().spaces = s.len();
    }
    out
}

/// Questions a fragment cache keyed by (node, question, subtree stamp) would still send to
/// the solver: a question it holds an answer for is answered without entering the subtree.
/// `held` is what earlier passes asked, by node; `changed` the nodes whose subtree changed.
pub fn with_fragment_cache(events: &[Ev], held: &HashMap<u64, HashSet<SpaceKey>>, changed: &HashSet<u64>) -> usize {
    let (mut sent, mut skip_depth, mut depth) = (0, None, 0usize);
    for e in events {
        match e.event {
            Event::Enter => {
                depth += 1;
                if skip_depth.is_some() {
                    continue;
                }
                sent += 1;
                let hit = !changed.contains(&e.node)
                    && held.get(&e.node).is_some_and(|h| h.contains(&question_key(&e.input)));
                if hit {
                    skip_depth = Some(depth);
                }
            }
            Event::Hit | Event::Computed => {
                if skip_depth == Some(depth) {
                    skip_depth = None;
                }
                depth -= 1;
            }
        }
    }
    sent
}

pub fn remember(held: &mut HashMap<u64, HashSet<SpaceKey>>, events: &[Ev]) {
    for e in events.iter().filter(|e| e.event == Event::Enter) {
        held.entry(e.node).or_default().insert(question_key(&e.input));
    }
}

/// Instructions of one layout, with no observer set.
pub fn cost(k: &mut Kernel, root: ViewId, offer: Offer) -> u64 {
    let a = instructions();
    k.compute_layout(root, offer).expect("layout");
    instructions() - a
}

/// The runs of instructions between consecutive yield points (`every`: each question into
/// and answer out of any node; else those of `points`), from the call to its return.
pub fn runs(k: &mut Kernel, root: ViewId, offer: Offer, points: &HashSet<u64>, every: bool) -> Vec<u64> {
    YIELDS.with(|y| *y.borrow_mut() = points.clone());
    EVERY.set(every);
    READINGS.with(|r| r.borrow_mut().clear());
    READINGS.with(|r| r.borrow_mut().reserve(1 << 20));
    taffy::hook::set(Some(mark));
    let start = instructions();
    let result = k.compute_layout(root, offer);
    let end = instructions();
    taffy::hook::set(None);
    result.expect("layout");
    let mut r = READINGS.with(|r| std::mem::take(&mut *r.borrow_mut()));
    r.insert(0, start);
    r.push(end);
    r.windows(2).map(|w| w[1] - w[0]).collect()
}
