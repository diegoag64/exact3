//! Hypothetical cross sizes of wrapped flex items.
mod common;
use common::*;
use exact_layout::*;

/// Every item's hypothetical cross size is fit-content at its resolved main
/// size (CSS Flexbox 1 §9.4), stretched or not: a wrapping column item with a
/// 50 px basis holds two 40 px children in two columns.
#[test]
fn a_non_stretched_wrapping_item_fits_its_resolved_main_size() {
    for align in [AlignItems::Start, AlignItems::Center, AlignItems::End] {
        for (direction, wrap, flow) in [
            (Direction::Ltr, FlexWrap::Wrap, FlexDirection::Column),
            (
                Direction::Rtl,
                FlexWrap::WrapReverse,
                FlexDirection::ColumnReverse,
            ),
        ] {
            let writing = Writing {
                direction,
                ..Default::default()
            };
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Flex,
                    writing,
                    flex_direction: flow,
                    flex_wrap: wrap,
                    align_items: align,
                    align_content: AlignContent::Start,
                    ..sized(300., 200.)
                },
            );
            let item = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    writing,
                    flex_direction: FlexDirection::Column,
                    flex_wrap: FlexWrap::Wrap,
                    flex_basis: LengthValue::Px(50.),
                    flex_grow: 0.,
                    flex_shrink: 0.,
                    align_content: AlignContent::Start,
                    min_size: [LengthValue::Auto, LengthValue::Px(0.)],
                    ..block()
                },
            );
            for _ in 0..2 {
                tree.insert(
                    Some(item),
                    BoxStyle {
                        flex_shrink: 0.,
                        ..sized(20., 40.)
                    },
                );
            }
            let mut constraint = space(300);
            constraint.writing = writing;
            let mut job = session(tree);
            job.start(root, constraint, Solver::Flex).unwrap();
            let id = finish(&mut job, 1).root;
            let f = job.arena().get(id);
            let placed = f.children.get(0).unwrap();
            let fragment = job.arena().get(placed.fragment);
            assert_eq!(
                (fragment.size.width, fragment.size.height),
                (px(40), px(50)),
                "{align:?} {direction:?}"
            );
            // The single line is as wide as its item, so it sits at the line's start.
            let x = if direction == Direction::Rtl { 260 } else { 0 };
            assert_eq!(placed.offset.x, px(x), "{align:?} {direction:?}");
        }
    }
}
