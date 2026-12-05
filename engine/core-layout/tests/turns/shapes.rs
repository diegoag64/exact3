//! Every shape of turn the driver makes, its calls polled a unit each or offered all they
//! can spend: what a flush answers, every accepted layout, the state written out whole
//! and the layout of the next turn are the same.
use super::page::{committed, rolled_back, Flushed, Page};
use super::stage::Stage;
use exact_core::layout_seam::{LayoutDelta, LayoutDriver};
use exact_layout::*;
use std::collections::HashMap;

/// A part of a turn. A turn kept was flushed after its last edit: the core lays out
/// every edit before it commits.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Edits,
    /// A boundary's text: the layouts above it hold.
    Hold,
    /// A box with more children than one step of a removal orphans.
    Unmount,
    /// Boxes that held under the chain, and a root.
    Boxes,
    /// The root of another page is given a parent.
    Adopt,
    Flush,
}
use Part::*;

const KEPT: [&[Part]; 7] = [
    &[],
    &[Edits, Flush],
    &[Hold, Flush],
    &[Unmount, Flush],
    &[Edits, Unmount, Boxes, Flush],
    &[Edits, Flush, Unmount, Boxes, Flush],
    &[Hold, Flush, Edits, Adopt, Flush],
];
/// The turns a refusal ends, beside those above: what they edited last is not laid out.
const REFUSED: [&[Part]; 4] = [
    &[Edits, Adopt],
    &[Unmount, Boxes],
    &[Edits, Flush, Unmount, Boxes],
    &[Hold, Flush, Edits, Flush, Unmount, Adopt],
];

/// Two jobs hold their boxes' sources and styles at addresses of their own. Each address
/// in `text` is named by its place among them, and nothing else is.
fn named(text: &str) -> String {
    let mut names = HashMap::new();
    let mut parts = text.split("0x");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let end = part.find(|c: char| !c.is_ascii_hexdigit());
        let (address, rest) = part.split_at(end.unwrap_or(part.len()));
        let next = names.len();
        let name = *names.entry(address.to_string()).or_insert(next);
        out.push_str(&format!("at {name}{rest}"));
    }
    out
}

/// All that a turn at the job answered and left, and the next turn.
#[derive(Debug, PartialEq)]
struct Seen<F, T> {
    flushes: Vec<F>,
    /// The trees and the state after each flush and after the turn.
    trees: Vec<T>,
    states: Vec<String>,
    replayed: Option<usize>,
    next: F,
    last: T,
}

fn page(parts: &[Part], kept: bool, units: u32) -> Seen<Flushed, Vec<CanonicalTree>> {
    let mut page = Page::new();
    let before = (page.trees(), page.job.state_text());
    let (mut flushes, mut trees, mut states) = (vec![], vec![], vec![]);
    let mut turn = 0;
    page.job.begin_txn();
    for part in parts {
        match part {
            Edits => page.edit(turn),
            Hold => {
                let leaf = super::worlds::leaf(20 + turn as i32);
                page.job.txn_set_leaf(page.leaves[1], Some(leaf));
            }
            Unmount => page.remove(page.wide),
            Boxes => {
                for node in [page.rows[2], page.rows[3], page.loose, page.annex] {
                    page.remove(node);
                }
            }
            Adopt => page.job.txn_reparent(page.annex, page.above, 0),
            Flush => {
                flushes.push(page.flush(units, usize::MAX).unwrap().unwrap());
                trees.push(page.trees());
                states.push(named(&page.job.state_text()));
                turn += 1;
            }
        }
    }
    let mut replayed = None;
    if kept {
        committed(&mut page.job, units);
    } else {
        replayed = Some(rolled_back(&mut page.job, units));
        assert!(page.trees() == before.0, "{parts:?}: the layouts are back");
        assert_eq!(
            page.job.state_text(),
            before.1,
            "{parts:?}: the job is back"
        );
    }
    trees.push(page.trees());
    states.push(named(&page.job.state_text()));
    page.job.begin_txn();
    page.edit(3);
    let next = page.flush(units, usize::MAX).unwrap().unwrap();
    committed(&mut page.job, units);
    let last = page.trees();
    page.drop_bounded();
    Seen {
        flushes,
        trees,
        states,
        replayed,
        next,
        last,
    }
}

type Roots = Vec<(exact_core::SlotId, CanonicalTree)>;

