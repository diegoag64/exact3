//! Subtree relayout boundaries, O(1) selective work at 10,000 rows,
//! resize-out-and-back soundness, and O(touched) transactional rollback.
#![forbid(unsafe_code)]
#[path = "generated/revalidate.rs"]
mod validation;
use exact_layout::*;
use exact_layout_block::{
    block_factory_without_inline, button_fits, configure_button_content, ButtonFrame,
};
use exact_layout_flex::register_flex;
use std::rc::Rc;
use validation::revalidate;

struct MonospaceLeaf(String);

impl MeasureLeaf for MonospaceLeaf {
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let font = LayoutUnit::from_raw(16 * 64);
        let adv = LayoutUnit::from_raw(8 * 64);
        let chars = self.0.chars().count() as i32;
        let max_w = LayoutUnit::from_raw(chars * adv.raw());
        let min_w = LayoutUnit::from_raw(
            self.0
                .split_whitespace()
                .map(|w| w.chars().count() as i32)
                .max()
                .unwrap_or(0)
                * adv.raw(),
        );
        let offered = known[0].unwrap_or(max_w);
        let per_line = (offered.raw() / adv.raw()).max(1);
        let lines = (chars.max(1) + per_line - 1) / per_line;
        let width = known[0].unwrap_or(max_w.min(offered));
        let height = known[1].unwrap_or(LayoutUnit::from_raw(lines * font.raw()));
        let mut m = LeafMetrics::fixed([width, height]);
        m.baseline = Some(LayoutUnit::from_raw(12 * 64).min(height));
        m.contributions[0] = MinMaxSizes {
            min_content: min_w,
            max_content: max_w,
        };
        Ok(m)
    }
}

fn registry() -> SolverRegistry {
    let mut reg = SolverRegistry::new(block_factory_without_inline);
    register_flex(&mut reg);
    reg.register_measured_leaves();
    reg
}

fn root_space(w: i32, h: i32) -> ConstraintSpace {
    ConstraintSpace {
        available: [
            Available::Definite(LayoutUnit::from_raw(w * 64)),
            Available::Definite(LayoutUnit::from_raw(h * 64)),
        ],
        percent_basis: [
            Some(LayoutUnit::from_raw(w * 64)),
            Some(LayoutUnit::from_raw(h * 64)),
        ],
        ..Default::default()
    }
}

fn build_list(n: usize) -> (LayoutSession, NodeKey, Vec<(NodeKey, NodeKey)>) {
    let mut job = LayoutReleases::default().into_job(1, 1, SimpleTree::default(), registry());
    job.begin_txn();
    let root = job.txn_insert(
        None,
        BoxStyle {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            size: [LengthValue::Px(320.), LengthValue::Auto],
            ..Default::default()
        },
    );
    let mut rows = Vec::with_capacity(n);
    for i in 0..n {
        let row = job.txn_insert(
            Some(root),
            BoxStyle {
                display: Display::Block,
                ..Default::default()
            },
        );
        let text = job.txn_insert(
            Some(row),
            BoxStyle {
                display: Display::Block,
                leaf_sizing: LeafSizing::BlockText,
                ..Default::default()
            },
        );
        job.txn_set_leaf(text, Some(Rc::new(MonospaceLeaf(format!("Note {i}")))));
        rows.push((row, text));
    }
    let res = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert_eq!(res.full_roots, 1);
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    (job, root, rows)
}

#[test]
fn same_height_row_edit_is_constant_work_at_10_and_10000_rows() {
    let mut counts = Vec::new();
    for n in [10usize, 10_000] {
        let (mut job, root, rows) = build_list(n);
        let target_text = rows[n / 2].1;
        job.begin_txn();
        job.txn_set_leaf(
            target_text,
            Some(Rc::new(MonospaceLeaf(format!("Note {}x", n / 2)))),
        );
        let res = revalidate(
            &mut job,
            &[(root, root_space(320, 640), Solver::Flex)],
            1024,
        )
        .unwrap();
        assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
        assert_eq!(res.full_roots, 0, "n={n} must not relayout root");
        assert_eq!(
            res.short_circuits, 1,
            "n={n} must short-circuit at leaf/row"
        );
        assert!(res.spent <= 64, "n={n} spent={}", res.spent);
        counts.push((res.nodes_revalidated, res.spent, res.child_questions));
    }
    assert_eq!(
        counts[0], counts[1],
        "work at 10 and 10,000 rows must be identical"
    );
}

