use super::inline::browser_matches_capture_for;
use crate::{
    captures::{data_path, document_digest, parse_frames},
    document::Node,
    engine::{read_for, Reading},
    geometry::compare_all,
    property::{
        BreakBetween, BreakInside, ColumnCount, ColumnFill, Extent, Length, Property as P, Size,
    },
    ranges::{selected, Corpus},
};
use exact_layout::{Direction, Overflow};
use std::num::{NonZeroU16, NonZeroU8};

fn corpus() -> Corpus {
    selected("columns").unwrap()
}

fn count(n: u8) -> ColumnCount {
    ColumnCount(NonZeroU8::new(n).unwrap())
}

fn leaf(height: u16, monolithic: bool) -> Node {
    let mut node = Node::default().with(P::Height(Size::Px(height)));
    if monolithic {
        node.set(P::Overflow(Overflow::Hidden));
    }
    node
}

pub(super) fn sizing() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for width in [13, 203 * 64 + 17, 593 * 64 + 61] {
            for (count, ideal) in [
                (Some(2), None),
                (Some(8), None),
                (None, Some(47)),
                (Some(7), Some(337)),
            ] {
                for gap in [None, Some(Extent::Px(0)), Some(Extent::Percent(23))] {
                    let mut node = Node::default()
                        .with(P::Direction(direction))
                        .with(P::Width(Size::Units(width)))
                        .with(P::Height(Size::Px(83)))
                        .with(P::ColumnFill(ColumnFill::Auto));
                    if let Some(n) = count {
                        node.set(P::ColumnCount(self::count(n)));
                    }
                    if let Some(w) = ideal {
                        node.set(P::ColumnWidth(NonZeroU16::new(w).unwrap()));
                    }
                    if let Some(gap) = gap {
                        node.set(P::ColumnGap(gap));
                    }
                    node.children = (0..6).map(|_| leaf(81, true)).collect();
                    rows.push((
                        format!("{direction:?} {width} {count:?} {ideal:?} {gap:?}"),
                        node,
                    ));
                }
            }
        }
    }
    rows
}

pub(super) fn balancing() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for n in [2, 3, 7] {
            for height in [1, 7, 21, 86, 207] {
                let mut node = Node::default()
                    .with(P::Direction(direction))
                    .with(P::Width(Size::Units(319 * 64 + 27)))
                    .with(P::ColumnCount(count(n)))
                    .with(P::ColumnGap(Extent::Units(79)));
                node.children = [height, 2, 4, 17].map(|h| leaf(h, false)).into();
                rows.push((format!("{direction:?} {n} {height}"), node));
            }
        }
    }
    rows
}

pub(super) fn boundaries() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for height in [5, 29, 205] {
            for forced in [None, Some(true), Some(false)] {
                let mut children = [
                    leaf(23, true),
                    leaf(43, true).with(P::MarginTop(Length::Px(7))),
                    leaf(7, true),
                ];
                match forced {
                    Some(true) => children[1].set(P::BreakBefore(BreakBetween::Column)),
                    Some(false) => children[0].set(P::BreakAfter(BreakBetween::Column)),
                    None => (),
                }
                let node = Node {
                    children: children.into(),
                    ..Node::default()
                        .with(P::Direction(direction))
                        .with(P::Width(Size::Px(317)))
                        .with(P::Height(Size::Px(height)))
                        .with(P::ColumnCount(count(2)))
                        .with(P::ColumnFill(ColumnFill::Auto))
                };
                rows.push((format!("{direction:?} {height} {forced:?}"), node));
            }
        }
    }
    rows
}

fn auto_size() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for cap in [None, Some(30), Some(115), Some(288)] {
            for n in [2, 6] {
                let mut node = Node {
                    children: [18, 83, 119].map(|h| leaf(h, false)).into(),
                    ..Node::default()
                        .with(P::Direction(direction))
                        .with(P::Width(Size::Px(621)))
                        .with(P::ColumnCount(count(n)))
                        .with(P::ColumnFill(ColumnFill::Auto))
                };
                if let Some(cap) = cap {
                    node.set(P::MaxHeight(crate::property::Maximum::Length(Extent::Px(
                        cap,
                    ))));
                }
                rows.push((format!("{direction:?} {cap:?} {n}"), node));
            }
        }
    }
    rows
}

