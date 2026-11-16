use exact_kernel::{AxisOffer, Kernel, NodeType, Offer, Op, PropId, PropValue, StyleId, StyleProps, StyleValue};
use layout_contract::counts::{self, Ev};
use layout_contract::contract::{Available, Length};
use layout_contract::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn phone(width: f32) -> Offer {
    Offer { width: AxisOffer::Definite(width), height: AxisOffer::Definite(844.0) }
}

fn root(k: &Kernel) -> u32 {
    k.roots()[0]
}

/// The kernel's nodes by solver node: (view, whether it is a text leaf).
fn nodes(k: &Kernel) -> HashMap<u64, (u32, bool)> {
    let a = k.arena();
    a.iter_live()
        .filter_map(|s| {
            let leaf = a.node_type(s) == NodeType::Text && a.children(s).iter().all(|&c| a.is_inline_run(c));
            a.taffy(s).map(|t| (u64::from(t), (a.local_id(s), leaf)))
        })
        .collect()
}

fn median(mut v: Vec<usize>) -> usize {
    v.sort();
    v.get(v.len() / 2).copied().unwrap_or(0)
}

/// Q3, first half: per node, in one cold pass.
fn questions(name: &str, mut k: Kernel) {
    let map = nodes(&k);
    let r = root(&k);
    let events = counts::questions(&mut k, r, phone(390.0));
    let t = counts::tally(&events);
    let leaves: Vec<_> = t.iter().filter(|(n, _)| map.get(n).is_some_and(|m| m.1)).map(|(_, t)| *t).collect();
    let all: Vec<_> = t.values().copied().collect();
    let sum = |f: fn(&counts::Tally) -> usize, v: &[counts::Tally]| v.iter().map(f).sum::<usize>();
    let max = |f: fn(&counts::Tally) -> usize, v: &[counts::Tally]| v.iter().map(f).max().unwrap_or(0);
    let med = |f: fn(&counts::Tally) -> usize, v: &[counts::Tally]| median(v.iter().map(f).collect());
    println!(
        "{name}: {} nodes asked {} questions ({} computed, {} layouts); per node max {} asked, {} computed, {} spaces; \
         {} leaves: asked median {} max {}, computed median {} max {}, spaces median {} max {}",
        all.len(), sum(|t| t.asked, &all), sum(|t| t.computed, &all), sum(|t| t.layouts, &all),
        max(|t| t.asked, &all), max(|t| t.computed, &all), max(|t| t.spaces, &all), leaves.len(),
        med(|t| t.asked, &leaves), max(|t| t.asked, &leaves), med(|t| t.computed, &leaves),
        max(|t| t.computed, &leaves), med(|t| t.spaces, &leaves), max(|t| t.spaces, &leaves),
    );
}

#[derive(Clone, Copy, Debug)]
enum Change { Unchanged, Text, Resize, ResizeBack, Paint }

/// A text leaf and a box near the middle of the tree, in preorder.
fn middle(k: &Kernel) -> (u32, u32) {
    let shown = |id: u32| {
        let n = k.node(id).unwrap();
        let flags = k.arena().flags(k.arena().slot_of(id).unwrap());
        n.frame.width > 0.0 && !flags.has(exact_kernel::NodeFlags::HIDDEN)
    };
    let map = nodes(k);
    let pick = |leaf: bool| median(map.values().filter(|m| m.1 == leaf && shown(m.0)).map(|m| m.0 as usize).collect()) as u32;
    (pick(true), pick(false))
}

fn change(k: &mut Kernel, c: Change, batch: u64) -> (Offer, HashSet<u64>) {
    let (leaf, boxed) = middle(k);
    let mut changed = HashSet::new();
    let ops = match c {
        Change::Text => {
            let mut at = Some(leaf);
            while let Some(id) = at {
                let n = k.node(id).unwrap();
                changed.extend(k.arena().taffy(k.arena().slot_of(id).unwrap()).map(u64::from));
                at = n.parent;
            }
            vec![Op::SetProp { id: leaf, prop: PropId::Text, value: PropValue::Str("A changed text, longer than it was".into()) }]
        }
        Change::Paint => {
            let mut patch = StyleProps::default();
            patch.set_dynamic(StyleId::BackgroundColor, &StyleValue::Text("#ff0000".into())).unwrap();
            vec![Op::SetStyle { id: boxed, patch: Box::new(patch) }]
        }
        _ => vec![],
    };
    k.apply(0, batch, &ops).expect("change");
    (phone(if matches!(c, Change::Resize) { 430.0 } else { 390.0 }), changed)
}

