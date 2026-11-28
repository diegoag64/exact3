use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Property as P, Ratio, Size},
};
use exact_layout::{AlignItems, Direction, Display, FlexDirection};

const FAMILY: &str = "flex-column-ratio-cross";
const FIT: &str = "line-fit-layout-unit";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (width, height, font, ratio) in [
        (80, 10, 16, [3, 2]),
        (257, 27, 19, [11, 7]),
        (613, 51, 31, [7, 17]),
    ] {
        for aligned in [AlignItems::Baseline, AlignItems::Start] {
            for text in ["XX", "XX XX"] {
                for (kind, limit) in [
                    ("content", None),
                    ("zero minimum", Some(P::MinHeight(Size::Px(0)))),
                    ("preferred height", Some(P::Height(Size::Px(height)))),
                    ("flex basis", Some(P::FlexBasis(Size::Px(height)))),
                ] {
                    let mut item = Node {
                        text: text.into(),
                        ..Node::default()
                    }
                    .with(P::AspectRatio(Ratio::new(ratio[0], ratio[1])));
                    if let Some(limit) = limit {
                        item = item.with(limit);
                    }
                    let root = Node {
                        children: vec![item],
                        ..Node::default()
                    }
                    .with(P::Display(Display::Flex))
                    .with(P::FlexDirection(FlexDirection::Column))
                    .with(P::AlignItems(aligned))
                    .with(P::FontSize(font))
                    .with(P::Width(Size::Px(width)))
                    .with(P::Height(Size::Px(height)));
                    cases.push((
                        format!(
                            "{width}px {height}px {font}px {ratio:?} {aligned:?} {text:?} {kind}"
                        ),
                        root,
                    ));
                }
            }
        }
    }
    cases
}

fn fit_controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for font in [9u16, 28, 77] {
        for direction in [Direction::Ltr, Direction::Rtl] {
            for shortfall in [0, 1, 2, 3] {
                let width = font * 5 * 64 - shortfall;
                let node = Node {
                    text: "XX XX".into(),
                    ..Node::default()
                }
                .with(P::FontSize(font))
                .with(P::Direction(direction))
                .with(P::Width(Size::Units(width)));
                cases.push((
                    format!("{direction:?} {font}px word fit {shortfall}u short"),
                    node,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_flex_column_ratio_cross_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn flex_column_ratio_cross_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_line_fit_matches_its_capture() {
    browser_matches_capture(FIT, &fit_controls());
}

#[test]
fn the_browser_fits_one_unit_but_not_two() {
    matches_browser(FIT, &fit_controls());
}

#[test]
fn seeded_kept_fitted_cross_size_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] = 2048;
    });
    let name = "80px 10px 16px [3, 2] Baseline \"XX\" content";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "width", Some(2047), Some(2048))
    );
}

#[test]
fn seeded_line_break_at_one_unit_is_refused() {
    let cases = fit_controls();
    let differences = compare(FIT, &cases, |frames| {
        let lines = frames[0].as_mut().unwrap().text.as_mut().unwrap();
        if lines.len() == 1 {
            lines.push(lines[0]);
        }
    });
    let name = "Ltr 9px word fit 1u short";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (0, "lines", Some(1), Some(2))
    );
}
