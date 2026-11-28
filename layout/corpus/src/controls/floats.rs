use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Length, Property as P, Size},
};
use exact_layout::{ClearSide, Direction, FloatSide, Overflow};

const BANDS: &str = "block-formatting-context-float-band";
const EMPTY_OFFER: &str = "zero-width-float-line";
const CLEAR_EMPTY: &str = "cleared-empty-block-margins";
const CLEAR_CHILD: &str = "cleared-parent-negative-child";

pub(super) fn block_bands() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, float_width, font) in [(79u16, 31, 37), (103, 71, 13), (287, 113, 59)] {
        for side in [FloatSide::Left, FloatSide::Right] {
            for direction in [Direction::Ltr, Direction::Rtl] {
                for (constraint, name) in [
                    (None, "auto"),
                    (
                        Some(P::MinWidth(Size::Px(width - float_width))),
                        "minimum fits",
                    ),
                    (
                        Some(P::MinWidth(Size::Units((width - float_width) * 64 + 1))),
                        "minimum exceeds",
                    ),
                    (
                        Some(P::Width(Size::Px(width - float_width + 9))),
                        "definite width exceeds",
                    ),
                ] {
                    let float = Node::default()
                        .with(P::Float(side))
                        .with(P::Width(Size::Px(float_width)))
                        .with(P::Height(Size::Px(23)))
                        .with(P::MarginBottom(Length::Px(11)));
                    let mut block = Node {
                        text: "xx xxxxxxx x xx".into(),
                        ..Node::default()
                    }
                    .with(P::Overflow(Overflow::Hidden))
                    .with(P::FontSize(font));
                    if let Some(constraint) = constraint {
                        block = block.with(constraint);
                    }
                    let root = Node {
                        children: vec![float, block],
                        ..Node::default()
                    }
                    .with(P::Width(Size::Px(width)))
                    .with(P::Direction(direction));
                    cases.push((format!("{direction:?} {side:?} {width}px width {float_width}px float {font}px font {name}"), root));
                }
            }
        }
    }
    cases
}

pub(super) fn empty_offers() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for side in [FloatSide::Left, FloatSide::Right] {
            for width in [0, 1, 257] {
                for (float_width, float_height, margin) in [(5, 25, -3), (79, 173, 7)] {
                    let float = Node::default()
                        .with(P::Float(side))
                        .with(P::Width(Size::Px(float_width)))
                        .with(P::Height(Size::Px(float_height)))
                        .with(P::MarginBottom(Length::Px(margin)));
                    let paragraph = Node {
                        text: "x".into(),
                        ..Node::default()
                    }
                    .with(P::FontSize(37));
                    let root = Node {
                        children: vec![float, paragraph],
                        ..Node::default()
                    }
                    .with(P::Width(Size::Units(width)))
                    .with(P::Direction(direction));
                    cases.push((format!("{direction:?} {side:?} {width}u width {float_width}px by {float_height}px float {margin}px margin"), root));
                }
            }
        }
    }
    cases
}

pub(super) fn cleared_empty() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (direction, side) in [
        (Direction::Ltr, FloatSide::Right),
        (Direction::Rtl, FloatSide::Left),
    ] {
        for (top, bottom) in [(-63, 37), (22, 52), (99, -36), (-23, -7)] {
            for preceding in [false, true] {
                for following in [false, true] {
                    let float = Node::default()
                        .with(P::Float(side))
                        .with(P::Width(Size::Px(11)))
                        .with(P::Height(Size::Px(173)));
                    let mut children = vec![float];
                    if preceding {
                        children.push(
                            Node::default()
                                .with(P::Height(Size::Px(7)))
                                .with(P::MarginBottom(Length::Px(43))),
                        );
                    }
                    children.push(
                        Node::default()
                            .with(P::Clear(ClearSide::InlineEnd))
                            .with(P::MarginTop(Length::Px(top)))
                            .with(P::MarginBottom(Length::Px(bottom))),
                    );
                    if following {
                        children.push(
                            Node::default()
                                .with(P::Height(Size::Px(13)))
                                .with(P::MarginTop(Length::Px(19))),
                        );
                    }
                    let root = Node {
                        children,
                        ..Node::default()
                    }
                    .with(P::Direction(direction))
                    .with(P::Width(Size::Px(200)));
                    cases.push((format!("{direction:?} {top}px top {bottom}px bottom preceding {preceding} following {following}"), root));
                }
            }
        }
    }
    cases
}

