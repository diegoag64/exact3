//! The height of an automatic row, with forced breaks or subpixel content.
use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{BreakBetween, ColumnCount, ColumnFill, Extent, Property as P, Size},
};
use exact_layout::Direction;

const FAMILY: &str = "column-row-height";

fn cases() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (fill, heights) in [
            (ColumnFill::Auto, vec![21, 37]),
            (ColumnFill::Auto, vec![55, 31, 19]),
            (ColumnFill::Balance, vec![0]),
        ] {
            for padding in [0, 7] {
                let mut root = Node::default()
                    .with(P::Width(Size::Px(210)))
                    .with(P::Direction(direction))
                    .with(P::ColumnCount(ColumnCount(3.try_into().unwrap())))
                    .with(P::ColumnFill(fill))
                    .with(P::PaddingTop(Extent::Px(padding)));
                for (i, &height) in heights.iter().enumerate() {
                    let mut child = Node::default().with(P::Height(Size::Px(height)));
                    if i > 0 {
                        child.set(P::BreakBefore(BreakBetween::Column));
                    }
                    root.children.push(child);
                }
                rows.push((
                    format!("{direction:?} {fill:?} {heights:?} padding {padding}"),
                    root,
                ));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_automatic_column_row_height() {
    browser_matches_capture(FAMILY, &cases());
}

#[test]
fn automatic_column_row_height() {
    let cases = cases();
    matches_browser(FAMILY, &cases);
    let wrong = compare(FAMILY, &cases, |frames| {
        let sum = frames[1..].iter().flatten().map(|f| f.rect[3]).sum::<i32>();
        let tallest = frames[1..]
            .iter()
            .flatten()
            .map(|f| f.rect[3])
            .max()
            .unwrap();
        frames[0].as_mut().unwrap().rect[3] += sum.max(64) - tallest;
    });
    assert_eq!(wrong.len(), cases.len());
}

fn forced_margins() -> Vec<(String, Node)> {
    use crate::property::Length;
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for previous in [0, 31] {
            for (own, descendant) in [(0, 17), (23, 7), (5, 29)] {
                let mut root = Node::default()
                    .with(P::Direction(direction))
                    .with(P::Width(Size::Px(200)))
                    .with(P::Height(Size::Px(110)))
                    .with(P::ColumnCount(ColumnCount(2.try_into().unwrap())));
                let prior = Node::default()
                    .with(P::Height(Size::Px(20)))
                    .with(P::MarginBottom(Length::Px(previous)));
                let mut after = Node::default().with(P::MarginTop(Length::Px(own)));
                after.children.push(
                    Node::default()
                        .with(P::Height(Size::Px(24)))
                        .with(P::MarginTop(Length::Px(descendant)))
                        .with(P::BreakBefore(BreakBetween::Column)),
                );
                root.children = vec![prior, after];
                rows.push((
                    format!("{direction:?} prior {previous} outer {own} inner {descendant}"),
                    root,
                ));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_propagated_column_break_margins() {
    browser_matches_capture("column-forced-margin", &forced_margins());
}

#[test]
fn propagated_column_break_margins() {
    let cases = forced_margins();
    matches_browser("column-forced-margin", &cases);
    let dropped = super::column_short::compare_as(
        super::inline::harness(),
        "column-forced-margin",
        &cases,
        |n| {
            let mut n = n.clone();
            n.children[1].children[0].set(P::MarginTop(crate::property::Length::Px(0)));
            n
        },
        |_| {},
    );
    assert_eq!(dropped.len(), 8);
}

fn empty_before_forced() -> Vec<(String, Node)> {
    use crate::property::Length;
    use exact_layout::Overflow;
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for height in [0, 1] {
            for margin in [0, 53] {
                let mut root = Node::default()
                    .with(P::Direction(direction))
                    .with(P::Width(Size::Px(320)))
                    .with(P::ColumnCount(ColumnCount(3.try_into().unwrap())))
                    .with(P::ColumnGap(Extent::Px(8)));
                let prior = Node::default()
                    .with(P::Height(Size::Px(177)))
                    .with(P::Overflow(Overflow::Hidden));
                let marker = Node::default()
                    .with(P::Height(Size::Px(height)))
                    .with(P::MarginTop(Length::Px(margin)))
                    .with(P::Overflow(Overflow::Hidden));
                let after = Node::default()
                    .with(P::Height(Size::Px(36)))
                    .with(P::MarginTop(Length::Px(185)))
                    .with(P::BreakBefore(BreakBetween::Column))
                    .with(P::Overflow(Overflow::Hidden));
                root.children = vec![prior, marker, after];
                rows.push((
                    format!("{direction:?} marker {height} margin {margin}"),
                    root,
                ));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_empty_before_forced() {
    browser_matches_capture("column-empty-before-forced", &empty_before_forced());
}
#[test]
fn empty_before_forced_matches() {
    let cases = empty_before_forced();
    matches_browser("column-empty-before-forced", &cases);
    let seed = super::column_short::compare_as(
        super::inline::harness(),
        "column-empty-before-forced",
        &cases,
        |n| {
            let mut n = n.clone();
            n.children[2].set(P::BreakBefore(BreakBetween::Auto));
            n
        },
        |_| {},
    );
    assert_eq!(seed.len(), cases.len());
}

fn overflowing_paragraph() -> Vec<(String, Node)> {
    use exact_layout::{Overflow, Position};
    let mut rows = Vec::new();
    for positioned in [false, true] {
        for clipped in [false, true] {
            for height in [8, 32] {
                let mut text = Node {
                    text: "xx".into(),
                    ..Node::default().with(P::Height(Size::Px(height)))
                };
                if clipped {
                    text.set(P::Overflow(Overflow::Hidden));
                }
                let mut root = Node {
                    children: vec![text],
                    ..Node::default()
                        .with(P::Width(Size::Px(180)))
                        .with(P::ColumnCount(ColumnCount(2.try_into().unwrap())))
                        .with(P::ColumnFill(ColumnFill::Auto))
                        .with(P::FontSize(12))
                        .with(P::LineHeight(22))
                };
                if positioned {
                    root.set(P::Position(Position::Absolute));
                }
                rows.push((
                    format!("positioned {positioned} clipped {clipped} height {height}"),
                    root,
                ));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_row_with_overflowing_paragraph() {
    browser_matches_capture("column-overflowing-paragraph", &overflowing_paragraph());
}

#[test]
fn row_with_overflowing_paragraph() {
    let cases = overflowing_paragraph();
    matches_browser("column-overflowing-paragraph", &cases);
    let truncated = compare("column-overflowing-paragraph", &cases, |frames| {
        let child_height = frames[1].as_ref().unwrap().rect[3];
        frames[0].as_mut().unwrap().rect[3] = child_height;
    });
    assert_eq!(truncated.len(), 2);
}

fn leading_column_margin() -> Vec<(String, Node)> {
    use crate::property::Length;
    use exact_layout::Display;
    let mut controls = Vec::new();
    for count in [1u8, 2, 3, 4] {
        for fixed_width in [false, true] {
            for height in [17, 40] {
                for margin in [0, height as i16, 24, 86] {
                    for child_height in [0, 8, 65] {
                        let child = Node::default()
                            .with(P::Height(Size::Px(child_height)))
                            .with(P::MarginTop(Length::Px(margin)));
                        let mut columns = Node {
                            children: vec![child],
                            ..Node::default()
                        }
                        .with(P::Height(Size::Px(height)))
                        .with(P::ColumnCount(ColumnCount(count.try_into().unwrap())))
                        .with(P::ColumnGap(Extent::Px(10)));
                        if fixed_width {
                            columns.set(P::Width(Size::Px(140)));
                        }
                        let root = Node {
                            children: vec![columns],
                            ..Node::default()
                        }
                        .with(P::Display(Display::Flex))
                        .with(P::Width(Size::Px(320)));
                        controls.push((format!("{count} tracks width {fixed_width} height {height} margin {margin} child {child_height}"), root));
                    }
                }
            }
        }
    }
    controls
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_leading_column_margin() {
    super::inline::browser_matches_capture_for(
        crate::ranges::selected("columns").unwrap(),
        "column-leading-margin",
        &leading_column_margin(),
    );
}

#[test]
fn leading_column_margin_matches() {
    let errors =
        super::column_short::differing("column-leading-margin", &leading_column_margin(), |_| {});
    assert!(errors.is_empty(), "{errors:#?}");
    let lost = super::column_short::compare_as(
        crate::ranges::selected("columns").unwrap(),
        "column-leading-margin",
        &leading_column_margin(),
        |root| {
            let mut root = root.clone();
            root.children[0].children[0].set(P::MarginTop(crate::property::Length::Px(0)));
            root
        },
        |_| {},
    );
    assert_eq!(lost.len(), 144, "{lost:#?}");
}

fn parallel_forced_edges() -> Vec<(String, Node)> {
    use crate::property::{Template, Track};
    use exact_layout::{Direction, Display};
    let mut cases = Vec::new();
    for dir in [Direction::Ltr, Direction::Rtl] {
        for display in [Display::Flex, Display::Grid] {
            for edge in [0, 1] {
                for ordinal in 0..3 {
                    let mut row = Node::default().with(P::Display(display));
                    if display == Display::Grid {
                        row.set(P::GridColumns(Template::Tracks(vec![Track::fixed(16); 3])));
                    }
                    for i in 0..3 {
                        let mut leaf = Node::default()
                            .with(P::Width(Size::Px(16)))
                            .with(P::Height(Size::Px(8)));
                        if i == ordinal {
                            leaf.set(if edge == 0 {
                                P::BreakBefore(BreakBetween::Column)
                            } else {
                                P::BreakAfter(BreakBetween::Column)
                            });
                        }
                        row.children.push(leaf);
                    }
                    let root = Node {
                        children: vec![
                            Node::default().with(P::Height(Size::Px(12))),
                            row,
                            Node::default().with(P::Height(Size::Px(10))),
                        ],
                        ..Node::default()
                            .with(P::Direction(dir))
                            .with(P::Width(Size::Px(300)))
                            .with(P::ColumnCount(ColumnCount(3.try_into().unwrap())))
                            .with(P::Height(Size::Px(80)))
                            .with(P::ColumnFill(ColumnFill::Auto))
                    };
                    for (label, height, fill) in [
                        ("sequential", Size::Px(80), ColumnFill::Auto),
                        ("balanced", Size::Px(80), ColumnFill::Balance),
                        ("automatic", Size::Auto, ColumnFill::Auto),
                        ("balanced auto", Size::Auto, ColumnFill::Balance),
                    ] {
                        let mut root = root.clone();
                        root.set(P::Height(height));
                        root.set(P::ColumnFill(fill));
                        cases.push((
                            format!("{dir:?} {display:?} {label} edge {edge} item {ordinal}"),
                            root,
                        ));
                    }
                }
            }
        }
    }
    cases
}
#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_parallel_column_breaks() {
    super::inline::browser_matches_capture_for(
        crate::ranges::selected("columns").unwrap(),
        "parallel-column-breaks",
        &parallel_forced_edges(),
    );
}
#[test]
fn parallel_column_breaks_match() {
    let differences =
        super::column_short::differing("parallel-column-breaks", &parallel_forced_edges(), |_| {});
    assert!(differences.is_empty(), "{differences:#?}");
    let missed = super::column_short::compare_as(
        crate::ranges::selected("columns").unwrap(),
        "parallel-column-breaks",
        &parallel_forced_edges(),
        |n| {
            let mut n = n.clone();
            for item in &mut n.children[1].children {
                item.set(P::BreakBefore(BreakBetween::Auto));
                item.set(P::BreakAfter(BreakBetween::Auto));
            }
            n
        },
        |_| {},
    );
    assert_eq!(missed.len(), 72);
}

fn indivisible_after_margin() -> Vec<(String, Node)> {
    use crate::document::Element;
    use crate::property::Length;
    use exact_layout::{Display, Overflow};
    let mut cases = Vec::new();
    for kind in ["image", "scroll", "padded block"] {
        for height in [None, Some(17), Some(50)] {
            for margin in [0, 13, 80] {
                for child_size in [8, 64] {
                    let mut child = Node::default()
                        .with(P::Display(Display::Block))
                        .with(P::MarginTop(Length::Px(margin)))
                        .with(P::Height(Size::Px(child_size)))
                        .with(P::Width(Size::Px(25)));
                    match kind {
                        "image" => child.element = Element::image(25, child_size),
                        "scroll" => child.set(P::Overflow(Overflow::Hidden)),
                        _ => child.set(P::PaddingLeft(Extent::Px(7))),
                    }
                    let mut outer = Node {
                        children: vec![child],
                        ..Node::default()
                            .with(P::Width(Size::Px(156)))
                            .with(P::ColumnCount(ColumnCount(3.try_into().unwrap())))
                            .with(P::ColumnGap(Extent::Px(9)))
                    };
                    if let Some(h) = height {
                        outer.set(P::Height(Size::Px(h)));
                    }
                    cases.push((
                        format!("{kind} height {height:?} margin {margin} child {child_size}"),
                        outer,
                    ));
                }
            }
        }
    }
    cases
}
#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_indivisible_after_margin() {
    super::inline::browser_matches_capture_for(
        crate::ranges::selected("columns").unwrap(),
        "indivisible-after-margin",
        &indivisible_after_margin(),
    );
}
#[test]
fn indivisible_after_margin_matches() {
    let differences = super::column_short::differing(
        "indivisible-after-margin",
        &indivisible_after_margin(),
        |_| {},
    );
    assert!(differences.is_empty(), "{differences:#?}");
    let seed = super::column_short::compare_as(
        crate::ranges::selected("columns").unwrap(),
        "indivisible-after-margin",
        &indivisible_after_margin(),
        |n| {
            let mut n = n.clone();
            n.children[0].set(P::MarginTop(crate::property::Length::Px(0)));
            n
        },
        |_| {},
    );
    assert_eq!(seed.len(), 36);
}

fn space_after_lines() -> Vec<(String, Node)> {
    use crate::document::Element;
    use exact_layout::Display;
    let mut cases = Vec::new();
    for count in [2u8, 3] {
        for height in [26, 47, 79] {
            for next in [false, true] {
                for fixed in [false, true] {
                    let para = Node {
                        text: "xx".into(),
                        ..Node::default()
                    }
                    .with(P::Height(Size::Px(height)));
                    let following = if next {
                        Node {
                            element: Element::image(19, 15),
                            ..Node::default()
                        }
                        .with(P::Display(Display::Block))
                    } else {
                        Node {
                            text: "yy".into(),
                            ..Node::default()
                        }
                    };
                    let mut parent = Node {
                        children: vec![para, following],
                        ..Node::default()
                            .with(P::Width(Size::Px(246)))
                            .with(P::ColumnCount(ColumnCount(count.try_into().unwrap())))
                            .with(P::FontSize(12))
                            .with(P::LineHeight(18))
                    };
                    if fixed {
                        parent.set(P::Height(Size::Px(30)));
                        parent.set(P::ColumnFill(ColumnFill::Auto));
                    }
                    cases.push((
                        format!("{count} tracks height {height} image {next} fixed {fixed}"),
                        parent,
                    ));
                }
            }
        }
    }
    cases
}
#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_space_after_lines() {
    super::inline::browser_matches_capture_for(
        crate::ranges::selected("columns").unwrap(),
        "column-space-after-lines",
        &space_after_lines(),
    );
}
#[test]
fn space_after_lines_matches() {
    let differences =
        super::column_short::differing("column-space-after-lines", &space_after_lines(), |_| {});
    assert!(differences.is_empty(), "{differences:#?}");
    let truncated = super::column_short::compare_as(
        crate::ranges::selected("columns").unwrap(),
        "column-space-after-lines",
        &space_after_lines(),
        |node| {
            let mut node = node.clone();
            node.children[0].set(P::Height(Size::Px(18)));
            node
        },
        |_| {},
    );
    assert_eq!(truncated.len(), 24);
}

fn break_in_control_contents() -> Vec<(String, Node)> {
    use crate::document::Element;
    use exact_layout::Display;
    let mut cases = Vec::new();
    for button in [false, true] {
        for display in [Display::Block, Display::Flex, Display::Grid] {
            for edge in [0, 1] {
                for height in [13, 76] {
                    let mut content = Node::default().with(P::Height(Size::Px(height)));
                    content.set(if edge == 0 {
                        P::BreakBefore(BreakBetween::Column)
                    } else {
                        P::BreakAfter(BreakBetween::Column)
                    });
                    let control = Node {
                        element: if button {
                            Element::Button
                        } else {
                            Element::Div
                        },
                        children: vec![content],
                        ..Node::default()
                            .with(P::Display(display))
                            .with(P::Width(Size::Px(55)))
                    };
                    let root = Node {
                        children: vec![
                            Node::default().with(P::Height(Size::Px(9))),
                            control,
                            Node::default().with(P::Height(Size::Px(12))),
                        ],
                        ..Node::default()
                            .with(P::Width(Size::Px(300)))
                            .with(P::Height(Size::Px(50)))
                            .with(P::ColumnFill(ColumnFill::Auto))
                            .with(P::ColumnCount(ColumnCount(3.try_into().unwrap())))
                    };
                    cases.push((
                        format!("button {button} display {display:?} edge {edge} height {height}"),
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
fn browser_break_in_control_contents() {
    super::inline::browser_matches_capture_for(
        crate::ranges::selected("columns").unwrap(),
        "break-in-control-contents",
        &break_in_control_contents(),
    );
}
#[test]
fn break_in_control_contents_matches() {
    let failures = super::column_short::differing(
        "break-in-control-contents",
        &break_in_control_contents(),
        |_| {},
    );
    assert!(failures.is_empty(), "{failures:#?}");
    let changed = super::column_short::compare_as(
        crate::ranges::selected("columns").unwrap(),
        "break-in-control-contents",
        &break_in_control_contents(),
        |root| {
            let mut root = root.clone();
            let child = &mut root.children[1];
            if child.element == crate::document::Element::Button {
                let start = child.children[0].get(crate::property::Kind::BreakBefore);
                let forced = if start.is_some() {
                    P::BreakBefore(BreakBetween::Column)
                } else {
                    P::BreakAfter(BreakBetween::Column)
                };
                child.set(forced);
            }
            root
        },
        |_| {},
    );
    assert_eq!(changed.len(), 6, "{changed:?}");
    eprintln!("{} propagated button breaks differed", changed.len());
}

fn empty_block_edges() -> Vec<(String, Node)> {
    use crate::property::Border;
    let mut cases = Vec::new();
    for count in [2, 3, 4] {
        for (top, bottom) in [(0, 0), (2, 0), (0, 11), (7, 9)] {
            for border in [false, true] {
                let child = if border {
                    Node::default()
                        .with(P::BorderTop(Border(top)))
                        .with(P::BorderBottom(Border(bottom)))
                } else {
                    Node::default()
                        .with(P::PaddingTop(Extent::Px(top)))
                        .with(P::PaddingBottom(Extent::Px(bottom)))
                };
                let mut root = Node::default()
                    .with(P::Width(Size::Px(250)))
                    .with(P::ColumnCount(ColumnCount(count.try_into().unwrap())));
                root.children.push(child);
                cases.push((
                    format!("{count} columns top {top} bottom {bottom} border {border}"),
                    root,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_empty_block_edges() {
    super::inline::browser_matches_capture_for(
        crate::ranges::selected("columns").unwrap(),
        "empty-block-edges",
        &empty_block_edges(),
    );
}

#[test]
fn empty_block_edges_match() {
    let differences =
        super::column_short::differing("empty-block-edges", &empty_block_edges(), |_| {});
    assert!(differences.is_empty(), "{differences:#?}");
    // Replace both edges with the same amount of breakable content.
    let divided = super::column_short::compare_as(
        crate::ranges::selected("columns").unwrap(),
        "empty-block-edges",
        &empty_block_edges(),
        |node| {
            let mut root = node.clone();
            let child = &mut root.children[0];
            let height = child
                .properties
                .iter()
                .map(|p| match p {
                    P::PaddingTop(Extent::Px(h)) | P::PaddingBottom(Extent::Px(h)) => *h,
                    P::BorderTop(b) | P::BorderBottom(b) => b.0,
                    _ => 0,
                })
                .sum();
            child.properties.clear();
            child.set(P::Height(Size::Px(height)));
            root
        },
        |_| {},
    );
    assert_eq!(divided.len(), 18);
    assert!(divided
        .iter()
        .all(|d| d.contains("node: 0, edge: \"height\"")));
}
