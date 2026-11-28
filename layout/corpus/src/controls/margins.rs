use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Border, Extent, Length, Property as P, Size},
};
use exact_layout::Overflow;

const FAMILY: &str = "minimum-height-end-margin";
const SCROLL: &str = "scroll-collapsed-block-margins";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for height in [0u16, 31 * 64 + 1, 173 * 64 + 33] {
        let mut minimums = vec![
            0,
            height.saturating_sub(1),
            height,
            height + 1,
            height + 210 * 64,
        ];
        minimums.sort_unstable();
        minimums.dedup();
        for minimum in minimums {
            for margin in [-80, 17, 113] {
                for border in [0, 3] {
                    let child = Node::default()
                        .with(P::Height(Size::Units(height)))
                        .with(P::MarginBottom(Length::Px(margin)));
                    let parent = Node {
                        children: vec![child],
                        ..Node::default()
                    }
                    .with(P::MinHeight(Size::Units(minimum)))
                    .with(P::BorderBottom(Border(border)));
                    let following = Node::default().with(P::Height(Size::Px(5)));
                    let root = Node {
                        children: vec![parent, following],
                        ..Node::default()
                    };
                    cases.push((
                        format!("{height}u child {minimum}u minimum {margin}px margin {border}px border"),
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
fn browser_minimum_height_end_margin_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn minimum_height_end_margin_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_minimum_height_end_margin_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[3].as_mut().unwrap().rect[1] += 64;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences.iter().all(|(_, result)| {
        result
            .difference
            .is_some_and(|d| d.node == 3 && d.edge == "y")
    }));
}

pub(super) fn scroll_controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for margins in [
        vec![(103, 53)],
        vec![(41, 71), (8, 89)],
        vec![(-47, 29), (31, -17)],
        vec![(-19, -47), (18, -11), (42, -13)],
        vec![(78, -16), (-22, 17), (93, 114)],
    ] {
        for height in [None, Some(6), Some(173)] {
            for trailing in [false, true] {
                for padding in [0, 9] {
                    let mut children: Vec<_> = margins
                        .iter()
                        .map(|&(top, bottom)| {
                            Node::default()
                                .with(P::MarginTop(Length::Px(top)))
                                .with(P::MarginBottom(Length::Px(bottom)))
                        })
                        .collect();
                    if trailing {
                        children.push(Node::default().with(P::Height(Size::Px(21))));
                    }
                    let mut root = Node {
                        children,
                        ..Node::default()
                    }
                    .with(P::Overflow(Overflow::Hidden))
                    .with(P::PaddingBottom(Extent::Px(padding)));
                    if let Some(height) = height {
                        root = root.with(P::Height(Size::Px(height)));
                    }
                    cases.push((
                        format!(
                            "{margins:?} height {height:?} padding {padding}px trailing {trailing}"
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
fn browser_scroll_collapsed_block_margins_match_their_capture() {
    browser_matches_capture(SCROLL, &scroll_controls());
}

#[test]
fn scroll_collapsed_block_margins_match_the_browser() {
    matches_browser(SCROLL, &scroll_controls());
}

#[test]
fn seeded_scroll_collapsed_block_margins_are_refused() {
    let cases = scroll_controls();
    let differences = compare(SCROLL, &cases, |frames| {
        frames[0].as_mut().unwrap().scroll[1] += 1;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences.iter().all(|(_, result)| {
        result
            .difference
            .is_some_and(|d| d.node == 0 && d.edge == "scroll-height")
    }));
}
