//! The acceptance check and its seeds (LLP 1177.010 W1): the fragments equal the publication,
//! on a first layout and after each kind of change, with and without reuse; and the same
//! comparisons refuse one child moved by 1/64 px, a fragment reused after its input changed,
//! a stale child offset after an insertion, and a fragment reused after its box moved.
use layout_contract::change::{self, Change};
use layout_contract::contract::*;
use layout_contract::wrap::{self, Fault};
use layout_contract::{case, check, corpus, Case};
use std::path::Path;

fn memo() -> Case {
    case("memo list of 6", corpus::memo_list(6, 1), 390.0, Available::Definite(Length::solved(844.0)))
}

#[test]
fn fragments_equal_the_publication() {
    let (diffs, nodes) = check(memo(), false);
    assert!(diffs.is_empty(), "{diffs:?}");
    assert!(nodes > 60, "{nodes}");
}

#[test]
fn a_moved_child_offset_is_refused() {
    let (diffs, _) = check(memo(), true);
    assert_eq!(diffs.len(), 1, "{diffs:?}");
    assert!(diffs[0].contains(": y "), "{diffs:?}");
}

/// The whole corpus, first layouts and every change: no difference, every kind of change
/// accepted by the kernel on at least 1,536 of the 1,545 trees, and reuse where it is sound.
#[test]
fn the_corpus_equals_the_publication_after_every_change() {
    let all = layout_contract::corpus(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    assert_eq!(all.len(), 1545);
    let mut first = Vec::new();
    for c in &all {
        let k = c.kernel.rehydrate(Box::new(exact_kernel::MonospaceMeasurer::default()));
        first.extend(check(case(c.name.clone(), k, c.width, c.height), false).0);
    }
    assert!(first.is_empty(), "{}", first.join("\n"));
    let tallies = change::run(&all, Fault::None);
    let diffs: Vec<_> = tallies.iter().flat_map(|t| t.differences.iter().cloned()).collect();
    assert!(diffs.is_empty(), "{} differences:\n{}", diffs.len(), diffs.join("\n"));
    for t in &tallies {
        assert!(t.pairs >= 1536, "{t}");
        assert!(t.reused > 0, "{t}");
    }
    let reused: usize = tallies.iter().map(|t| t.reused).sum();
    assert!(reused >= 130_000, "{reused} fragments reused");
}

/// The corpus's memo list of 6.
fn after(change: Change, fault: Fault) -> Vec<String> {
    let c = case("memo list of 6", corpus::memo_list(6, 0x1078_0029_5eed ^ 1), 390.0, Available::Definite(Length::solved(844.0)));
    change::after(&c, change, fault).expect("the change applies").differences
}

#[test]
fn reuse_after_an_input_changed_is_refused() {
    assert!(after(Change::Text, Fault::None).is_empty());
    let diffs = after(Change::Text, Fault::StaleInputs);
    assert!(diffs.iter().any(|d| d.contains("reused: ") && d.contains(": height ")), "{diffs:?}");
}

#[test]
fn a_stale_child_offset_after_an_insertion_is_refused() {
    assert!(after(Change::Insert, Fault::None).is_empty());
    let diffs = after(Change::Insert, Fault::StaleOffsets);
    assert!(diffs.iter().any(|d| d.contains("fresh against reused: ") && d.contains(": offset ")), "{diffs:?}");
}

/// The wrapper's offsets are differences of absolute f32 frames: one taken at the previous
/// origin does not compose back exactly at the new one in this list.
#[test]
fn reuse_after_a_box_moved_is_refused() {
    let diffs = after(Change::Text, Fault::Moved);
    assert!(diffs.iter().any(|d| d.contains("reused: 141: y 710.2 != published 710.2001")), "{diffs:?}");
}

#[test]
fn a_space_the_kernel_cannot_take_is_refused_by_name() {
    let k = corpus::memo_list(2, 1);
    let root = k.roots()[0];
    let generation = k.node(root).unwrap().key.generation;
    let mut solver = wrap::KernelSolver::new(k, 1, 0);
    let mut space = wrap::root_space(Available::Definite(Length::solved(390.0)), Available::Indefinite, 0);
    space.percent[1] = Some(Length::solved(500.0));
    let node = NodeKey { id: root, generation };
    match solver.start(node, &space, None, Budget(1)) {
        Step::Refused(why) => assert!(why.contains("percentages"), "{why}"),
        other => panic!("{other:?}"),
    }
    space.percent[1] = None;
    assert!(matches!(solver.start(node, &space, None, Budget(1)), Step::Done { .. }));
    let i = solver.intrinsic(node).unwrap();
    assert!(i.min_content.px() > 0.0 && i.min_content <= i.max_content, "{i:?}");
}
