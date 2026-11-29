use super::inline::{browser_matches_capture, matches_browser};
use crate::{
    document::Node,
    property::{Extent, Factor, Length, Maximum, Property as P, Ratio, Size},
};
use exact_layout::{BoxSizing, Display, Position};

const FAMILY: &str = "flex-preferred-contribution";

fn cases() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    let page = |item| {
        let parent = Node {
            children: vec![item],
            ..Default::default()
        }
        .with(P::Display(Display::Flex))
        .with(P::Position(Position::Absolute))
        .with(P::Right(Length::Px(9)));
        Node {
            children: vec![parent],
            ..Default::default()
        }
        .with(P::Position(Position::Relative))
        .with(P::FontSize(10))
        .with(P::Width(Size::Px(320)))
    };
    let text = || Node {
        text: "northbound".into(),
        ..Default::default()
    };
    for preferred in [None, Some(Size::Units(480)), Some(Size::Px(60))] {
        for min in [None, Some(Size::Px(19))] {
            for max in [None, Some(Maximum::Length(Extent::Px(43)))] {
                let mut item = text().with(P::FlexGrow(Factor(2)));
                if let Some(v) = preferred {
                    item.set(P::Width(v));
                }
                if let Some(v) = min {
                    item.set(P::MinWidth(v));
                }
                if let Some(v) = max {
                    item.set(P::MaxWidth(v));
                }
                cases.push((
                    format!("Row preferred {preferred:?} min {min:?} max {max:?}"),
                    page(item),
                ));
            }
        }
    }
    for (name, properties) in [
        (
            "padded border-box",
            vec![
                P::BoxSizing(BoxSizing::BorderBox),
                P::PaddingLeft(Extent::Px(13)),
            ],
        ),
        ("percentage preferred", vec![P::Width(Size::Percent(50))]),
        (
            "ratio",
            vec![P::AspectRatio(Ratio::new(2, 1)), P::Height(Size::Px(15))],
        ),
        ("zero grow", vec![P::FlexGrow(Factor(0))]),
        ("zero shrink", vec![P::FlexShrink(Factor(0))]),
    ] {
        for width in [17, 56] {
            let mut item = text()
                .with(P::Width(Size::Px(width)))
                .with(P::FlexGrow(Factor(2)));
            for property in &properties {
                item.set(property.clone());
            }
            if name == "percentage preferred" {
                item.set(P::MaxWidth(Maximum::Length(Extent::Px(width))));
            }
            cases.push((format!("{name} {width}"), page(item)));
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_flex_preferred_contribution() {
    browser_matches_capture(FAMILY, &cases());
}

#[test]
fn flex_preferred_contribution_matches() {
    matches_browser(FAMILY, &cases());
}

#[test]
fn dropping_the_preferred_width_uses_the_clamped_content_width() {
    use crate::engine::{read_for, Reading};
    let cases = cases();
    let (_, control) = cases
        .iter()
        .find(|(_, root)| {
            let child = &root.children[0].children[0];
            child.properties.contains(&P::Width(Size::Units(480)))
                && child
                    .properties
                    .contains(&P::MaxWidth(Maximum::Length(Extent::Px(43))))
                && !child.properties.iter().any(|p| matches!(p, P::MinWidth(_)))
        })
        .unwrap();
    let mut seed = control.clone();
    seed.children[0].children[0]
        .properties
        .retain(|p| !matches!(p, P::Width(_)));
    let width = |page| {
        let Reading::Frames(frames) = read_for(super::inline::harness(), page).unwrap() else {
            panic!("flex control refused");
        };
        frames[1].as_ref().unwrap().rect[2]
    };
    assert_eq!((width(control), width(&seed)), (480, 43 * 64));
}
