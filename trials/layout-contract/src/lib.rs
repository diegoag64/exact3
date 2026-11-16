//! The layout contract trial (LLP 1177.018): the constraint-to-fragment interface as types, the
//! copied kernel wrapped behind it, and readings of the questions it asks and how long it runs.
pub mod change;
pub mod contract;
pub mod corpus;
pub mod counts;
pub mod wrap;

use contract::*;
use exact_kernel::Kernel;
use std::path::Path;

/// One named tree under one root offer.
pub struct Case {
    pub name: String,
    pub kernel: Kernel,
    pub width: f32,
    pub height: Available,
}

pub fn case(name: impl Into<String>, kernel: Kernel, width: f32, height: Available) -> Case {
    Case { name: name.into(), kernel, width, height }
}

/// The equality corpus: the kernel's differential trees under their three offers, the
/// row-memo list, hello, notes and three web-fixture entries at a phone's size.
pub fn corpus(repo: &Path) -> Result<Vec<Case>, String> {
    let mut out = Vec::new();
    let mut seed = 0x1043_0007_d1ff_u64;
    for i in 0..512 {
        let k = corpus::differential(i, &mut seed);
        for w in [320.0, 611.5, 480.0] {
            out.push(case(format!("differential {i} at {w}"), k.rehydrate(Box::new(exact_kernel::MonospaceMeasurer::default())), w, Available::Definite(Length::solved(900.0))));
        }
    }
    for (rows, seed) in [(6, 1u64), (10, 2), (40, 3)] {
        out.push(case(format!("memo list of {rows}"), corpus::memo_list(rows, 0x1078_0029_5eed ^ seed), 390.0, Available::Definite(Length::solved(844.0))));
    }
    for app in ["hello", "notes", "web-fixture/counter", "web-fixture/products", "web-fixture/feed"] {
        out.push(case(app, corpus::app(repo, app)?, 390.0, Available::Definite(Length::solved(844.0))));
    }
    out.push(case("notes list of 100", corpus::source(&corpus::notes_list(100)), 390.0, Available::Definite(Length::solved(844.0))));
    Ok(out)
}

/// Lay every root of a case out through the interface, then compare the fragments with the
/// publication. Returns the differences and the nodes compared.
pub fn check(c: Case, perturb: bool) -> (Vec<String>, usize) {
    let roots = c.kernel.roots();
    let mut solver = wrap::KernelSolver::new(c.kernel, 1, 0);
    let space = wrap::root_space(Available::Definite(Length::solved(c.width)), c.height, 0);
    let (mut diffs, mut nodes) = (Vec::new(), 0);
    for root in roots {
        let generation = solver.kernel.node(root).unwrap().key.generation;
        match solver.start(NodeKey { id: root, generation }, &space, None, Budget(u32::MAX)) {
            Step::Done { fragment, .. } => {
                let mut f = (*fragment).clone();
                if perturb {
                    seed_offset(&mut f);
                }
                let (d, n) = wrap::compare(&solver.kernel, &f);
                diffs.extend(d.into_iter().map(|d| format!("{}: {d}", c.name)));
                nodes += n;
            }
            other => diffs.push(format!("{}: root {root}: {other:?}", c.name)),
        }
    }
    (diffs, nodes)
}

/// The seeded failure (W1): one child's offset moved by 1/64 px, deepest first child.
pub fn seed_offset(f: &mut Fragment) {
    if let Some(first) = f.children.first_mut() {
        let mut child = (*first.fragment).clone();
        if child.children.is_empty() {
            first.offset.y = first.offset.y + Length::solved(1.0 / 64.0);
        } else {
            seed_offset(&mut child);
            first.fragment = std::rc::Rc::new(child);
        }
    }
}