pub(super) fn cleared_parent_with_negative_child() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (top, child_height) in [(-179, 251), (-97, 19), (-3, 97), (5, 53)] {
            for padding in [0, 7] {
                for prior in [0, 23] {
                    let float = Node::default()
                        .with(P::Float(FloatSide::InlineStart))
                        .with(P::Width(Size::Px(53)))
                        .with(P::Height(Size::Px(143)));
                    let child = Node::default()
                        .with(P::MarginTop(Length::Px(top)))
                        .with(P::Height(Size::Px(child_height)));
                    for overflow in [Overflow::Visible, Overflow::Hidden] {
                        let cleared = Node {
                            children: vec![child.clone()],
                            ..Node::default()
                        }
                        .with(P::Clear(ClearSide::InlineStart))
                        .with(P::Overflow(overflow))
                        .with(P::PaddingTop(crate::property::Extent::Px(padding)));
                        let root = Node {
                            children: vec![
                                float.clone(),
                                Node::default().with(P::Height(Size::Px(prior))),
                                cleared,
                                Node::default().with(P::Height(Size::Px(7))),
                            ],
                            ..Node::default()
                        }
                        .with(P::Width(Size::Px(367)))
                        .with(P::Direction(direction));
                        cases.push((format!("{direction:?} {overflow:?} child {top}px top {child_height}px height, {padding}px padding, {prior}px prior"), root));
                    }
                }
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_cleared_parent_with_negative_child_matches_capture() {
    browser_matches_capture(CLEAR_CHILD, &cleared_parent_with_negative_child());
}

#[test]
fn cleared_parent_with_negative_child_matches_browser() {
    matches_browser(CLEAR_CHILD, &cleared_parent_with_negative_child());
}

#[test]
fn seeded_child_that_crosses_clearance_is_refused() {
    let cases = cleared_parent_with_negative_child();
    let index = std::cell::Cell::new(0);
    let differences = compare(CLEAR_CHILD, &cases, |frames| {
        let current = index.get();
        index.set(current + 1);
        if cases[current].0 == "Ltr Visible child -179px top 251px height, 7px padding, 0px prior" {
            frames[4].as_mut().unwrap().rect[1] -= 172 * 64;
        }
    });
    assert_eq!(differences.len(), 1, "{differences:?}");
    let difference = differences[0].1.difference.as_ref().unwrap();
    assert_eq!((difference.node, difference.edge), (4, "y"));
    assert_eq!(
        (difference.expected, difference.actual),
        (Some(143 * 64), Some(-29 * 64))
    );
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_cleared_empty_margins_match_their_capture() {
    browser_matches_capture(CLEAR_EMPTY, &cleared_empty());
}

#[test]
fn cleared_empty_margins_match_the_browser() {
    matches_browser(CLEAR_EMPTY, &cleared_empty());
}

#[test]
fn seeded_cleared_empty_margins_are_refused() {
    let cases = cleared_empty();
    let differences = compare(CLEAR_EMPTY, &cases, |frames| {
        frames[0].as_mut().unwrap().rect[3] += 64;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences.iter().all(|(_, result)| {
        result
            .difference
            .is_some_and(|d| d.node == 0 && d.edge == "height")
    }));
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_float_bands_match_their_captures() {
    browser_matches_capture(BANDS, &block_bands());
    browser_matches_capture(EMPTY_OFFER, &empty_offers());
}

#[test]
fn block_formatting_context_float_band_matches_the_browser() {
    matches_browser(BANDS, &block_bands());
}

#[test]
fn zero_width_float_line_matches_the_browser() {
    matches_browser(EMPTY_OFFER, &empty_offers());
}

#[test]
fn seeded_float_band_positions_are_refused() {
    for (family, cases) in [(BANDS, block_bands()), (EMPTY_OFFER, empty_offers())] {
        let differences = compare(family, &cases, |frames| {
            frames[2].as_mut().unwrap().rect[1] += 64;
        });
        assert_eq!(differences.len(), cases.len());
        assert!(differences.iter().all(|(_, result)| {
            result
                .difference
                .is_some_and(|d| d.node == 2 && d.edge == "y")
        }));
    }
}
