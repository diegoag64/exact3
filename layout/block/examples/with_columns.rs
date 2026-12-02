#![forbid(unsafe_code)]

use exact_layout::*;
use std::num::NonZeroU16;

fn px(value: i32) -> LayoutUnit {
    LayoutUnit::from_raw(64 * value)
}

fn main() {
    let mut tree = SimpleTree::default();
    let mut style = BoxStyle::default();
    style.display = Display::Block;
    style.size = [LengthValue::Px(80.), LengthValue::Px(25.)];
    style.column_style_mut().count = NonZeroU16::new(2);
    style.column_style_mut().gap = LengthValue::Px(8.);
    style.column_style_mut().fill = ColumnFill::Auto;
    let root = tree.insert(None, style);
    for _ in 0..2 {
        tree.insert(
            Some(root),
            BoxStyle {
                display: Display::Block,
                size: [LengthValue::Auto, LengthValue::Px(25.)],
                ..BoxStyle::default()
            },
        );
    }
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory);
    exact_layout_columns::register_columns(&mut registry);
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, tree, registry);
    let space = ConstraintSpace::root(
        [Available::Definite(px(80)), Available::MaxContent],
        EnvRevision(0),
    );
    job.start(root, space, Solver::Block).unwrap();
    loop {
        match job.step(&mut Budget::new(64)) {
            Poll::Done(accepted) => {
                let root = job.arena().get(accepted.root);
                assert_eq!(root.children.get(1).unwrap().offset.x, px(44));
                break;
            }
            Poll::Yielded => (),
            other => panic!("{other:?}"),
        }
    }
}
