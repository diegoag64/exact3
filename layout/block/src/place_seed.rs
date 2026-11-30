//! The work of placing positioned boxes in inline runs (W10): a positioned
//! child after inline content of its run, or an inline-level one, stays in
//! the run and reads nothing ahead; a block-level one before any inline
//! content costs one read of each sibling up to the inline content after
//! the run of positioned children, once for that run; a line that holds a
//! positioned box costs one read of its atomics.
//! Seeded: a look-ahead that rescans for every positioned child, and a line
//! read again for every positioned box on it.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Excess {
    Rescan,
    Reread,
}

/// `n` inline-level positioned boxes each followed by a span of text,
/// after the container's own text, or `n` block-level positioned boxes
/// followed by one span, all on one line.
fn reads(n: usize, interleaved: bool, excess: Option<Excess>) -> (u32, usize) {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Block,
            size: [LengthValue::Px(100_000.), LengthValue::Auto],
            position: Position::Relative,
            ..Default::default()
        },
    );
    if interleaved {
        tree.set_text(root, "XX".into());
    }
    let positioned = BoxStyle {
        display: Display::Block,
        position: Position::Absolute,
        hypothetical_inline: interleaved,
        size: [LengthValue::Px(4.), LengthValue::Px(4.)],
        ..Default::default()
    };
    let span = BoxStyle {
        display: Display::Inline,
        ..Default::default()
    };
    for i in 0..n {
        tree.insert(Some(root), positioned.clone());
        if interleaved || i + 1 == n {
            let text = tree.insert(Some(root), span.clone());
            tree.set_text(text, "Y".into());
        }
    }
    let registry = SolverRegistry::new(block_factory).with_configured_factory(move |q| {
        (q.solver == Solver::Block).then(|| {
            let mut frame = BlockFrame::new(&q.kind);
            frame.place_excess = excess;
            Ok(Box::new(frame) as Box<dyn SolverFrame>)
        })
    });
    let mut job = LayoutJob::new(1, 1, tree, registry);
    let available = [
        Available::Definite(U::from_raw(100_000 * 64)),
        Available::MaxContent,
    ];
    job.start(
        root,
        ConstraintSpace::root(available, EnvRevision(1)),
        Solver::Block,
    )
    .unwrap();
    let mut work = 0;
    loop {
        let mut budget = Budget::new(64);
        let poll = job.step(&mut budget);
        work += budget.layout_work.positioned_place_reads;
        match poll {
            Poll::Done(accepted) => {
                let arena = job.arena();
                let root = arena.get(accepted.root);
                let lines = root
                    .lines
                    .map_or(0, |l| lines::line_boxes(&arena.lines(l)).len());
                return (work, lines);
            }
            Poll::Yielded => (),
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let shaped = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(shaped)).unwrap();
                }
            }
            other => panic!("{other:?}"),
        }
    }
}

/// Interleaved, no sibling is read ahead and one line has `n` atomics: `n`.
/// Grouped, the first positioned child reads the other `n - 1` and the
/// span, and the line has `n` atomics: `2n`. Both at 16 and 128 boxes; each
/// seed exceeds the bound at both.
#[test]
fn placing_positioned_boxes_on_a_line_reads_each_sibling_and_atomic_once() {
    for n in [16, 128] {
        let start = std::time::Instant::now();
        let (interleaved, lines) = reads(n, true, None);
        assert_eq!(lines, 1);
        let bound = n as u32;
        assert_eq!(interleaved, bound, "{n} interleaved");
        let (grouped, lines) = reads(n, false, None);
        assert_eq!(lines, 1);
        let grouped_bound = 2 * n as u32;
        assert_eq!(grouped, grouped_bound, "{n} grouped");
        println!(
            "{n} positioned boxes: {interleaved} and {grouped} reads in {:?}",
            start.elapsed()
        );
        let (reread, _) = reads(n, true, Some(Excess::Reread));
        assert!(reread > bound, "{n}: reread {reread} within {bound}");
        let (rescan, _) = reads(n, false, Some(Excess::Rescan));
        assert!(
            rescan > grouped_bound,
            "{n}: rescan {rescan} within {grouped_bound}"
        );
        println!("{n} seeded: {reread} rereads, {rescan} rescans");
    }
}
