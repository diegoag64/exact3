use super::inline::{browser_matches_capture, compare, matches_browser, span};
use crate::{
    document::Node,
    property::{Border, Extent, Length, Property as P, Size},
};
use exact_layout::{Direction, Display, WhiteSpace};

const FAMILY: &str = "bidi-inline-pieces";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (width, margin, edge) in [(53, -3, 0), (181, 9, 2), (463, 41, 7)] {
            for (before, text, tail, wrap) in [
                ("", "X ", "atomic", WhiteSpace::Normal),
                ("WW", "X", "empty", WhiteSpace::Normal),
                ("WW", "X", "plain empty", WhiteSpace::Normal),
                ("WW", "X", "atomic", WhiteSpace::Normal),
                ("X X", "XX XX", "none", WhiteSpace::Normal),
                ("X X", "XX XX", "empty", WhiteSpace::Normal),
                ("", "XX   ", "none", WhiteSpace::PreWrap),
                ("", "XX   ", "atomic", WhiteSpace::PreWrap),
            ] {
                let mut inline = span(text)
                    .with(P::MarginLeft(Length::Px(margin)))
                    .with(P::BorderRight(Border(edge)))
                    .with(P::PaddingLeft(Extent::Px(edge)));
                if tail == "empty" {
                    inline
                        .children
                        .push(span("").with(P::MarginLeft(Length::Px(4))));
                } else if tail == "plain empty" {
                    inline.children.push(span(""));
                }
                let mut children = vec![Node {
                    children: vec![inline],
                    ..span("")
                }];
                if tail == "atomic" {
                    children.push(Node::default().with(P::Display(Display::InlineBlock)));
                }
                let root = Node {
                    text: before.into(),
                    children,
                    ..Node::default()
                }
                .with(P::Direction(direction))
                .with(P::WhiteSpace(wrap))
                .with(P::FontSize(19))
                .with(P::Width(Size::Px(width)));
                cases.push((format!("{direction:?} {width}px {margin}px {edge}px {before:?} {text:?} {tail} {wrap:?}"), root));
            }
            for depth in [2, 5] {
                let mut inner = span("X   ").with(P::BorderRight(Border(3)));
                for _ in 1..depth {
                    inner = Node {
                        children: vec![inner],
                        ..span("")
                    };
                }
                let root = Node {
                    children: vec![inner.with(P::PaddingLeft(Extent::Px(2)))],
                    ..Node::default()
                }
                .with(P::Direction(direction))
                .with(P::WhiteSpace(WhiteSpace::PreWrap))
                .with(P::FontSize(17))
                .with(P::Width(Size::Px(width)));
                cases.push((
                    format!("{direction:?} {width}px painted and culled depth {depth}"),
                    root,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_bidi_inline_pieces_match_their_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn bidi_inline_pieces_match_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_joined_bidi_inline_pieces_are_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        let pieces = frames[2].as_mut().unwrap().pieces.as_mut().unwrap();
        if pieces.len() == 2 && pieces[0][1] == pieces[1][1] {
            let [x, _, width, _] = pieces.pop().unwrap();
            pieces[0][2] = (x + width).max(pieces[0][0] + pieces[0][2]) - pieces[0][0];
        }
    });
    let name = "Rtl 181px 9px 2px \"\" \"X \" atomic Normal";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (2, "pieces", Some(2), Some(1))
    );
}

#[test]
fn seeded_ignored_empty_inline_scroll_point_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[0].as_mut().unwrap().scroll[0] -= 3;
    });
    let name = "Rtl 53px -3px 0px \"WW\" \"X\" plain empty Normal";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (0, "scroll-width", Some(57), Some(54))
    );
}
