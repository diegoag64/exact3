use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Property as P, Size},
};
use exact_layout::{Direction, TextAlign, WhiteSpace};

const FAMILY: &str = "justify-break-spaces-ranges";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (font, extra) in [(7, 1), (13, 65), (19, 159), (41, 387)] {
            for leading in [0, 1, 2, 5] {
                for (stop, tail) in [(3, "   "), (5, "     ")] {
                    let text = " ".repeat(leading) + "X" + tail + "XXXXXXX";
                    let width = (leading as u16 + stop + 1) * font * 64 + extra;
                    let node = Node {
                        text,
                        ..Node::default()
                    }
                    .with(P::Direction(direction))
                    .with(P::FontSize(font))
                    .with(P::WhiteSpace(WhiteSpace::BreakSpaces))
                    .with(P::TextAlign(TextAlign::Justify))
                    .with(P::Width(Size::Units(width)));
                    cases.push((
                        format!("{direction:?} {font}px {leading} prefix {stop} gaps {width}u"),
                        node,
                    ));
                }
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_justify_break_spaces_ranges_match_their_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn justified_break_spaces_match_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_rounding_the_line_once_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        let line = frames[0].as_mut().unwrap();
        let width = line.rect[2];
        line.text.as_mut().unwrap()[0][2] = width;
    });
    let name = "Ltr 7px 1 prefix 3 gaps 2241u";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (0, "line-width", Some(2242), Some(2241))
    );
}
