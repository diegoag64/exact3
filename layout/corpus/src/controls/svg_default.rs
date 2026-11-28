use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::{Element, Node},
    property::{Extent, Maximum, Property as P, Size},
};
use exact_layout::{Display, Overflow};

const FAMILY: &str = "svg-default-flex-minimum";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for width in [109, 401, 611, 1009] {
        for display in [Display::Block, Display::Flex] {
            for (maximum, visible) in [None, Some(61), Some(100), Some(163)]
                .into_iter()
                .flat_map(|maximum| [false, true].map(move |visible| (maximum, visible)))
            {
                let mut svg = Node {
                    element: Element::Svg(None),
                    ..Node::default()
                }
                .with(P::Display(Display::Block));
                if visible {
                    svg = svg
                        .with(P::OverflowX(Overflow::Visible))
                        .with(P::OverflowY(Overflow::Visible));
                }
                if let Some(maximum) = maximum {
                    svg.set(P::MaxWidth(Maximum::Length(Extent::Percent(maximum))));
                }
                let root = Node {
                    children: vec![svg.clone(), svg],
                    ..Node::default()
                }
                .with(P::Width(Size::Px(width)))
                .with(P::Display(display));
                cases.push((
                    format!("{display:?} {width}px max {maximum:?} visible {visible}"),
                    root,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_svg_default_flex_minimum_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn svg_default_flex_minimum_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_visible_svg_default_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] = 300 * 64;
    });
    let name = "Flex 401px max None visible false";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "width", Some(12832), Some(19200))
    );
}
