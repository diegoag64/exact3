//! The height of an automatic row, with forced breaks or subpixel content.
use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{BreakBetween, ColumnCount, ColumnFill, Extent, Property as P, Size},
};
use exact_layout::Direction;

const FAMILY: &str = "column-row-height";

fn cases() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (fill, heights) in [
            (ColumnFill::Auto, vec![21, 37]),
            (ColumnFill::Auto, vec![55, 31, 19]),
            (ColumnFill::Balance, vec![0]),
        ] {
            for padding in [0, 7] {
                let mut root = Node::default()
                    .with(P::Width(Size::Px(210)))
                    .with(P::Direction(direction))
                    .with(P::ColumnCount(ColumnCount(3.try_into().unwrap())))
                    .with(P::ColumnFill(fill))
                    .with(P::PaddingTop(Extent::Px(padding)));
                for (i, &height) in heights.iter().enumerate() {
                    let mut child = Node::default().with(P::Height(Size::Px(height)));
                    if i > 0 {
                        child.set(P::BreakBefore(BreakBetween::Column));
                    }
                    root.children.push(child);
                }
                rows.push((
                    format!("{direction:?} {fill:?} {heights:?} padding {padding}"),
                    root,
                ));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_automatic_column_row_height() {
    browser_matches_capture(FAMILY, &cases());
}

#[test]
fn automatic_column_row_height() {
    let cases = cases();
    matches_browser(FAMILY, &cases);
    let wrong = compare(FAMILY, &cases, |frames| {
        let sum = frames[1..].iter().flatten().map(|f| f.rect[3]).sum::<i32>();
        let tallest = frames[1..]
            .iter()
            .flatten()
            .map(|f| f.rect[3])
            .max()
            .unwrap();
        frames[0].as_mut().unwrap().rect[3] += sum.max(64) - tallest;
    });
    assert_eq!(wrong.len(), cases.len());
}

fn forced_margins() -> Vec<(String, Node)> {
    use crate::property::Length;
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for previous in [0, 31] {
            for (own, descendant) in [(0, 17), (23, 7), (5, 29)] {
                let mut root = Node::default()
                    .with(P::Direction(direction))
                    .with(P::Width(Size::Px(200)))
                    .with(P::Height(Size::Px(110)))
                    .with(P::ColumnCount(ColumnCount(2.try_into().unwrap())));
                let prior = Node::default()
                    .with(P::Height(Size::Px(20)))
                    .with(P::MarginBottom(Length::Px(previous)));
                let mut after = Node::default().with(P::MarginTop(Length::Px(own)));
                after.children.push(
                    Node::default()
                        .with(P::Height(Size::Px(24)))
                        .with(P::MarginTop(Length::Px(descendant)))
                        .with(P::BreakBefore(BreakBetween::Column)),
                );
                root.children = vec![prior, after];
                rows.push((
                    format!("{direction:?} prior {previous} outer {own} inner {descendant}"),
                    root,
                ));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_propagated_column_break_margins() {
    browser_matches_capture("column-forced-margin", &forced_margins());
}

#[test]
fn propagated_column_break_margins() {
    let cases = forced_margins();
    matches_browser("column-forced-margin", &cases);
    let dropped = super::column_short::compare_as(
        super::inline::harness(),
        "column-forced-margin",
        &cases,
        |n| {
            let mut n = n.clone();
            n.children[1].children[0].set(P::MarginTop(crate::property::Length::Px(0)));
            n
        },
        |_| {},
    );
    assert_eq!(dropped.len(), 8);
}

fn empty_before_forced() -> Vec<(String, Node)> {
    use crate::property::Length;
    use exact_layout::Overflow;
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for height in [0, 1] {
            for margin in [0, 53] {
                let mut root = Node::default()
                    .with(P::Direction(direction))
                    .with(P::Width(Size::Px(320)))
                    .with(P::ColumnCount(ColumnCount(3.try_into().unwrap())))
                    .with(P::ColumnGap(Extent::Px(8)));
                let prior = Node::default()
                    .with(P::Height(Size::Px(177)))
                    .with(P::Overflow(Overflow::Hidden));
                let marker = Node::default()
                    .with(P::Height(Size::Px(height)))
                    .with(P::MarginTop(Length::Px(margin)))
                    .with(P::Overflow(Overflow::Hidden));
                let after = Node::default()
                    .with(P::Height(Size::Px(36)))
                    .with(P::MarginTop(Length::Px(185)))
                    .with(P::BreakBefore(BreakBetween::Column))
                    .with(P::Overflow(Overflow::Hidden));
                root.children = vec![prior, marker, after];
                rows.push((
                    format!("{direction:?} marker {height} margin {margin}"),
                    root,
                ));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_empty_before_forced() {
    browser_matches_capture("column-empty-before-forced", &empty_before_forced());
}
#[test]
fn empty_before_forced_matches() {
    let cases = empty_before_forced();
    matches_browser("column-empty-before-forced", &cases);
    let seed = super::column_short::compare_as(
        super::inline::harness(),
        "column-empty-before-forced",
        &cases,
        |n| {
            let mut n = n.clone();
            n.children[2].set(P::BreakBefore(BreakBetween::Auto));
            n
        },
        |_| {},
    );
    assert_eq!(seed.len(), cases.len());
}
