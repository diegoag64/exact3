use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::{Element, Node},
    property::{Border, Extent, Maximum, Property as P, Size},
};
use exact_layout::{BoxSizing, Display};

const FAMILY: &str = "cyclic-replaced-maximum";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, natural, authored, padding) in [
        (181, [350, 175], 207, 0),
        (329, [439, 197], 327, 2),
        (641, [1137, 723], 467, 7),
        (1201, [419, 713], 305, 13),
    ] {
        for percent in [41, 100, 183] {
            for sizing in [BoxSizing::ContentBox, BoxSizing::BorderBox] {
                for preferred in [Size::Auto, Size::Px(authored)] {
                    let image = Node {
                        element: Element::image(natural[0], natural[1]),
                        ..Node::default()
                    }
                    .with(P::Display(Display::Block))
                    .with(P::Width(preferred))
                    .with(P::MaxWidth(Maximum::Length(Extent::Percent(percent))))
                    .with(P::BorderRight(Border(padding)))
                    .with(P::PaddingLeft(Extent::Px(padding)))
                    .with(P::BoxSizing(sizing));
                    let wrapper = Node {
                        children: vec![image],
                        ..Node::default()
                    };
                    let root = Node {
                        children: vec![wrapper.clone(), wrapper],
                        ..Node::default()
                    }
                    .with(P::Width(Size::Px(width)))
                    .with(P::Display(Display::Flex));
                    cases.push((
                        format!(
                            "{width}px {natural:?} {preferred:?} {percent}% {padding}px {sizing:?}"
                        ),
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
fn browser_cyclic_replaced_maximum_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn cyclic_replaced_maximum_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_preferred_inline_width_as_minimum_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] = 207 * 64;
    });
    let name = "181px [350, 175] Px(207) 100% 0px ContentBox";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "width", Some(5792), Some(207 * 64))
    );
}