fn stage(parts: &[Part], kept: bool, units: u32) -> Seen<Vec<LayoutDelta>, Roots> {
    let mut stage = Stage::new();
    let before = (stage.trees(), stage.driver.state_text());
    let (mut flushes, mut trees, mut states) = (vec![], vec![], vec![]);
    let mut turn = 0;
    stage.driver.begin();
    for part in parts {
        match part {
            Edits => stage.edit(turn),
            Hold => {
                let text = format!("text {turn}");
                stage.driver.set_text(stage.texts[6], &text).unwrap();
            }
            Unmount => {
                stage.unmount(stage.wide);
                for &kid in &stage.kids {
                    let offer = super::stage::viewport(100);
                    stage.driver.constrain_root(kid, offer).unwrap();
                }
            }
            Boxes => {
                for slot in [stage.rows[3], stage.texts[3], stage.caption, stage.button] {
                    stage.unmount(slot);
                }
            }
            // A box the core unmounts is mounted again by it, and not adopted.
            Adopt => {
                let (page, row) = (stage.root, stage.rows[7]);
                stage.driver.place_before(row, page, None).unwrap();
            }
            Flush => {
                flushes.push(stage.flush(units));
                trees.push(stage.trees());
                states.push(named(&stage.driver.state_text()));
                turn += 1;
            }
        }
    }
    let mut replayed = None;
    if kept {
        while !stage.driver.commit_step(&mut Budget::new(units)) {}
    } else {
        let mut undo = || stage.driver.rollback_step(&mut Budget::new(units));
        let count = std::iter::repeat_with(&mut undo).find_map(|n| n);
        replayed = count.map(|n| n as usize);
        assert!(stage.trees() == before.0, "{parts:?}: the layouts are back");
        let state = stage.driver.state_text();
        assert_eq!(state, before.1, "{parts:?}: the driver is back");
    }
    trees.push(stage.trees());
    states.push(named(&stage.driver.state_text()));
    stage.driver.begin();
    stage.edit(3);
    let next = stage.flush(units);
    while !stage.driver.commit_step(&mut Budget::new(units)) {}
    let last = stage.trees();
    stage.drop_bounded();
    Seen {
        flushes,
        trees,
        states,
        replayed,
        next,
        last,
    }
}

/// Both paces of each shape, and how many shapes there are.
fn every_shape(mut alike: impl FnMut(&[Part], bool)) -> usize {
    let mut shapes = 0;
    for parts in KEPT {
        alike(parts, true);
        alike(parts, false);
        shapes += 2;
    }
    for parts in REFUSED {
        alike(parts, false);
        shapes += 1;
    }
    shapes
}

/// Where two states first differ.
fn differ(a: &[String], b: &[String]) -> Option<(String, String)> {
    let lines = |states: &[String]| -> Vec<String> {
        let lines = states.iter().flat_map(|s| s.lines());
        lines.map(str::to_string).collect()
    };
    let (a, b) = (lines(a), lines(b));
    let found = a.iter().zip(&b).find(|(a, b)| a != b);
    found.map(|(a, b)| (a.chars().take(300).collect(), b.chars().take(300).collect()))
}

#[test]
fn every_turn_the_driver_makes_of_the_job_is_one_turn_polled_or_whole() {
    let shapes = every_shape(|parts, kept| {
        let (unit, whole) = (page(parts, kept, 1), page(parts, kept, u32::MAX));
        assert_eq!(
            differ(&unit.states, &whole.states),
            None,
            "{parts:?} {kept}"
        );
        assert!(unit == whole, "{parts:?} kept {kept}");
    });
    println!("TURNS {shapes} of the job, at two paces");
}

#[test]
fn every_turn_the_core_makes_of_the_driver_is_one_turn_polled_or_whole() {
    let shapes = every_shape(|parts, kept| {
        let (unit, whole) = (stage(parts, kept, 1), stage(parts, kept, u32::MAX));
        assert_eq!(
            differ(&unit.states, &whole.states),
            None,
            "{parts:?} {kept}"
        );
        assert!(unit == whole, "{parts:?} kept {kept}");
    });
    println!("TURNS {shapes} of the driver, at two paces");
}

#[test]
fn the_block_adapter_keeps_fallback_faces_across_windows() {
    for text in ["a".repeat(10_000), "Ḋ".repeat(2000)] {
        let start = std::time::Instant::now();
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, super::worlds::block());
        tree.set_text(root, text.clone());
        let registry = SolverRegistry::new(|_, kind| {
            Ok(Box::new(
                exact_layout_block::BlockFrame::new(kind)
                    .with_font_services(Box::new(super::fallback::Fallback)),
            ))
        });
        let owner = LayoutReleases::default();
        let mut job = owner.job(1, 1, tree, registry);
        job.start(root, super::page::space(390), Solver::Block)
            .unwrap();
        let accepted = loop {
            match job.step(&mut Budget::new(1)) {
                Poll::Refused(error) => panic!("unexpected refusal: {error:?}"),
                Poll::Yielded => (),
                Poll::Done(accepted) => break accepted,
                Poll::NeedsShaping(batch) => {
                    for (ticket, shape) in batch.requests {
                        job.deliver_shaping(
                            ticket,
                            Ok(DeterministicShaper::default().shape(&shape.request())),
                        )
                        .unwrap();
                    }
                }
            }
        };
        let tree = canonicalize_fragment_tree(job.arena(), accepted.root);
        let lines = tree.lines.iter().find(|lines| !lines.is_empty()).unwrap();
        assert!(
            super::fallback::matches_faces(lines, &text),
            "{} bytes: fallback faces differ from whole-run fallback",
            text.len()
        );
        println!(
            "{} bytes, {} fallback glyphs, {} ns",
            text.len(),
            lines[0].glyphs.len(),
            start.elapsed().as_nanos()
        );
    }
}
