use super::inline::{browser_matches_capture, compare, matches_browser, span};
use crate::{
    document::Node,
    property::{Extent, Property as P, Size, Vertical},
};
use exact_layout::Direction;

const FAMILY: &str = "ascent-side-leading";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for font in [1, 5, 20, 37, 90, 129] {
        let mut heights = vec![0, 1, font - 1, font + 1, 2 * font + 1];
        heights.sort_unstable();
        heights.dedup();
        for height in heights {
            for padding in [1, 31, 63] {
                let root = Node {
                    text: if height == 0 { "x" } else { "xx xx xx" }.into(),
                    ..Node::default()
                }
                .with(P::FontSize(font))
                .with(P::LineHeight(height))
                .with(P::PaddingTop(Extent::Units(padding)))
                .with(P::Width(Size::Px(2 * font + 1)));
                cases.push((
                    format!("{font}px font {height}px line {padding}u top"),
                    root,
                ));
            }
        }
    }
    cases.extend(mixed(Direction::Ltr));
    cases
}

pub(super) fn mixed(direction: Direction) -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    // A run's aligned baseline is relative to its line, even if each line
    // starts at a fractional page coordinate.
    for align in [
        Vertical::Baseline,
        Vertical::Top,
        Vertical::Bottom,
        Vertical::Sub,
    ] {
        for (font, height) in [(37, 32), (90, 173)] {
            let root = Node {
                text: "x ".into(),
                children: vec![span("xx xx xx")
                    .with(P::FontSize(font))
                    .with(P::LineHeight(height))
                    .with(P::VerticalAlign(align))],
                ..Node::default()
            }
            .with(P::Direction(direction))
            .with(P::FontSize(20))
            .with(P::LineHeight(21))
            .with(P::PaddingTop(Extent::Units(31)))
            .with(P::Width(Size::Px(4 * font)));
            cases.push((
                format!("{direction:?} {align:?} {font}px font {height}px line"),
                root,
            ));
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_ascent_side_leading_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn ascent_side_leading_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_ascent_side_leading_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[0].as_mut().unwrap().text.as_mut().unwrap()[0][1] += 32;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences
        .iter()
        .all(|(_, result)| { result.difference.is_some_and(|d| d.edge == "line-y") }));
}
