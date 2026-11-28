use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::{Element, Node},
    property::{Extent, Maximum, Property as P, Size},
};
use exact_layout::Display;

const FAMILY: &str = "cyclic-replaced-inline-minimum";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, natural, block_minimum, inline_minimum) in [
        (198, [440, 220], 117, 17),
        (632, [712, 356], 415, 103),
        (1198, [810, 405], 711, 607),
    ] {
        for maximum in [false, true] {
            for minimum in [0, inline_minimum] {
                for nested in [false, true] {
                    let leaf = Node {
                        element: Element::image(natural[0], natural[1]),
                        ..Node::default()
                    }
                    .with(P::Display(Display::Block))
                    .with(P::MinWidth(Size::Px(minimum)))
                    .with(P::MinHeight(Size::Px(block_minimum)))
                    .with(if maximum {
                        P::MaxWidth(Maximum::Length(Extent::Percent(100)))
                    } else {
                        P::Width(Size::Percent(100))
                    });
                    let item = if nested {
                        Node {
                            children: vec![leaf],
                            ..Node::default()
                        }
                    } else {
                        leaf
                    };
                    let root = Node {
                        children: vec![item.clone(), item],
                        ..Node::default()
                    }
                    .with(P::Width(Size::Px(width)))
                    .with(P::Display(Display::Flex));
                    cases.push((
                        format!("{width}px {natural:?} block min {block_minimum} inline min {minimum} maximum {maximum} nested {nested}"),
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
fn browser_cyclic_replaced_inline_minimum_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn cyclic_replaced_inline_minimum_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_transferred_opposite_minimum_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] = 234 * 64;
    });
    let name = "198px [440, 220] block min 117 inline min 0 maximum false nested true";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "width", Some(99 * 64), Some(234 * 64))
    );
}
