use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{ColumnCount, ColumnFill, ColumnRule, ColumnSpan, Extent, Property as P, Size},
};
use exact_layout::{Direction, Overflow};

const FAMILY: &str = "overflow-column-tracks";

fn cases() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for width in [109, 320] {
        for gap in [0, 4, 13] {
            for direction in [Direction::Ltr, Direction::Rtl] {
                for sized_by_count in [false, true] {
                    for overflow in [Overflow::Hidden, Overflow::Visible] {
                        let mut root = Node::default()
                            .with(P::Direction(direction))
                            .with(P::Width(Size::Px(width)))
                            .with(P::Height(Size::Px(25)))
                            .with(P::ColumnGap(Extent::Px(gap)))
                            .with(P::ColumnFill(ColumnFill::Auto))
                            .with(P::Overflow(overflow));
                        root.set(if sized_by_count {
                            P::ColumnCount(ColumnCount(2.try_into().unwrap()))
                        } else {
                            P::ColumnWidth((width / 2).try_into().unwrap())
                        });
                        root.children = (0..5)
                            .map(|_| {
                                Node::default()
                                    .with(P::Width(Size::Px(9)))
                                    .with(P::Height(Size::Px(24)))
                                    .with(P::Overflow(Overflow::Hidden))
                            })
                            .collect();
                        rows.push((format!("{width} gap {gap} {direction:?} count {sized_by_count} {overflow:?}"),root));
                    }
                }
            }
        }
    }
    let base = rows
        .iter()
        .find(|(name, _)| name == "320 gap 13 Ltr count true Hidden")
        .unwrap()
        .1
        .clone();
    let mut rule = base.clone();
    rule.set(P::ColumnRule(ColumnRule(7.try_into().unwrap())));
    rows.push(("overflow row with a rule".into(), rule));
    let mut spanned = base;
    spanned.children.push(
        Node::default()
            .with(P::ColumnSpan(ColumnSpan::All))
            .with(P::Height(Size::Px(12))),
    );
    rows.push(("spanner after the overflow row".into(), spanned));
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_overflow_column_tracks() {
    browser_matches_capture(FAMILY, &cases());
}

#[test]
fn overflow_column_tracks_match() {
    let cases = cases();
    matches_browser(FAMILY, &cases);
    let diffs = compare(FAMILY, &cases, |frames| {
        let root = frames[0].as_ref().unwrap().rect;
        let [left, _, width, _] = root;
        let right = left + width;
        let rtl = frames[2].as_ref().unwrap().rect[0] < frames[1].as_ref().unwrap().rect[0];
        let child_reach = frames
            .iter()
            .skip(1)
            .flatten()
            .map(|b| {
                if rtl {
                    right - b.rect[0]
                } else {
                    b.rect[0] + b.rect[2] - left
                }
            })
            .max()
            .unwrap()
            .max(width);
        frames[0].as_mut().unwrap().scroll[0] = (child_reach + 32) / 64;
    });
    assert_eq!(diffs.len(), cases.len());
    assert!(diffs.iter().all(|(_, result)| result
        .difference
        .as_ref()
        .is_some_and(|d| d.node == 0 && d.actual < d.expected)));
}

fn empty_boxes() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for columns in [false, true] {
            for height in [0, 1] {
                for end_padding in [0, 9] {
                    let mut scroller = Node::default()
                        .with(P::Width(Size::Px(64)))
                        .with(P::PaddingLeft(Extent::Px(7)))
                        .with(P::Overflow(Overflow::Hidden))
                        .with(P::Direction(direction));
                    if columns {
                        scroller.set(P::ColumnCount(ColumnCount(1.try_into().unwrap())));
                    }
                    scroller.set(P::PaddingRight(Extent::Px(end_padding)));
                    scroller.set(P::PaddingBottom(Extent::Px(end_padding)));
                    scroller.children = vec![
                        Node::default()
                            .with(P::Width(Size::Px(117)))
                            .with(P::Height(Size::Px(height))),
                        Node::default().with(P::Height(Size::Px(13))),
                    ];
                    cases.push((
                        format!(
                            "{direction:?} columns {columns} height {height} padding {end_padding}"
                        ),
                        scroller,
                    ));
                }
            }
        }
    }
    cases
}
#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_scroll_width_of_empty_boxes() {
    browser_matches_capture("scroll-empty-box", &empty_boxes());
}
#[test]
fn scroll_width_of_empty_boxes() {
    let cases = empty_boxes();
    matches_browser("scroll-empty-box", &cases);
    // Charging the margin and end padding of each zero-area piece to the
    // column scroller raises its scroll width to an ordinary block's.
    let charged = super::column_short::compare_as(
        super::inline::harness(),
        "scroll-empty-box",
        &cases,
        |n| {
            let mut n = n.clone();
            n.properties.retain(|p| !matches!(p, P::ColumnCount(_)));
            n
        },
        |_| {},
    );
    assert_eq!(
        charged
            .iter()
            .filter(|name| name.contains("columns true height 0"))
            .count(),
        4
    );
}
