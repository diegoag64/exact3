//! A sequentially filled multi-column container with an automatic height
//! is as tall as its content, under a pixel as well (the pinned browser):
//! content from zero to a pixel and a half, in one and three columns, with
//! and without block padding, in both directions.
use super::inline::browser_matches_capture_for;
use crate::{
    captures::{data_path, document_digest, parse_frames},
    document::Node,
    engine::{read_for, Reading},
    geometry::{compare_all, Frames},
    property::{ColumnCount, ColumnFill, Extent, Property as P, Size},
    ranges::{selected, Corpus},
};
use exact_layout::Direction;
use std::num::NonZeroU8;

const FAMILY: &str = "column-short-content";

fn corpus() -> Corpus {
    selected("columns").unwrap()
}

fn cases() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for count in [1u8, 3] {
            for height in [0u16, 1, 16, 32, 63, 64, 96] {
                for padding in [0u16, 5] {
                    let content = Node::default().with(P::Height(Size::Units(height)));
                    let root = Node {
                        children: vec![content],
                        ..Node::default()
                            .with(P::Direction(direction))
                            .with(P::Width(Size::Px(100)))
                            .with(P::ColumnCount(ColumnCount(NonZeroU8::new(count).unwrap())))
                            .with(P::ColumnFill(ColumnFill::Auto))
                            .with(P::PaddingTop(Extent::Px(padding)))
                    };
                    rows.push((
                        format!(
                            "{direction:?} {count} columns {height}u content padding {padding}"
                        ),
                        root,
                    ));
                }
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_column_short_content_matches_its_capture() {
    browser_matches_capture_for(corpus(), FAMILY, &cases());
}

pub(super) fn differing(
    family: &str,
    cases: &[(String, Node)],
    seed: impl Fn(&mut Frames),
) -> Vec<String> {
    compare_as(corpus(), family, cases, |n| n.clone(), seed)
}

pub(super) fn compare_as(
    corpus: Corpus,
    family: &str,
    cases: &[(String, Node)],
    transform: impl Fn(&Node) -> Node,
    seed: impl Fn(&mut Frames),
) -> Vec<String> {
    let path = data_path(&format!("controls-{family}.tsv"));
    let stored = std::fs::read_to_string(path).unwrap();
    assert_eq!(stored.lines().count(), cases.len());
    let mut out = Vec::new();
    for ((name, node), row) in cases.iter().zip(stored.lines()) {
        let mut fields = row.split('\t');
        assert_eq!(fields.next(), Some(name.as_str()));
        assert_eq!(fields.next(), Some(document_digest(corpus, node).as_str()));
        let expected = parse_frames(0, fields).unwrap();
        match read_for(corpus, &transform(node)).unwrap() {
            Reading::Frames(mut actual) => {
                seed(&mut actual);
                let result = compare_all(&expected, &actual);
                if result.difference.is_some() || result.unpublished != 0 {
                    out.push(format!("{name}: {result:?}"));
                }
            }
            other => out.push(format!("{name}: {other:?}")),
        }
    }
    out
}

/// Seed: columns at least a pixel tall (the rule before this one) differ
/// on every control whose content is under a pixel.
#[test]
fn column_short_content_matches_the_browser() {
    let cases = cases();
    let differences = differing(FAMILY, &cases, |_| ());
    assert!(differences.is_empty(), "{differences:#?}");
    let floored = differing(FAMILY, &cases, |frames| {
        let content = frames[1].as_ref().unwrap().rect[3];
        let container = frames[0].as_mut().unwrap();
        container.rect[3] += (64 - content).max(0);
    });
    println!(
        "a pixel floor differs on {} of {}",
        floored.len(),
        cases.len()
    );
    assert_eq!(floored.len(), 40, "{floored:#?}");
}
