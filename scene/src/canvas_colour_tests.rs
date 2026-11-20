use super::*;
use exact_kernel::{NodeType, Op, StyleProps, StyleValue};
use std::time::Instant;

#[test]
fn scoped_tint_visits_only_the_ancestors_until_a_declaration() {
    for depth in [8, 64] {
        let mut kernel = Kernel::with_monospace();
        let mut ops = Vec::new();
        for id in 1..=depth + 1 {
            ops.push(Op::CreateView { id, node_type: NodeType::View });
            if id > 1 {
                ops.push(Op::SetChildren { id: id - 1, children: vec![id] });
            }
        }
        let mut patch = StyleProps::default();
        patch.set_dynamic(StyleId::AccentColor, &StyleValue::Text("#a92d21".into())).unwrap();
        let authored = patch.accent_color;
        ops.push(Op::SetStyle { id: 1, patch: Box::new(patch) });
        ops.push(Op::AttachRoot { id: 1 });
        kernel.apply(0, 0, &ops).unwrap();
        let leaf = kernel.node(depth + 1).unwrap();
        let accent = ColorValue::Role(exact_kernel::style::roles::accent());
        let sample = |reads_per_parent| {
            let start = Instant::now();
            let mut reads = 0;
            let ink = scope_colour(leaf, accent, |owner| {
                let mut next = None;
                for _ in 0..reads_per_parent {
                    reads += 1;
                    next = owner.parent.and_then(|id| kernel.node(id));
                }
                next
            });
            (ink, reads, start.elapsed())
        };
        let measured = sample(1);
        let seed = sample(2);
        let passes = |(ink, reads, _)| ink == authored && reads <= depth;
        eprintln!("{depth} ancestors: {measured:?}; repeated reads: {seed:?}");
        assert!(passes(measured));
        assert!(!passes(seed));
        let dropped = scope_colour(leaf, accent, |_| None);
        assert!(!passes((dropped, 0, std::time::Duration::ZERO)));
    }
}

#[test]
fn scoped_tint_uses_the_native_fallback_for_a_wide_accent() {
    let mut kernel = Kernel::with_monospace();
    let mut patch = StyleProps::default();
    patch
        .set_dynamic(
            StyleId::AccentColor,
            &StyleValue::Text(
                "light-dark(color(display-p3 0.9 0.1 0.1), color(display-p3 1 0.5 0.4))".into(),
            ),
        )
        .unwrap();
    let authored = patch.accent_color.unwrap();
    assert!(matches!(authored, ColorValue::Wide(_)));
    kernel
        .apply(
            0,
            0,
            &[
                Op::CreateView { id: 1, node_type: NodeType::View },
                Op::SetStyle { id: 1, patch: Box::new(patch) },
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    let accent = ColorValue::Role(exact_kernel::style::roles::accent());
    let shown = scoped_tint(&kernel, &kernel.node(1).unwrap(), accent);
    assert_eq!(shown, Some(authored.fallback()));
}
