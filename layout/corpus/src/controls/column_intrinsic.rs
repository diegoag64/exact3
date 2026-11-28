//! A multi-column container's intrinsic inline sizes: a float sized to fit
//! in an 800 px body (its max-content size) and in a 1 px wrapper (its
//! min-content size), each column count and width with and without a gap,
//! and with inline padding and a border, in both directions. The probes also
//! cover spanning and replaced children, width bounds and forced breaks
//! across fixed and percentage gaps.
use super::inline::browser_matches_capture_for;
use crate::{
    captures::{data_path, document_digest, parse_frames},
    document::{Element, Node},
    engine::{read_for, Reading},
    geometry::{compare_all, Frames},
    property::{Border, ColumnCount, ColumnFill, ColumnSpan, Extent, Maximum, Property as P, Size},
    ranges::{selected, Corpus},
};
use exact_layout::{Direction, FloatSide};
use std::num::{NonZeroU16, NonZeroU8};

const FAMILY: &str = "column-intrinsic";

fn corpus() -> Corpus {
    selected("columns").unwrap()
}

fn cases() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for wrapper in [800u16, 1] {
            for (count, width) in [
                (Some(2), None),
                (Some(3), None),
                (None, Some(30)),
                (None, Some(100)),
                (Some(2), Some(30)),
                (Some(3), Some(100)),
            ] {
                for (gap, edges) in [(None, false), (Some(8), false), (Some(8), true)] {
                    let paragraph = Node {
                        text: "XX XXXX XXXXXX".into(),
                        ..Node::default()
                    };
                    let mut container = Node {
                        children: vec![paragraph],
                        ..Node::default()
                            .with(P::Float(FloatSide::InlineStart))
                            .with(P::Height(Size::Px(200)))
                            .with(P::ColumnFill(ColumnFill::Auto))
                    };
                    if let Some(n) = count {
                        container.set(P::ColumnCount(ColumnCount(NonZeroU8::new(n).unwrap())));
                    }
                    if let Some(w) = width {
                        container.set(P::ColumnWidth(NonZeroU16::new(w).unwrap()));
                    }
                    if let Some(gap) = gap {
                        container.set(P::ColumnGap(Extent::Px(gap)));
                    }
                    if edges {
                        container.set(P::PaddingLeft(Extent::Px(5)));
                        container.set(P::BorderLeft(Border(3)));
                    }
                    let root = Node {
                        children: vec![container],
                        ..Node::default()
                            .with(P::Direction(direction))
                            .with(P::Width(Size::Px(wrapper)))
                            .with(P::FontSize(10))
                            .with(P::LineHeight(10))
                    };
                    rows.push((
                        format!("{direction:?} in {wrapper}px {count:?} {width:?} gap {gap:?} edges {edges}"),
                        root,
                    ));
                }
            }
        }
    }
    let block = Node::default()
        .with(P::Width(Size::Px(40)))
        .with(P::Height(Size::Px(10)));
    let image = Node {
        element: Element::image(40, 10),
        ..Node::default().with(P::Display(exact_layout::Display::Block))
    };
    for (name, child, prop, width) in [
        (
            "spanning child",
            block
                .clone()
                .with(P::ColumnSpan(ColumnSpan::All))
                .with(P::Width(Size::Px(100))),
            P::ColumnGap(Extent::Px(0)),
            100,
        ),
        (
            "wide gap",
            block.clone(),
            P::ColumnGap(Extent::Px(120)),
            200,
        ),
        (
            "percentage gap",
            block.clone(),
            P::ColumnGap(Extent::Percent(25)),
            80,
        ),
        ("replaced child", image, P::ColumnGap(Extent::Px(0)), 80),
        (
            "container minimum",
            block.clone(),
            P::MinWidth(Size::Px(120)),
            120,
        ),
        (
            "container maximum",
            block,
            P::MaxWidth(Maximum::Length(Extent::Px(62))),
            62,
        ),
    ] {
        let mut container = Node {
            children: vec![child],
            ..Node::default()
                .with(P::Float(FloatSide::InlineStart))
                .with(P::ColumnCount(ColumnCount(NonZeroU8::new(2).unwrap())))
                .with(P::Height(Size::Px(200)))
                .with(P::ColumnFill(ColumnFill::Auto))
                .with(P::ColumnGap(Extent::Px(0)))
                .with(prop)
        };
        if name == "percentage gap" {
            let second = container.children[0]
                .clone()
                .with(P::BreakBefore(crate::property::BreakBetween::Column));
            container.children.push(second);
        }
        if name == "wide gap" {
            let mut narrow = container
                .clone()
                .with(P::MaxWidth(Maximum::Length(Extent::Px(60))));
            narrow.children.push(
                narrow.children[0]
                    .clone()
                    .with(P::BreakBefore(crate::property::BreakBetween::Column)),
            );
            rows.push((
                "gap wider than container, width 60".into(),
                Node {
                    children: vec![narrow],
                    ..Default::default()
                },
            ));
        }
        rows.push((
            format!("{name}, width {width}"),
            Node {
                children: vec![container],
                ..Node::default()
            },
        ));
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_column_intrinsic_matches_its_capture() {
    browser_matches_capture_for(corpus(), FAMILY, &cases());
}

fn differing(cases: &[(String, Node)], seed: impl Fn(&str, &mut Frames)) -> Vec<String> {
    let path = data_path(&format!("controls-{FAMILY}.tsv"));
    let stored = std::fs::read_to_string(path).unwrap();
    assert_eq!(stored.lines().count(), cases.len());
    let mut out = Vec::new();
    for ((name, node), row) in cases.iter().zip(stored.lines()) {
        let mut fields = row.split('\t');
        assert_eq!(fields.next(), Some(name.as_str()));
        assert_eq!(
            fields.next(),
            Some(document_digest(corpus(), node).as_str())
        );
        let expected = parse_frames(0, fields).unwrap();
        if let Some((_, width)) = name.split_once(", width ") {
            assert_eq!(
                expected[1].as_ref().unwrap().rect[2],
                width.parse::<i32>().unwrap() * 64,
                "{name}"
            );
        }
        match read_for(corpus(), node).unwrap() {
            Reading::Frames(mut actual) => {
                seed(name, &mut actual);
                let result = compare_all(&expected, &actual);
                if result.difference.is_some() || result.unpublished != 0 {
                    out.push(format!("{name}: {result:?}"));
                }
            }
            Reading::Refused(key)
                if name.starts_with("spanning child")
                    && key.contains("intrinsic size of a column spanner") =>
            {
                ()
            }
            other => out.push(format!("{name}: {other:?}")),
        }
    }
    out
}

/// Seed: a container sized as its one column (the content's own width and
/// the container's edges) differs on most controls.
#[test]
fn column_intrinsic_matches_the_browser() {
    let cases = cases();
    let differences = differing(&cases, |_, _| ());
    assert!(differences.is_empty(), "{differences:#?}");
    let one_column = differing(&cases, |name, frames| {
        let column = frames[2].as_ref().unwrap().rect[2];
        let edges = if name.ends_with("edges true") {
            8 * 64
        } else {
            0
        };
        frames[1].as_mut().unwrap().rect[2] = column + edges;
    });
    println!(
        "a one-column container differs on {} of {}",
        one_column.len(),
        cases.len()
    );
    assert!(one_column.len() * 2 > cases.len(), "{one_column:#?}");
}
