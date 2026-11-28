use super::inline::{browser_matches_capture, compare, matches_browser, span};
use crate::{
    document::Node,
    property::{Border, Extent, Length, Property as P, Size},
};
use exact_layout::{Direction, WhiteSpace};

const FAMILY: &str = "trailing-inline-space";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (mode, spaces) in [
            (WhiteSpace::Normal, 1),
            (WhiteSpace::Nowrap, 7),
            (WhiteSpace::PreLine, 31),
        ] {
            for (width, border, padding, margin) in [
                (204u16, 1, 1, 0),
                (63, 4, 65, 2),
                (53, 5, 129, -1),
                (42, 3, 63, -2),
            ] {
                for following in [false, true] {
                    let trailing = "aa".to_owned() + &" ".repeat(spaces);
                    let inner = span(&trailing)
                        .with(P::BorderLeft(Border(border)))
                        .with(P::MarginRight(Length::Px(margin)))
                        .with(P::PaddingRight(Extent::Units(padding)));
                    let mut children = vec![Node {
                        children: vec![inner],
                        ..span("")
                    }
                    .with(P::BorderRight(Border(1)))];
                    if following {
                        children.push(span("bb"));
                    }
                    let root = Node {
                        children,
                        ..Node::default()
                    }
                    .with(P::Direction(direction))
                    .with(P::WhiteSpace(mode))
                    .with(P::FontSize(20))
                    .with(P::LineHeight(24))
                    .with(P::Width(Size::Px(width)));
                    cases.push((
                        format!("{direction:?} {mode:?} {spaces} spaces {width}px {border}px {padding}u {margin}px following {following}"),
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
fn browser_trailing_inline_space_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn trailing_inline_space_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_trailing_inline_space_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        let frame = frames[1].as_mut().unwrap();
        frame.pieces.as_mut().unwrap().last_mut().unwrap()[2] += 20 * 64;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences
        .iter()
        .all(|(_, result)| { result.difference.is_some_and(|d| d.edge == "piece-width") }));
}