/// Q3, second half: one change after a settled layout; what the copied kernel asks and
/// computes, what a fragment cache would still send, and the instructions with today's caches.
fn reuse(name: &str, build: &dyn Fn() -> Kernel) {
    let mut floor: Vec<u64> = (0..101).map(|_| { let a = counts::instructions(); counts::instructions() - a }).collect();
    floor.sort();
    println!("{name}: an empty bracket reads {} instructions", floor[50]);
    for c in [Change::Unchanged, Change::Text, Change::Resize, Change::ResizeBack, Change::Paint] {
        let settle = |k: &mut Kernel| {
            let r = root(k);
            let mut held = HashMap::new();
            counts::remember(&mut held, &counts::questions(k, r, phone(390.0)));
            if let Change::ResizeBack = c {
                counts::remember(&mut held, &counts::questions(k, r, phone(430.0)));
            }
            held
        };
        let mut k = build();
        let held = settle(&mut k);
        let (offer, changed) = change(&mut k, c, 1_000_000);
        let r = root(&k);
        let events = counts::questions(&mut k, r, offer);
        let asked = events.iter().filter(|e: &&Ev| e.event == taffy::hook::Event::Enter).count();
        let computed = events.iter().filter(|e| e.event == taffy::hook::Event::Computed).count();
        let sent = counts::with_fragment_cache(&events, &held, &changed);
        let mut costs: Vec<u64> = (0..5)
            .map(|_| {
                let mut k = build();
                settle(&mut k);
                let (offer, _) = change(&mut k, c, 1_000_000);
                counts::cost(&mut k, r, offer)
            })
            .collect();
        costs.sort();
        println!(
            "{name} {c:?}: asked {asked}, computed {computed}, a fragment cache would send {sent}; {} instructions (median of 5)",
            costs[2]
        );
    }
}

/// Q4: the longest run between yield points on a resize from 390 to 430 px.
fn runs(name: &str, build: &dyn Fn() -> Kernel) {
    let k = build();
    let a = k.arena();
    let mut ifc = HashSet::new();
    let mut rows = HashSet::new();
    let widest = a.iter_live().max_by_key(|&s| a.children(s).len()).unwrap();
    for s in a.iter_live() {
        let Some(t) = a.taffy(s) else { continue };
        let id = a.local_id(s);
        let style = |s: u32| a.style(s).to_taffy(a.node_type(s), &k.env_of(a.local_id(s)));
        let own = style(s);
        let container = |st: &taffy::Style| matches!(st.display, taffy::Display::Flex | taffy::Display::Grid);
        let item = a.parent(s).is_some_and(|p| container(&style(p)));
        let clips = own.overflow.x != taffy::Overflow::Visible && own.overflow.y != taffy::Overflow::Visible;
        if id == root(&k) || container(&own) || item || clips || own.position == taffy::Position::Absolute {
            ifc.insert(u64::from(t));
        }
        if a.parent(s) == Some(widest) {
            rows.insert(u64::from(t));
        }
    }
    let r: Vec<u64> = (0..101).map(|_| counts::instructions()).collect();
    let floor = median(r.windows(2).map(|w| (w[1] - w[0]) as usize).collect());
    let mut bare = build();
    let r = root(&bare);
    bare.compute_layout(r, phone(390.0)).unwrap();
    let cost = counts::cost(&mut bare, r, phone(430.0));
    let (solver, a) = (wrap::KernelSolver::new(bare, 1, 0), counts::instructions());
    let space = wrap::root_space(Available::Definite(Length::solved(430.0)), Available::Definite(Length::solved(844.0)), 0);
    let fragments = (solver.fragments(r, &space, None), counts::instructions() - a).1;
    let a = counts::instructions();
    let digest = (solver.inputs(r, &mut HashMap::new()), counts::instructions() - a).1;
    println!("{name}: {} nodes, {} independent formatting contexts, {} rows; one reading costs {floor} instructions; \
              the resize unobserved {cost}; its fragments from the publication {fragments}, of which the inputs digest {digest}",
              k.live_count(), ifc.len(), rows.len());
    for (policy, points, every) in [("root", HashSet::new(), false), ("formatting contexts", ifc, false), ("rows", rows, false), ("every question", HashSet::new(), true)] {
        let mut k = build();
        let r = root(&k);
        k.compute_layout(r, phone(390.0)).unwrap();
        let runs = counts::runs(&mut k, r, phone(430.0), &points, every);
        let (at, longest) = runs.iter().enumerate().max_by_key(|r| *r.1).unwrap();
        let interior = runs[1.min(runs.len())..runs.len().saturating_sub(1).max(1.min(runs.len()))].iter().max().copied().unwrap_or(0);
        println!(
            "  {policy}: {} runs, {} instructions in all; longest {longest} (run {at}); before the first point {}, \
             after the last {}, longest between points {interior}",
            runs.len(), runs.iter().sum::<u64>(), runs[0], runs[runs.len() - 1]
        );
    }
}

