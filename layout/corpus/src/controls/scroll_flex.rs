use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Border, Extent, Factor, Property as P, Size},
};
use exact_layout::{BoxSizing, Direction, Display, FlexDirection, Overflow};

const FAMILY: &str = "flex-basis-with-classic-gutter";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for axis in [FlexDirection::Row, FlexDirection::Column] {
            let row = axis == FlexDirection::Row;
            let main = if row { P::Width } else { P::Height };
            let cross = if row { P::Height } else { P::Width };
            let overflow = if row { P::OverflowY } else { P::OverflowX };
            for sizing in [BoxSizing::ContentBox, BoxSizing::BorderBox] {
                for basis in [0, 1, 127, 425, 832, 4801] {
                    let scroller = Node::default()
                        .with(overflow(Overflow::Scroll))
                        .with(P::FlexBasis(Size::Units(basis)))
                        .with(P::FlexGrow(Factor(3)))
                        .with(P::BoxSizing(sizing))
                        .with(cross(Size::Px(53)));
                    let scroller = if basis >= 425 {
                        scroller
                            .with(P::PaddingTop(Extent::Units(33)))
                            .with(P::BorderLeft(Border(2)))
                    } else {
                        scroller
                    };
                    let ordinary = |basis, grow| {
                        Node::default()
                            .with(P::FlexBasis(Size::Units(basis)))
                            .with(P::FlexGrow(Factor(grow)))
                            .with(cross(Size::Px(53)))
                    };
                    let root = Node {
                        children: vec![scroller, ordinary(239, 1), ordinary(2883, 6)],
                        ..Node::default()
                    }
                    .with(P::Display(Display::Flex))
                    .with(P::FlexDirection(axis))
                    .with(P::Direction(direction))
                    .with(main(Size::Units(34683)));
                    cases.push((
                        format!("{direction:?} {axis:?} {sizing:?} {basis}u basis"),
                        root,
                    ));
                }
            }
            let child = Node::default()
                .with(P::Overflow(Overflow::Scroll))
                .with(P::FlexBasis(Size::Px(0)))
                .with(cross(Size::Px(53)));
            let root = Node {
                children: vec![child],
                ..Node::default()
            }
            .with(P::Display(Display::Flex))
            .with(P::FlexDirection(axis))
            .with(P::Direction(direction))
            .with(main(Size::Px(0)));
            cases.push((format!("{direction:?} {axis:?} zero offer"), root));
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_flex_basis_with_classic_gutter_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn flex_basis_with_classic_gutter_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_flex_basis_with_classic_gutter_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] += 64;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences.iter().all(|(_, result)| {
        result
            .difference
            .is_some_and(|d| d.node == 1 && d.edge == "width")
    }));
}
