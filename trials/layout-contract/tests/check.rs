//! The acceptance check and its seeds (LLP 1177.010 W1): the fragments equal the publication,
//! and the same comparison refuses one child moved by 1/64 px.
use layout_contract::contract::*;
use layout_contract::{case, check, corpus, wrap};

fn memo() -> layout_contract::Case {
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

#[test]
fn a_space_the_kernel_cannot_take_is_refused_by_name() {
    let k = corpus::memo_list(2, 1);
    let root = k.roots()[0];
    let generation = k.node(root).unwrap().key.generation;
    let mut solver = wrap::KernelSolver::new(k, 1, 0);
    let mut space = wrap::root_space(Available::Definite(Length::solved(390.0)), Available::Indefinite, 0);
    space.percent[1] = Some(Length::solved(500.0));
    let node = NodeKey { id: root, generation };
    match solver.start(node, &space, Budget(1)) {
        Step::Refused(why) => assert!(why.contains("percentages"), "{why}"),
        other => panic!("{other:?}"),
    }
    space.percent[1] = None;
    assert!(matches!(solver.start(node, &space, Budget(1)), Step::Done { .. }));
    let i = solver.intrinsic(node).unwrap();
    assert!(i.min_content.px() > 0.0 && i.min_content <= i.max_content, "{i:?}");
}
