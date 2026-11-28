use super::inline::{browser_matches_capture, compare, matches_browser, span};
use crate::{
    document::Node,
    property::{Extent, Length, Property as P, Size, Vertical},
};
use exact_layout::Display;

const FAMILY: &str = "inline-vertical-align";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for align in [
        Vertical::Baseline,
        Vertical::Sub,
        Vertical::Super,
        Vertical::Top,
        Vertical::Bottom,
        Vertical::Middle,
        Vertical::TextTop,
        Vertical::TextBottom,
        Vertical::Offset(-17),
        Vertical::Offset(23),
    ] {
        for (root_font, child_font, line, height) in
            [(20, 10, 14, 12), (38, 52, 60, 75), (80, 110, 94, 176)]
        {
            for atomic in [false, true] {
                let mut child = span("y")
                    .with(P::FontSize(child_font))
                    .with(P::LineHeight(line))
                    .with(P::VerticalAlign(align));
                if atomic {
                    child = child
                        .with(P::Display(Display::InlineBlock))
                        .with(P::Width(Size::Px(193)))
                        .with(P::Height(Size::Px(height)))
                        .with(P::MarginTop(Length::Px(-3)))
                        .with(P::MarginBottom(Length::Px(5)));
                } else {
                    child = child.with(P::PaddingTop(Extent::Px(8)));
                }
                let root = Node {
                    text: "x".into(),
                    children: vec![child],
                    ..Node::default()
                }
                .with(P::FontSize(root_font))
                .with(P::LineHeight(root_font + 4))
                .with(P::Width(Size::Px(540)));
                cases.push((
                    format!("{align:?} {root_font}px parent {child_font}px font {line}px line {height}px height atomic {atomic}"),
                    root,
                ));
            }
        }
    }
    for (outer, inner) in [
        (Vertical::Super, Vertical::TextTop),
        (Vertical::Middle, Vertical::Offset(-17)),
        (Vertical::Top, Vertical::Bottom),
        (Vertical::Bottom, Vertical::Top),
    ] {
        for height in [24, 120] {
            let outer_box = Node {
                children: vec![span("y")
                    .with(P::VerticalAlign(inner))
                    .with(P::FontSize(height))
                    .with(P::LineHeight(height + 6))],
                ..span("z")
            }
            .with(P::VerticalAlign(outer))
            .with(P::FontSize(40))
            .with(P::LineHeight(50));
            let root = Node {
                text: "x".into(),
                children: vec![outer_box],
                ..Node::default()
            }
            .with(P::FontSize(20))
            .with(P::LineHeight(30))
            .with(P::Width(Size::Px(540)));
            cases.push((format!("nested {outer:?} {inner:?} {height}px"), root));
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_inline_vertical_align_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn inline_vertical_align_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_vertical_alignment_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        let child = frames[1].as_mut().unwrap();
        if let Some(pieces) = &mut child.pieces {
            pieces[0][1] += 64;
        } else {
            child.rect[1] += 64;
        }
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences.iter().all(|(_, result)| {
        result
            .difference
            .is_some_and(|d| matches!(d.edge, "piece-y" | "y"))
    }));
}
