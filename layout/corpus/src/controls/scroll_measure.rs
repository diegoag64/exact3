use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Extent, Maximum, Property as P, Size, Template, Track},
};
use exact_layout::{Display, Overflow};

const FAMILY: &str = "scrollbars-in-measure";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, height, content) in [
        (24, 94, 90),
        (73, 181, 176),
        (163, 437, 429),
        (317, 811, 808),
    ] {
        for (display, nested) in [
            (Display::Block, false),
            (Display::Grid, false),
            (Display::Grid, true),
            (Display::Flex, false),
        ] {
            for (x, extent) in [
                (Overflow::Auto, content),
                (Overflow::Scroll, content),
                (Overflow::Auto, height + 31),
                (Overflow::Auto, height - 30),
            ] {
                let scroller = Node {
                    children: vec![Node::default()
                        .with(P::Width(Size::Px(width + 73)))
                        .with(P::Height(Size::Px(extent)))],
                    ..Node::default()
                }
                .with(if display == Display::Flex {
                    P::MaxHeight(Maximum::Length(Extent::Px(height)))
                } else {
                    P::Height(Size::Px(height))
                })
                .with(P::OverflowX(x))
                .with(P::OverflowY(Overflow::Auto));
                let child = if nested {
                    Node {
                        children: vec![scroller],
                        ..Node::default()
                    }
                } else {
                    scroller
                };
                let mut root = Node {
                    children: vec![child],
                    ..Node::default()
                }
                .with(P::Width(Size::Px(width)))
                .with(P::Display(display));
                if display == Display::Grid {
                    root.set(P::GridColumns(Template::Tracks(vec![Track::fixed(width)])));
                }
                cases.push((
                    format!(
                        "{display:?} {width}x{height} content {extent}px {x:?} nested {nested}"
                    ),
                    root,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_scrollbars_in_measure_match_their_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn scrollbars_in_measure_match_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_second_bar_after_reused_measurement_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        if let Some(port) = frames[1].as_mut().unwrap().port.as_mut() {
            port[2] -= 13 * 64;
        }
    });
    let name = "Grid 24x94 content 90px Auto nested false";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "port-width", Some(1536), Some(704))
    );
}