/// Every corpus tree under every change; prints a line per kind and returns every difference.
fn changes(all: &[Case], fault: wrap::Fault) -> Vec<String> {
    let tallies = change::run(all, fault);
    tallies.iter().for_each(|t| println!("{t}"));
    let (pairs, nodes) = tallies.iter().fold((0, 0), |s, t| (s.0 + t.pairs, s.1 + t.nodes));
    let diffs: Vec<String> = tallies.into_iter().flat_map(|t| t.differences).collect();
    println!("after a change: {pairs} tree and change pairs, {nodes} fragments, {} differences", diffs.len());
    diffs
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let src = |s: String| move || corpus::source(&s);
    match arg.as_str() {
        "check" | "seed" => {
            let (mut diffs, mut nodes, mut cases) = (Vec::new(), 0, 0);
            let all = corpus(&repo()).unwrap_or_else(|e| panic!("{e}"));
            for c in &all {
                let c = case(c.name.clone(), c.kernel.rehydrate(Box::new(exact_kernel::MonospaceMeasurer::default())), c.width, c.height);
                let (d, n) = check(c, arg == "seed");
                diffs.extend(d);
                nodes += n;
                cases += 1;
            }
            println!("first layouts: {cases} trees, {nodes} fragments compared, {} differences", diffs.len());
            if arg == "check" {
                let (differential, rest) = all.split_at(1536);
                println!("after a change, the differential trees:");
                diffs.extend(changes(differential, wrap::Fault::None));
                println!("after a change, the lists and apps:");
                diffs.extend(changes(rest, wrap::Fault::None));
            }
            for d in &diffs {
                eprintln!("{d}");
            }
            std::process::exit(i32::from(!diffs.is_empty()));
        }
        "seed-inputs" | "seed-offsets" | "seed-moved" => {
            let fault = match arg.as_str() {
                "seed-inputs" => wrap::Fault::StaleInputs,
                "seed-offsets" => wrap::Fault::StaleOffsets,
                _ => wrap::Fault::Moved,
            };
            let diffs = changes(&corpus(&repo()).unwrap_or_else(|e| panic!("{e}")), fault);
            for d in diffs.iter().take(20) {
                eprintln!("{d}");
            }
            std::process::exit(i32::from(!diffs.is_empty()));
        }
        "questions" => {
            questions("flex chain of 8, stretch", corpus::source(&corpus::flex_chain(8, "stretch")));
            questions("flex chain of 8, flex-start", corpus::source(&corpus::flex_chain(8, "flex-start")));
            questions("grid of 10 by 4", corpus::source(&corpus::grid(10, 4)));
            questions("notes list of 1,000", corpus::source(&corpus::notes_list(1000)));
            let largest = corpus(&repo()).unwrap().into_iter().max_by_key(|c| c.kernel.live_count()).unwrap();
            questions(&format!("largest corpus tree ({})", largest.name), largest.kernel);
        }
        "reuse" => {
            reuse("notes list of 1,000", &src(corpus::notes_list(1000)));
            reuse("memo list of 40", &|| corpus::memo_list(40, 0x1078_0029_5eed ^ 3));
            reuse("flex chain of 8", &src(corpus::flex_chain(8, "flex-start")));
            reuse("grid of 10 by 4", &src(corpus::grid(10, 4)));
        }
        "runs" => {
            runs("list of 2,000 rows of 5", &src(corpus::rows(2000)));
            runs("grid of 100 by 20, cells of 5", &src(corpus::grid(100, 20)));
            runs("paragraph of 20,000 words", &src(corpus::paragraph(20_000)));
        }
        "roundtrip" => {
            // Whether parent + (child - parent) is child in f32, as composing offsets assumes:
            // parents 0 to 2,000 px; children right of, left of, and before the origin.
            let mut seed = 0x5eed_u64;
            for (what, low, span) in [("child at or after its parent", 0.0, 400.0), ("child before its parent", -400.0, 400.0), ("child at a negative position", -1.0, 0.0)] {
                let mut fails = 0;
                for _ in 0..1_000_000 {
                    let parent = corpus::xorshift(&mut seed, 2_000_000) as f32 / 1000.0;
                    let delta = low + corpus::xorshift(&mut seed, (span * 1000.0) as u64 + 1) as f32 / 1000.0;
                    let child = if span == 0.0 { -(corpus::xorshift(&mut seed, 400_000) as f32 / 1000.0) - 0.001 } else { (parent + delta).max(0.0) };
                    fails += usize::from(parent + (child - parent) != child);
                }
                println!("{what}: {fails} of 1,000,000 pairs to 1/1000 px do not compose back exactly in f32");
            }
        }
        _ => eprintln!("usage: layout-contract check | seed | seed-inputs | seed-offsets | seed-moved | questions | reuse | runs | roundtrip"),
    }
}