fn avoid_inside() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (height, item) in [(53, 39), (83, 82), (201, 170), (104, 111)] {
            for avoidance in [BreakInside::Avoid, BreakInside::AvoidColumn] {
                let node = Node {
                    children: vec![
                        leaf(21, false),
                        leaf(item, false).with(P::BreakInside(avoidance)),
                        leaf(11, false),
                    ],
                    ..Node::default()
                        .with(P::Direction(direction))
                        .with(P::Width(Size::Px(601)))
                        .with(P::Height(Size::Px(height)))
                        .with(P::ColumnCount(count(6)))
                        .with(P::ColumnFill(ColumnFill::Auto))
                };
                rows.push((format!("{direction:?} {height} {item} {avoidance:?}"), node));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_columns_controls_match_their_captures() {
    for (family, cases) in [
        ("column-sizing", sizing()),
        ("column-balance", balancing()),
        ("column-boundaries", boundaries()),
        ("column-auto-size", auto_size()),
        ("column-avoid-inside", avoid_inside()),
    ] {
        browser_matches_capture_for(corpus(), family, &cases);
    }
}

#[test]
fn columns_match_the_browser_captures() {
    let mut differences = Vec::new();
    for (family, cases) in [
        ("column-sizing", sizing()),
        ("column-balance", balancing()),
        ("column-boundaries", boundaries()),
        ("column-auto-size", auto_size()),
        ("column-avoid-inside", avoid_inside()),
        ("column-nested", super::column_nested::nested()),
        ("column-lines", super::column_nested::lines()),
        ("column-placed", super::column_nested::placed()),
        ("column-spanners", super::column_nested::spanners()),
        ("column-balanced", super::column_nested::balanced()),
        ("column-composed", super::column_nested::composed()),
        (
            "column-side-by-side",
            super::column_nested::rows_side_by_side(),
        ),
    ] {
        let path = data_path(&format!("controls-{family}.tsv"));
        let stored = std::fs::read_to_string(path).unwrap();
        assert_eq!(stored.lines().count(), cases.len());
        let count = differences.len();
        for ((name, node), row) in cases.iter().zip(stored.lines()) {
            let mut fields = row.split('\t');
            assert_eq!(fields.next(), Some(name.as_str()));
            assert_eq!(
                fields.next(),
                Some(document_digest(corpus(), node).as_str())
            );
            let expected = parse_frames(0, fields).unwrap();
            match read_for(corpus(), node).unwrap() {
                Reading::Frames(actual) => {
                    let result = compare_all(&expected, &actual);
                    if result.difference.is_some() || result.unpublished != 0 {
                        differences.push(format!("{family} {name}: {result:?}"));
                    }
                }
                other => differences.push(format!("{family} {name}: {other:?}")),
            }
        }
        println!(
            "{family}: {} of {} differ",
            differences.len() - count,
            cases.len()
        );
    }
    // Content the cutter cannot divide yet is refused by name: a float, a
    // nested multi-column container and side-by-side flex or grid items
    // across a column end, and a nested container in a balanced row. The
    // pinned browser fragments them, the items of a row in parallel.
    let float = "a float across a column boundary";
    let nested = "a nested multi-column container across a column boundary";
    let balanced = "a nested multi-column container in a balanced row";
    let rows = "side-by-side flex or grid items across a column boundary";
    let awaited: [(&str, &str); 13] = [
        ("column-placed Ltr float 0 90", float),
        ("column-placed Rtl float 0 90", float),
        ("column-composed nested-short None", balanced),
        ("column-composed nested-tall None", balanced),
        ("column-composed nested-tall Some(70)", nested),
        ("column-side-by-side Ltr flex 20 false", rows),
        ("column-side-by-side Ltr flex 45 false", rows),
        ("column-side-by-side Ltr flex 20 true", rows),
        ("column-side-by-side Ltr grid 20 true", rows),
        ("column-side-by-side Rtl flex 20 false", rows),
        ("column-side-by-side Rtl flex 45 false", rows),
        ("column-side-by-side Rtl flex 20 true", rows),
        ("column-side-by-side Rtl grid 20 true", rows),
    ];
    let refusal = |name: &str, key: &str| {
        format!("{name}: Refused(\"UnsupportedFragmentation(\\\"{key}\\\")\")")
    };
    let unexpected: Vec<_> = differences
        .iter()
        .filter(|d| !awaited.iter().any(|(name, key)| **d == refusal(name, key)))
        .collect();
    let resolved: Vec<_> = awaited
        .iter()
        .filter(|(name, key)| !differences.contains(&refusal(name, key)))
        .collect();
    assert!(
        unexpected.is_empty() && resolved.is_empty(),
        "differences: {unexpected:#?}\nrows no longer refused by their key: {resolved:?}"
    );
}

#[test]
fn seeded_column_gap_is_refused_by_the_browser_capture() {
    let (name, mut node) = sizing()
        .into_iter()
        .find(|(name, _)| name == "Ltr 13009 Some(8) None Some(Percent(23))")
        .unwrap();
    let data = std::fs::read_to_string(data_path("controls-column-sizing.tsv")).unwrap();
    let mut fields = data
        .lines()
        .map(|row| row.split('\t'))
        .find_map(|mut fields| (fields.next() == Some(name.as_str())).then_some(fields))
        .unwrap();
    fields.next().unwrap();
    let expected = parse_frames(0, fields).unwrap();
    let Reading::Frames(actual) = read_for(corpus(), &node).unwrap() else {
        panic!("column capture must be admitted");
    };
    assert_eq!(compare_all(&expected, &actual).difference, None);
    node.set(P::ColumnGap(Extent::Px(0)));
    let Reading::Frames(actual) = read_for(corpus(), &node).unwrap() else {
        panic!("zero gap must be admitted");
    };
    assert_eq!(
        compare_all(&expected, &actual).difference.unwrap().edge,
        "width"
    );
}