#[test]
fn taller_row_edit_propagates_and_matches_fresh_layout() {
    let (mut job, root, rows) = build_list(20);
    let target_text = rows[5].1;
    let long = "x".repeat(60); // 60 * 8 = 480 px > 320 px -> 2 lines (32 px)
    job.begin_txn();
    job.txn_set_leaf(target_text, Some(Rc::new(MonospaceLeaf(long.clone()))));
    let res = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    assert_eq!(res.full_roots, 1);
    let root_frag = job.arena().get(job.accepted_root().unwrap());
    assert_eq!(root_frag.size.height.raw(), (19 * 16 + 32) * 64);
    assert_eq!(
        root_frag.children.get(6).unwrap().offset.y.raw(),
        (5 * 16 + 32) * 64
    );

    // Compare against a fresh LayoutJob from scratch.
    let (mut fresh, froot, frows) = build_list(20);
    fresh.begin_txn();
    fresh.txn_set_leaf(frows[5].1, Some(Rc::new(MonospaceLeaf(long))));
    revalidate(
        &mut fresh,
        &[(froot, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(fresh.commit_txn(&mut Budget::new(u32::MAX)));
    assert_eq!(
        canonicalize_fragment_tree(job.arena(), job.accepted_root().unwrap()),
        canonicalize_fragment_tree(fresh.arena(), fresh.accepted_root().unwrap())
    );
}

#[test]
fn resize_out_and_back_after_boundary_patch_never_reuses_stale_interior() {
    let (mut job, root, rows) = build_list(6);
    // Give row 2 a fixed height of 40 so an internal height change stays inside row 2!
    job.begin_txn();
    job.txn_set_style(
        rows[2].0,
        BoxStyle {
            display: Display::Block,
            size: [LengthValue::Auto, LengthValue::Px(40.)],
            ..Default::default()
        },
    );
    revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));

    // Edit text inside fixed-height row 2 so text wraps to 2 lines (height 32 <= 40).
    let long = "a".repeat(60);
    job.begin_txn();
    job.txn_set_leaf(rows[2].1, Some(Rc::new(MonospaceLeaf(long))));
    let r = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    assert_eq!(r.full_roots, 0);
    assert_eq!(r.short_circuits, 1);
    let text_frag = job.arena().get(job.accepted_fragment(rows[2].1).unwrap());
    assert_eq!(text_frag.size.height.raw(), 32 * 64);

    // Resize root from 320 -> 200, then BACK to 320.
    let mut last_receipts = Vec::new();
    for w in [200, 320] {
        job.begin_txn();
        job.txn_set_style(
            root,
            BoxStyle {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                size: [LengthValue::Px(w as f32), LengthValue::Auto],
                ..Default::default()
            },
        );
        let res = revalidate(&mut job, &[(root, root_space(w, 640), Solver::Flex)], 1024).unwrap();
        last_receipts = res.receipts;
        assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    }
    // Verify the actual accepted root fragment tree has 2-line (32px) height for rows[2].1!
    let root_frag = job.arena().get(job.accepted_root().unwrap());
    let row2_frag = job.arena().get(root_frag.children.get(2).unwrap().fragment);
    let text_in_tree = job.arena().get(row2_frag.children.get(0).unwrap().fragment);
    assert_eq!(
        text_in_tree.size.height.raw(),
        32 * 64,
        "resize back to 320 must keep patched 2-line text height in fragment tree"
    );
    // And verify the receipt on resize-back updated rows[2].1 to 32px!
    let text_updated = last_receipts.iter().any(|(_, _, r)| {
        r.ops.iter().any(|op| match op {
            ReceiptOp::Update { key, geometry } => {
                key.0 == rows[2].1 && geometry.size.height.raw() == 32 * 64
            }
            ReceiptOp::Insert { key, record } => {
                key.0 == rows[2].1 && record.geometry.size.height.raw() == 32 * 64
            }
            _ => false,
        })
    });
    assert!(
        text_updated,
        "resize-back receipt must update rows[2].1 to 32px"
    );

    // Now edit rows[2].1 again at 320px: it must NOT revalidate against stale 200px constraints!
    job.begin_txn();
    job.txn_set_leaf(rows[2].1, Some(Rc::new(MonospaceLeaf("b".repeat(50)))));
    let res5 = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    // 50 chars * 8px = 400px -> 2 lines (32px) at 320px width; stays inside fixed-height row 2!
    assert_eq!(
        res5.full_roots, 0,
        "edit inside fixed-height row must not relayout root"
    );
    assert_eq!(res5.short_circuits, 1);
    let text5 = job.arena().get(job.accepted_fragment(rows[2].1).unwrap());
    assert_eq!(text5.size.height.raw(), 32 * 64);
    assert_eq!(text5.size.width.raw(), 320 * 64);
}

#[test]
fn rollback_restores_tree_and_avoids_stale_speculative_cache() {
    let (mut job, root, rows) = build_list(10);
    let before = canonicalize_fragment_tree(job.arena(), job.accepted_root().unwrap());

    // Speculative turn that grows row 3, lays out, then rolls back.
    job.begin_txn();
    job.txn_set_leaf(rows[3].1, Some(Rc::new(MonospaceLeaf("z".repeat(80)))));
    let spec = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert_eq!(spec.full_roots, 1);
    job.rollback_txn(&mut Budget::new(u32::MAX)).unwrap();

    assert_eq!(
        canonicalize_fragment_tree(job.arena(), job.accepted_root().unwrap()),
        before
    );
    // Next empty turn does zero work.
    job.begin_txn();
    let idle = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    assert_eq!(idle.spent, 0);
    assert_eq!(idle.full_roots, 0);

    // Next real edit computes cleanly with a fresh monotonic epoch.
    job.begin_txn();
    job.txn_set_leaf(rows[3].1, Some(Rc::new(MonospaceLeaf("z".repeat(60)))));
    let next = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    assert_eq!(next.full_roots, 1);
    let root_frag = job.arena().get(job.accepted_root().unwrap());
    assert_eq!(root_frag.size.height.raw(), (9 * 16 + 32) * 64);
}

#[test]
fn block_text_fills_root_and_fits_inside_button_frame() {
    let mut reg = SolverRegistry::new(block_factory_without_inline);
    reg.register_measured_leaves();
    // Root text (hello shape): fills 320px width, 16px tall.
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, SimpleTree::default(), reg);
    job.begin_txn();
    let root = job.txn_insert(
        None,
        BoxStyle {
            display: Display::Block,
            leaf_sizing: LeafSizing::BlockText,
            ..Default::default()
        },
    );
    job.txn_set_leaf(root, Some(Rc::new(MonospaceLeaf("Hello world".into()))));
    revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Block)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    let f = job.arena().get(job.accepted_root().unwrap());
    assert_eq!(
        (f.size.width.raw(), f.size.height.raw()),
        (320 * 64, 16 * 64)
    );

    // Button box with BlockText child: shrinks to fit "Save" (32px)!
    let btn_node = std::rc::Rc::new(std::cell::Cell::new(None));
    let btn_capture = btn_node.clone();
    let mut reg2 =
        SolverRegistry::new(block_factory_without_inline).with_configured_factory(move |q| {
            let node = q.node;
            if btn_capture.get() == Some(node) {
                return Some(Ok(Box::new(ButtonFrame::new(&q.kind, true, move |k| {
                    block_factory_without_inline(node, k)
                }))));
            }
            None
        });
    reg2.register_measured_leaves();
    let releases = LayoutReleases::default();
    let mut job2 = releases.job(1, 1, SimpleTree::default(), reg2);
    job2.begin_txn();
    let outer = job2.txn_insert(
        None,
        BoxStyle {
            display: Display::Block,
            ..Default::default()
        },
    );
    let mut btn_style = BoxStyle {
        display: Display::Block,
        ..Default::default()
    };
    configure_button_content(&mut btn_style).unwrap();
    assert!(button_fits(&btn_style, Some(Display::Block)));
    let btn = job2.txn_insert(Some(outer), btn_style);
    btn_node.set(Some(btn));
    let label = job2.txn_insert(
        Some(btn),
        BoxStyle {
            display: Display::Block,
            leaf_sizing: LeafSizing::BlockText,
            ..Default::default()
        },
    );
    job2.txn_set_leaf(label, Some(Rc::new(MonospaceLeaf("Save".into()))));
    revalidate(
        &mut job2,
        &[(outer, root_space(320, 640), Solver::Block)],
        1024,
    )
    .unwrap();
    assert!(job2.commit_txn(&mut Budget::new(u32::MAX)));
    let btn_frag = job2.arena().get(job2.accepted_fragment(btn).unwrap());
    assert_eq!(
        (btn_frag.size.width.raw(), btn_frag.size.height.raw()),
        (32 * 64, 16 * 64)
    );
}

