use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Border, Length, Property as P, Size},
};
use exact_layout::{Direction, Display, Position};

const FAMILY: &str = "border-edge-scroll-projection";

pub(super) fn cases() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for direction in [Direction::Ltr, Direction::Rtl] {
            for (side, border, size) in [("inline", 3, 31), ("block", 17, 281)] {
                for (w, h) in [(0, 0), (7, 0), (0, 5), (7, 5)] {
                    let mut child = Node::default()
                        .with(P::Position(Position::Absolute))
                        .with(P::Width(Size::Px(w)))
                        .with(P::Height(Size::Px(h)));
                    let mut root = Node::default()
                        .with(P::Display(display))
                        .with(P::Position(Position::Relative))
                        .with(P::Direction(direction))
                        .with(P::Width(Size::Px(size)))
                        .with(P::Height(Size::Px(size)));
                    let inset = Length::Px(-(border as i16) + 1);
                    match (side, direction) {
                        ("block", _) => {
                            root = root.with(P::BorderBottom(Border(border)));
                            child = child.with(P::Bottom(inset));
                        }
                        (_, Direction::Rtl) => {
                            root = root.with(P::BorderLeft(Border(border)));
                            child = child.with(P::Left(inset));
                        }
                        _ => {
                            root = root.with(P::BorderRight(Border(border)));
                            child = child.with(P::Right(inset));
                        }
                    }
                    root.children.push(child);
                    cases.push((format!("{display:?} {direction:?} {side}, {size}px box, {border}px border, child {w}x{h}"), root));
                }
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_border_edge_scroll_projection_matches_capture() {
    browser_matches_capture(FAMILY, &cases());
}

#[test]
fn border_edge_scroll_projection_matches_browser() {
    matches_browser(FAMILY, &cases());
    let seed = compare(FAMILY, &cases(), |frames| {
        frames[0].as_mut().unwrap().scroll[0] += 1
    });
    assert_eq!(seed.len(), cases().len());
}
