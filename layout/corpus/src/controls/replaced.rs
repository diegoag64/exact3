use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::{Element, Node},
    property::{Border, Extent, Maximum, Property as P, Ratio, Size},
};
use exact_layout::{BoxSizing, Direction, Display};

const FAMILY: &str = "replaced-ratio-transfer";
const INLINE: &str = "inline-replaced-auto-size";
const NATURAL: &str = "natural-ratio-exact-multiples";

fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, height, numerator, denominator) in [
        (20, 52, 9, 7),
        (3, 211, 5, 113),
        (619, 17, 113, 6),
        (301, 157, 93, 89),
    ] {
        for container in [Display::Block, Display::Flex, Display::Grid] {
            for sizing in [BoxSizing::ContentBox, BoxSizing::BorderBox] {
                for (constraint, name) in [
                    (None, "auto"),
                    (
                        Some(P::MaxWidth(Maximum::Length(Extent::Units(65)))),
                        "small inline maximum",
                    ),
                    (
                        Some(P::MaxHeight(Maximum::Length(Extent::Units(127)))),
                        "small block maximum",
                    ),
                    (Some(P::Height(Size::Units(2931))), "definite block"),
                    (Some(P::Width(Size::Units(4097))), "definite inline"),
                    (Some(P::MinWidth(Size::Units(7681))), "large inline minimum"),
                ] {
                    let mut image = Node {
                        element: Element::image(width, height),
                        ..Node::default()
                    }
                    .with(P::Display(Display::Block))
                    .with(P::AspectRatio(Ratio::new(numerator, denominator)))
                    .with(P::BoxSizing(sizing))
                    .with(P::BorderLeft(Border(1)))
                    .with(P::PaddingBottom(Extent::Units(17)));
                    if let Some(constraint) = constraint {
                        image = image.with(constraint);
                    }
                    let root = Node {
                        children: vec![image],
                        ..Node::default()
                    }
                    .with(P::Display(container))
                    .with(P::Width(Size::Px(783)));
                    cases.push((
                        format!("{width}x{height} {numerator}/{denominator} {container:?} {sizing:?} {name}"),
                        root,
                    ));
                }
            }
        }
    }
    for (width, height) in [(112, 34), (619, 17), (31, 953)] {
        for maximum in [64, 127, 259, 1501, 14337] {
            let image = Node {
                element: Element::image(width, height),
                ..Node::default()
            }
            .with(P::Display(Display::Block))
            .with(P::MaxWidth(Maximum::Length(Extent::Units(maximum))));
            let root = Node {
                children: vec![image],
                ..Node::default()
            };
            cases.push((format!("natural {width}x{height} max {maximum}u"), root));
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_replaced_ratio_transfer_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn replaced_ratio_transfer_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_replaced_ratio_transfer_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] += 1;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences.iter().all(|(_, result)| {
        result
            .difference
            .is_some_and(|d| d.node == 1 && d.edge == "width")
    }));
}

fn inline_controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, height, ratio) in [
        (19, 27, Ratio::new(5, 43)),
        (89, 88, Ratio::new(131, 69)),
        (317, 113, Ratio::new(23, 2)),
    ] {
        for direction in [Direction::Ltr, Direction::Rtl] {
            for limit in [
                None,
                Some(P::Width(Size::Units(2705))),
                Some(P::MaxWidth(Maximum::Length(Extent::Units(4017)))),
                Some(P::MaxHeight(Maximum::Length(Extent::Units(1887)))),
            ] {
                for authored in [false, true] {
                    let mut image = Node {
                        element: Element::image(width, height),
                        ..Node::default()
                    };
                    if authored {
                        image = image.with(P::AspectRatio(ratio));
                    }
                    if let Some(limit) = limit.clone() {
                        image = image.with(limit);
                    }
                    for line in [412, 60] {
                        let root = Node {
                            text: "xx ".into(),
                            children: vec![image.clone()],
                            ..Node::default()
                        }
                        .with(P::Direction(direction))
                        .with(P::Width(Size::Px(line)))
                        .with(P::FontSize(20));
                        let name =
                            format!("{direction:?} {width}x{height} {limit:?} authored {authored}");
                        cases.push((
                            if line == 412 {
                                name
                            } else {
                                format!("{name} line {line}px")
                            },
                            root,
                        ));
                    }
                }
            }
            // A definite height alone, padding on both sides and text after
            // the image: the advance the text follows is the image's.
            for padding in [3, 17] {
                let image = Node {
                    element: Element::image(width, height),
                    ..Node::default()
                }
                .with(P::Height(Size::Px(41)))
                .with(P::PaddingLeft(Extent::Px(padding)))
                .with(P::PaddingRight(Extent::Px(padding)));
                let root = Node {
                    text: "xx ".into(),
                    children: vec![image, super::inline::span(" yy")],
                    ..Node::default()
                }
                .with(P::Direction(direction))
                .with(P::Width(Size::Px(412)))
                .with(P::FontSize(20));
                cases.push((
                    format!(
                        "{direction:?} {width}x{height} height 41px padding {padding}px then text"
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
fn browser_inline_replaced_auto_size_matches_its_capture() {
    browser_matches_capture(INLINE, &inline_controls());
}

#[test]
fn inline_replaced_auto_size_matches_the_browser() {
    matches_browser(INLINE, &inline_controls());
}

#[test]
fn seeded_inline_replaced_auto_size_is_refused() {
    let cases = inline_controls();
    let differences = compare(INLINE, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[3] += 1;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences.iter().all(|(_, result)| {
        result
            .difference
            .is_some_and(|d| d.node == 1 && d.edge == "height")
    }));
}

fn natural_controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, height) in [(89, 88), (167, 158), (389, 333), (471, 16), (17, 683)] {
        for container in [Display::Block, Display::Flex, Display::Grid] {
            for (size, name) in [
                (None, "auto"),
                (Some(P::Width(Size::Px(width))), "natural width"),
                (Some(P::Height(Size::Px(height))), "natural height"),
                (Some(P::Width(Size::Px(2 * width))), "twice width"),
                (Some(P::Height(Size::Px(2 * height))), "twice height"),
            ] {
                let mut image = Node {
                    element: Element::image(width, height),
                    ..Node::default()
                }
                .with(P::Display(Display::Block));
                if let Some(size) = size {
                    image = image.with(size);
                }
                let root = Node {
                    children: vec![image],
                    ..Node::default()
                }
                .with(P::Display(container))
                .with(P::Width(Size::Px(1601)));
                cases.push((format!("{width}x{height} {container:?} {name}"), root));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_natural_ratio_exact_multiples_match_their_capture() {
    browser_matches_capture(NATURAL, &natural_controls());
}

#[test]
fn natural_ratio_exact_multiples_match_the_browser() {
    matches_browser(NATURAL, &natural_controls());
}

#[test]
fn seeded_natural_ratio_exact_multiples_are_refused() {
    let cases = natural_controls();
    let differences = compare(NATURAL, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[3] -= 1;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences.iter().all(|(_, result)| {
        result
            .difference
            .is_some_and(|d| d.node == 1 && d.edge == "height")
    }));
}