#[test]
fn short_circuit_reorder_then_root_relayout_emits_exact_delta() {
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, SimpleTree::default(), registry());
    let fixed_box = |h: f32| BoxStyle {
        display: Display::Block,
        size: [LengthValue::Px(64.), LengthValue::Px(h)],
        ..Default::default()
    };
    job.begin_txn();
    let root = job.txn_insert(
        None,
        BoxStyle {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            size: [LengthValue::Px(320.), LengthValue::Auto],
            ..Default::default()
        },
    );
    let list = job.txn_insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            ..Default::default()
        },
    );
    let a = job.txn_insert(Some(list), fixed_box(34.));
    let b = job.txn_insert(Some(list), fixed_box(34.));
    let c = job.txn_insert(Some(list), fixed_box(34.));
    let res0 = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));

    let mut positions: std::collections::HashMap<NodeKey, i32> = std::collections::HashMap::new();
    let apply = |positions: &mut std::collections::HashMap<NodeKey, i32>,
                 res: &RevalidationResult| {
        for (_, is_root, receipt) in &res.receipts {
            for op in &receipt.ops {
                match *op {
                    ReceiptOp::Insert { key, record } if key.1 == 0 => {
                        if *is_root || key.0 != list {
                            positions.insert(key.0, record.placement.offset.y.raw());
                        }
                    }
                    ReceiptOp::Replace { key, offset, .. } if key.1 == 0 => {
                        positions.insert(key.0, offset.y.raw());
                    }
                    ReceiptOp::Remove { key } if key.1 == 0 => {
                        positions.remove(&key.0);
                    }
                    _ => {}
                }
            }
        }
    };
    apply(&mut positions, &res0);
    assert_eq!(positions[&b], 34 * 64);

    // Turn 1: reorder [a, b, c] -> [c, a, b]. Same total height -> list short-circuits!
    // b moves from y=34 -> y=68.
    job.begin_txn();
    job.txn_reparent(c, list, 0);
    let res1 = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    assert_eq!(res1.full_roots, 0);
    assert_eq!(res1.short_circuits, 1);
    apply(&mut positions, &res1);
    assert_eq!(positions[&b], 68 * 64);

    // Turn 2: move `a` to end AND append `d` -> [c, b, a, d]. Height grows -> root re-lays out!
    // `b` returns to y=34 (same as Turn 0, different from Turn 1's y=68!).
    job.begin_txn();
    job.txn_reparent(a, list, 2);
    let d = job.txn_insert(Some(list), fixed_box(34.));
    let res2 = revalidate(
        &mut job,
        &[(root, root_space(320, 640), Solver::Flex)],
        1024,
    )
    .unwrap();
    assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
    assert_eq!(res2.full_roots, 1);
    apply(&mut positions, &res2);
    assert_eq!(positions[&c], 0);
    assert_eq!(
        positions[&b],
        34 * 64,
        "b must receive Replace from 68 back to 34"
    );
    assert_eq!(positions[&a], 68 * 64);
    assert_eq!(positions[&d], 102 * 64);
}
