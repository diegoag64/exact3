use super::inline::{browser_matches_capture, matches_browser};
use crate::{
    document::Node,
    property::{Length, Property as P, Size},
};
use exact_layout::{Direction, Position};

const FAMILY: &str = "viewport-containing-direction";

fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (viewport, width, margin) in [(117, 29, -5), (303, 153, 9), (961, 421, 41)] {
            for child_direction in [Direction::Ltr, Direction::Rtl] {
                for inset in [None, Some(17)] {
                    let mut absolute = Node::default()
                        .with(P::Position(Position::Absolute))
                        .with(P::Direction(child_direction))
                        .with(P::Width(Size::Px(17)))
                        .with(P::Height(Size::Px(9)))
                        .with(P::Top(Length::Px(2)));
                    if let Some(inset) = inset {
                        absolute = absolute.with(P::Right(Length::Px(inset)));
                    }
                    let container = Node {
                        children: vec![absolute],
                        ..Node::default()
                    }
                    .with(P::Position(Position::Relative))
                    .with(P::Width(Size::Px(width)))
                    .with(P::Height(Size::Px(23)))
                    .with(P::MarginRight(Length::Px(margin)));
                    let root = Node {
                        children: vec![container],
                        ..Node::default()
                    }
                    .with(P::Width(Size::Px(viewport)))
                    .with(P::Direction(direction));
                    cases.push((format!("{direction:?} viewport {viewport}px {width}px child {child_direction:?} margin {margin}px inset {inset:?}"), root));
                }
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_viewport_direction_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn viewport_direction_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}
