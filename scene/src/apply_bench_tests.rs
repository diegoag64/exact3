//! Replay the Android fill trial’s first timed apple-list step after twenty warm-up scrolls.
use super::apply_tests::{assert_snapshot_eq, by_node_side_table_count, node_item};
use super::*;
use std::collections::BTreeSet;
use std::time::Instant;

const PADDING_ROOT: u32 = 10_000_000;

fn fixture(total: usize) -> (Snapshot, Revision) {
    let (list, whole, mut delta): (u32, Revision, Revision) =
        serde_json::from_str(include_str!("../tests/fixtures/list-apply.json")).unwrap();
    let mut tables = Tables::of(&whole).unwrap();
    let padding = total.checked_sub(tables.items.len()).expect("captured list exceeds total");
    assert!(padding > 0);
    let mut children = Vec::new();
    let mut ids = PADDING_ROOT + 1..PADDING_ROOT + padding as u32;
    while let Some(node) = ids.next() {
        let label = ids.next();
        children.push(node);
        tables.items.push(node_item(node, 1, 0., 0, label.into_iter().collect()));
        tables.sides.paints.insert(
            u64::from(node),
            (Paint { node, background_light: 0xfff8f8f8, ..Paint::default() }, String::new()),
        );
        if let Some(node) = label {
            let key = u64::from(node);
            tables.items.push(node_item(node, 1, 0., 0, vec![]));
            tables
                .sides
                .texts
                .insert(key, (Text { node, ..Text::default() }, format!("Item {node}")));
            tables.sides.fonts.insert(key, (Font { node, size: 15. }, String::new()));
            tables.sides.colours.insert(
                key,
                (TextColour { node, light: 0xff111111, dark: 0xff111111 }, String::new()),
            );
        }
    }
    tables.roots.push(PADDING_ROOT);
    tables.items.push(node_item(PADDING_ROOT, 1, 0., 0, children));
    let whole = Producer::new(whole.header.session, whole.header.generation)
        .unwrap()
        .next(tables)
        .unwrap()
        .unwrap();
    let mut before = Snapshot::default();
    before.apply(&whole).unwrap();
    // The captured revision's node records and strings remain as published.
    delta.children.insert(delta.header.roots as usize, PADDING_ROOT);
    delta.header.roots += 1;
    for node in &mut delta.nodes {
        node.children_offset += 1;
    }
    let mut after = before.clone();
    after.apply(&delta).unwrap();
    assert_eq!((before.items.len(), after.items.len()), (total, total));
    let rows = |snap: &Snapshot| -> BTreeSet<u32> {
        snap.item(list)
            .unwrap()
            .children
            .iter()
            .copied()
            .filter(|&id| snap.item(id).is_some_and(|item| !item.children.is_empty()))
            .collect()
    };
    let (before_rows, after_rows) = (rows(&before), rows(&after));
    assert_eq!(
        (after_rows.difference(&before_rows).count(), before_rows.difference(&after_rows).count()),
        (10, 10)
    );
    (before, delta)
}

#[test]
#[ignore = "release-profile timing; run with cargo test --release -p exact-scene --lib apply_bench_10_row_at_three_sizes -- --ignored --nocapture"]
fn apply_bench_10_row_at_three_sizes() {
    let (warm, samples) = (20, 200);
    let mut side_counts = [0; 3];
    for (i, total) in [100, 1_000, 8_000].into_iter().enumerate() {
        let (base, delta) = fixture(total);
        let (_, _, incoming) = decode(&delta).unwrap();
        let gone = delta.removals.iter().filter(|r| r.table == Table::Node as u32).count();
        let side_removals = delta.removals.len() - gone;
        let upserts = crate::sides::count_rows(&incoming);
        let bound = 2 * upserts + 2 * side_removals + gone * by_node_side_table_count();
        let (mut original, mut updated) = (base.clone(), base.clone());
        original.reset_work();
        original.apply_reference::<true, true>(&delta).unwrap();
        let before = original.work.finish();
        updated.reset_work();
        updated.apply(&delta).unwrap();
        let after = updated.work.finish();
        assert_snapshot_eq(&updated, &original, false, "captured scroll step");
        assert!(after.side_rows <= bound && after.side_rows < before.side_rows);
        side_counts[i] = after.side_rows;
        for (reference, count) in [(true, before.side_rows), (false, after.side_rows)] {
            let mut timings = Vec::with_capacity(samples);
            for i in 0..warm + samples {
                let mut snap = base.clone();
                let start = Instant::now();
                let result = if reference {
                    snap.apply_reference::<false, true>(&delta)
                } else {
                    snap.apply(&delta)
                };
                let elapsed = start.elapsed().as_nanos();
                result.unwrap();
                if i >= warm {
                    timings.push(elapsed);
                }
            }
            timings.sort_unstable();
            let p50 = timings[samples / 2] as f64 / 1000.;
            let p95 = timings[samples * 95 / 100] as f64 / 1000.;
            let label = if reference { "BEFORE" } else { "AFTER" };
            println!("{label} nodes={total} delta_bytes={} turnover=10/10 side_ops={count} p50={p50:.2}us p95={p95:.2}us", delta.size());
        }
    }
    assert!(side_counts[1..].iter().all(|count| *count == side_counts[0]));
}
