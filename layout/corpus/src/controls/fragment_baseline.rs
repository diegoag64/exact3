//! The baseline a column container or a clipped item supplies to its flex line.
use super::inline::browser_matches_capture_for;
use crate::{
    document::Node,
    property::{ColumnCount, Extent, Property as P, Size},
    ranges::selected,
};
use exact_layout::{AlignItems, Display, Overflow};

fn cases() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for font in [10, 16] {
        for columns in [false, true] {
            for height in [None, Some(8), Some(37)] {
                let text = Node {
                    text: "xx".into(),
                    ..Node::default().with(P::PaddingTop(Extent::Px(5)))
                };
                let mut item = Node {
                    children: vec![text],
                    ..Node::default().with(P::Width(Size::Px(130)))
                };
                if columns {
                    item.set(P::ColumnCount(ColumnCount(2.try_into().unwrap())));
                } else {
                    item.set(P::Overflow(Overflow::Hidden));
                }
                if let Some(h) = height {
                    item.set(P::Height(Size::Px(h)));
                }
                let root = Node {
                    children: vec![item, Node::default().with(P::Height(Size::Px(53)))],
                    ..Node::default()
                        .with(P::Width(Size::Px(320)))
                        .with(P::FontSize(font))
                        .with(P::LineHeight(font + 6))
                        .with(P::Display(Display::Flex))
                        .with(P::AlignItems(AlignItems::Baseline))
                };
                cases.push((
                    format!("font {font} columns {columns} height {height:?}"),
                    root,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_fragment_baselines() {
    browser_matches_capture_for(selected("columns").unwrap(), "fragment-baselines", &cases());
}

#[test]
fn fragment_baselines() {
    let diff = super::column_short::differing("fragment-baselines", &cases(), |_| {});
    assert!(diff.is_empty(), "{diff:#?}");
    let synthesized = super::column_short::compare_as(
        selected("columns").unwrap(),
        "fragment-baselines",
        &cases(),
        |root| {
            let mut root = root.clone();
            root.set(P::AlignItems(AlignItems::FlexEnd));
            root
        },
        |_| {},
    );
    assert_eq!(synthesized.len(), 10, "{synthesized:#?}");
}

fn nested_scrollers() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for height in [9, 50] {
            for depth in [0, 2] {
                let text = Node {
                    text: "xx".into(),
                    ..Node::default().with(P::PaddingTop(Extent::Px(7)))
                };
                let mut item = Node {
                    children: vec![text],
                    ..Node::default()
                        .with(P::Overflow(Overflow::Hidden))
                        .with(P::Height(Size::Px(height)))
                        .with(P::Display(display))
                };
                for _ in 0..depth {
                    item = Node {
                        children: vec![item],
                        ..Node::default()
                    };
                }
                let row = Node {
                    children: vec![item, Node::default().with(P::Height(Size::Px(43)))],
                    ..Node::default()
                        .with(P::FontSize(16))
                        .with(P::LineHeight(24))
                        .with(P::Display(Display::Flex))
                        .with(P::AlignItems(AlignItems::Baseline))
                };
                rows.push((format!("{display:?} height {height} depth {depth}"), row));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_nested_scroller_baselines() {
    browser_matches_capture_for(
        selected("columns").unwrap(),
        "nested-scroller-baselines",
        &nested_scrollers(),
    );
}

#[test]
fn nested_scroller_baselines_match() {
    let diff =
        super::column_short::differing("nested-scroller-baselines", &nested_scrollers(), |_| {});
    assert!(diff.is_empty(), "{diff:#?}");
    let mut changed = 0;
    for (_, mut row) in nested_scrollers() {
        let y = |row: &Node| {
            let crate::engine::Reading::Frames(frames) =
                crate::engine::read_for(selected("columns").unwrap(), row).unwrap()
            else {
                panic!("a baseline control was refused")
            };
            frames[1].as_ref().unwrap().rect[1]
        };
        let clipped = y(&row);
        let mut node = &mut row.children[0];
        while node.children[0].text.is_empty() {
            node = &mut node.children[0];
        }
        node.set(P::Overflow(Overflow::Visible));
        changed += usize::from(y(&row) != clipped);
    }
    assert_eq!(changed, 6);
}

fn reversed_rows() -> Vec<(String, Node)> {
    use exact_layout::{Direction, FlexDirection};
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for flow in [FlexDirection::Row, FlexDirection::RowReverse] {
            for align in [AlignItems::FlexStart, AlignItems::Baseline] {
                for text in [false, true] {
                    let mut last = Node::default().with(P::Height(Size::Px(37)));
                    if text {
                        last.text = "x".into();
                    }
                    let inner = Node {
                        children: vec![Node::default().with(P::Height(Size::Px(11))), last],
                        ..Node::default()
                            .with(P::Display(Display::Flex))
                            .with(P::FlexDirection(flow))
                            .with(P::Direction(direction))
                            .with(P::AlignItems(align))
                    };
                    let root = Node {
                        children: vec![inner, Node::default().with(P::Height(Size::Px(53)))],
                        ..Node::default()
                            .with(P::Display(Display::Flex))
                            .with(P::AlignItems(AlignItems::Baseline))
                    };
                    cases.push((
                        format!("{direction:?} {flow:?} {align:?} text {text}"),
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
fn browser_reverse_row_baselines() {
    browser_matches_capture_for(
        selected("columns").unwrap(),
        "reverse-row-baselines",
        &reversed_rows(),
    );
}

#[test]
fn reverse_row_baselines_match() {
    let differs = super::column_short::differing("reverse-row-baselines", &reversed_rows(), |_| {});
    assert!(differs.is_empty(), "{differs:#?}");
    let unreversed = super::column_short::compare_as(
        selected("columns").unwrap(),
        "reverse-row-baselines",
        &reversed_rows(),
        |root| {
            let mut node = root.clone();
            node.children[0].set(P::FlexDirection(exact_layout::FlexDirection::Row));
            node
        },
        |_| {},
    );
    assert!(unreversed.len() >= 4, "{unreversed:?}");
}
