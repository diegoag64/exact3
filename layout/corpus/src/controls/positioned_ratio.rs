use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::{Element, Node},
    property::{Extent, Length, Maximum, Property as P, Size},
};
use exact_layout::{Direction, Overflow, Position};

const FAMILY: &str = "positioned-natural-ratio";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, height, view) in [
        (111, 78, [2, 1]),
        (407, 191, [73, 31]),
        (971, 617, [19, 67]),
    ] {
        for direction in [Direction::Ltr, Direction::Rtl] {
            for (name, rules) in [
                ("empty", vec![]),
                ("left", vec![P::Left(Length::Px(17))]),
                ("right", vec![P::Right(Length::Px(29))]),
                (
                    "left and right",
                    vec![P::Left(Length::Px(17)), P::Right(Length::Px(29))],
                ),
                (
                    "top and bottom",
                    vec![P::Top(Length::Px(11)), P::Bottom(Length::Px(19))],
                ),
                ("definite height", vec![P::Height(Size::Px(33))]),
                (
                    "signed margins",
                    vec![
                        P::MarginLeft(Length::Px(13)),
                        P::MarginRight(Length::Px(-3)),
                    ],
                ),
                (
                    "maximum",
                    vec![P::MaxWidth(Maximum::Length(Extent::Px(51)))],
                ),
            ] {
                let mut svg = Node {
                    element: Element::Svg(Some(view)),
                    ..Node::default()
                }
                .with(P::Position(Position::Absolute))
                .with(P::OverflowX(Overflow::Visible))
                .with(P::OverflowY(Overflow::Visible));
                for rule in rules {
                    svg.set(rule);
                }
                let root = Node {
                    children: vec![svg],
                    ..Node::default()
                }
                .with(P::Width(Size::Px(width)))
                .with(P::Height(Size::Px(height)))
                .with(P::Direction(direction))
                .with(P::Position(Position::Relative));
                cases.push((
                    format!("{direction:?} {width}x{height} {view:?} {name}"),
                    root,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_positioned_natural_ratio_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn positioned_natural_ratio_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_intrinsic_width_for_a_ratio_only_positioned_box_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] = 0;
    });
    let name = "Ltr 111x78 [2, 1] empty";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "width", Some(7104), Some(0))
    );
}

#[test]
fn seeded_one_way_ratio_transfer_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] = 407 * 64;
    });
    let name = "Ltr 407x191 [73, 31] empty";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "width", Some(26046), Some(26048))
    );
}
