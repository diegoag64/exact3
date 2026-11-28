use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::{Element, Node},
    property::{Extent, Property as P, Ratio, Size},
};
use exact_layout::{BoxSizing, Display, Position};

const FAMILY: &str = "cyclic-replaced-preferred";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, ratio, padding, minimum) in [
        (117, [7, 1], 17, 0),
        (407, [89, 2], 13, 0),
        (889, [107, 3], 11, 47),
        (3329, [29, 1], 23, 91),
    ] {
        for preferred in [Size::Auto, Size::Percent(41), Size::Percent(100)] {
            for sizing in [BoxSizing::ContentBox, BoxSizing::BorderBox] {
                let leaf = Node {
                    element: Element::Svg(None),
                    ..Node::default()
                }
                .with(P::Display(Display::Block))
                .with(P::Width(preferred))
                .with(P::MinWidth(Size::Px(minimum)))
                .with(P::PaddingTop(Extent::Px(padding)))
                .with(P::PaddingBottom(Extent::Px(padding)))
                .with(P::PaddingLeft(Extent::Px(5)))
                .with(P::BoxSizing(sizing))
                .with(P::AspectRatio(Ratio::new(ratio[0], ratio[1])));
                let wrapper = Node {
                    children: vec![leaf],
                    ..Node::default()
                }
                .with(P::Position(Position::Absolute));
                let root = Node {
                    children: vec![wrapper],
                    ..Node::default()
                }
                .with(P::Width(Size::Px(width)))
                .with(P::Position(Position::Relative));
                cases.push((
                    format!("{width}px {ratio:?} {padding}px {minimum}px {preferred:?} {sizing:?}"),
                    root,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_cyclic_replaced_preferred_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn cyclic_replaced_preferred_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_ratio_transferred_padding_as_minimum_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] = 238 * 64;
    });
    let name = "117px [7, 1] 17px 0px Percent(100) BorderBox";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "width", Some(117 * 64), Some(238 * 64))
    );
}

#[test]
fn seeded_unrounded_default_width_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] = 305 * 64;
    });
    let name = "407px [89, 2] 13px 0px Percent(100) ContentBox";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "width", Some(19499), Some(19520))
    );
}
