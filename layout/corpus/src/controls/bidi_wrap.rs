use super::inline::{browser_matches_capture, compare, matches_browser, span};
use crate::{
    document::Node,
    property::{Extent, Length, Property as P, Size},
};
use exact_layout::{Direction, Display};

const FAMILY: &str = "atomic-break-after-bidi-space";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (font, edge, atom) in [(16u16, 2u16, 0u16), (31, 7, 0), (59, 13, 9)] {
        let mut widths = vec![
            10 * font - 1,
            10 * font,
            11 * font - 1,
            11 * font,
            11 * font + edge - 1,
            11 * font + edge,
            11 * font + edge + atom,
        ];
        widths.dedup();
        for direction in [Direction::Ltr, Direction::Rtl] {
            for decoration in [
                P::MarginLeft(Length::Px(i16::try_from(edge).unwrap())),
                P::MarginRight(Length::Px(i16::try_from(edge).unwrap())),
                P::PaddingLeft(Extent::Px(edge)),
            ] {
                for &width in &widths {
                    let root = Node {
                        children: vec![
                            span("X XXXX XXX ").with(decoration.clone()),
                            Node::default()
                                .with(P::Display(Display::InlineBlock))
                                .with(P::Width(Size::Px(atom))),
                        ],
                        ..Node::default()
                    }
                    .with(P::Direction(direction))
                    .with(P::FontSize(font))
                    .with(P::Width(Size::Px(width)));
                    cases.push((
                        format!("{direction:?} {width}px {font}px {decoration:?} atom {atom}px"),
                        root,
                    ));
                }
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_atomic_break_after_bidi_space_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn atomic_break_after_bidi_space_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_word_retained_before_atomic_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        let pieces = frames[1].as_mut().unwrap().pieces.as_mut().unwrap();
        pieces.truncate(1);
    });
    let name = "Rtl 177px 16px MarginLeft(Px(2)) atom 0px";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "pieces", Some(2), Some(1))
    );
}
