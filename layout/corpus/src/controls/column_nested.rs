//! Breaks inside a column's children: between nested siblings (class A),
//! between line boxes with `orphans` and `widows` (class B) and between a
//! box's content and its block-end edge (class C), with the decorations a
//! broken box keeps in each fragment.
use super::inline::browser_matches_capture_for;
use crate::{
    document::Node,
    property::{
        Border, BreakBetween, BreakInside, ColumnCount, ColumnFill, Extent, Property as P, Size,
    },
    ranges::{selected, Corpus},
};
use exact_layout::{Direction, WhiteSpace};
use std::num::NonZeroU8;

fn corpus() -> Corpus {
    selected("columns").unwrap()
}

fn count(n: u8) -> ColumnCount {
    ColumnCount(NonZeroU8::new(n).unwrap())
}

fn leaf(height: u16) -> Node {
    Node::default().with(P::Height(Size::Px(height)))
}

fn container(direction: Direction, width: u16, n: u8, height: Option<u16>) -> Node {
    let mut node = Node::default()
        .with(P::Direction(direction))
        .with(P::Width(Size::Px(width)))
        .with(P::ColumnCount(count(n)))
        .with(P::ColumnGap(Extent::Px(10)))
        .with(P::FontSize(10))
        .with(P::LineHeight(20));
    if let Some(height) = height {
        node.set(P::Height(Size::Px(height)));
        node.set(P::ColumnFill(ColumnFill::Auto));
    }
    node
}

fn decorated(node: Node, edges: u16) -> Node {
    if edges == 0 {
        return node;
    }
    node.with(P::PaddingTop(Extent::Px(edges)))
        .with(P::PaddingBottom(Extent::Px(edges + 1)))
        .with(P::BorderTop(Border(2)))
        .with(P::BorderBottom(Border(3)))
        .with(P::PaddingLeft(Extent::Px(5)))
}

/// Class A at depth one and two, with decorations sliced at the break, a
/// forced break and an avoided break inside the nested box.
pub(super) fn nested() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for height in [61, 97] {
            for edges in [0, 4] {
                for rule in [
                    "none",
                    "inside-avoid",
                    "before-avoid",
                    "after-column",
                    "deep",
                ] {
                    let mut inner = decorated(Node::default(), edges);
                    inner.children = vec![leaf(30), leaf(30), leaf(30), leaf(20)];
                    match rule {
                        "inside-avoid" => inner.set(P::BreakInside(BreakInside::Avoid)),
                        "before-avoid" => {
                            inner.children[1].set(P::BreakBefore(BreakBetween::Avoid))
                        }
                        "after-column" => {
                            inner.children[0].set(P::BreakAfter(BreakBetween::Column))
                        }
                        "deep" => {
                            let mut deeper = decorated(Node::default(), edges);
                            deeper.children = vec![leaf(26), leaf(26), leaf(26)];
                            inner.children[1] = deeper;
                        }
                        _ => (),
                    }
                    let mut node = container(direction, 403, 3, Some(height));
                    node.children = vec![leaf(25), inner, leaf(15)];
                    rows.push((format!("{direction:?} {height} {edges} {rule}"), node));
                }
            }
        }
    }
    rows
}

fn paragraph(lines: usize) -> Node {
    Node {
        text: vec!["xx"; lines].join("\n"),
        ..Node::default().with(P::WhiteSpace(WhiteSpace::PreWrap))
    }
}

/// Class B: seven lines of 20 px after a 15 px block, with the orphans and
/// widows each fragment keeps, at four column heights.
pub(super) fn lines() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for height in [50, 71, 110, 160] {
            for (orphans, widows) in [(1, 1), (2, 2), (3, 4), (5, 1), (1, 6)] {
                let mut node = container(direction, 307, 3, Some(height));
                let text = paragraph(7)
                    .with(P::Orphans(count(orphans)))
                    .with(P::Widows(count(widows)));
                node.children = vec![leaf(15), text, leaf(10)];
                rows.push((format!("{direction:?} {height} {orphans} {widows}"), node));
            }
        }
    }
    rows
}

/// Positioned boxes and floats among a column's children: an absolute box
/// whose containing block is the relative multi-column container, short
/// and taller than a column, and a float short and taller than a column.
pub(super) fn placed() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (kind, top, height) in [
            ("absolute", 10, 20),
            ("absolute", 70, 20),
            ("absolute", 130, 20),
            ("absolute", 40, 90),
            ("float", 0, 20),
            ("float", 0, 90),
        ] {
            let mut node = container(direction, 403, 3, Some(61))
                .with(P::Position(exact_layout::Position::Relative));
            let mut placed = leaf(height).with(P::Width(Size::Px(30)));
            if kind == "absolute" {
                placed.set(P::Position(exact_layout::Position::Absolute));
                placed.set(P::Top(crate::property::Length::Px(top)));
                placed.set(P::Left(crate::property::Length::Px(20)));
            } else {
                placed.set(P::Float(exact_layout::FloatSide::InlineStart));
            }
            node.children = vec![leaf(25), placed, leaf(50), leaf(30)];
            rows.push((format!("{direction:?} {kind} {top} {height}"), node));
        }
    }
    rows
}

/// A `column-span: all` child splits the columns into a set before it,
/// its own full-width box, and a set after it; under a definite or an
/// automatic height, with either fill, at two places in the flow.
pub(super) fn spanners() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (height, fill) in [
            (None, ColumnFill::Balance),
            (Some(150), ColumnFill::Auto),
            (Some(150), ColumnFill::Balance),
            (Some(40), ColumnFill::Auto),
        ] {
            for at in [1, 3] {
                let mut node = container(direction, 403, 3, None).with(P::ColumnFill(fill));
                if let Some(height) = height {
                    node.set(P::Height(Size::Px(height)));
                }
                node.children = vec![leaf(40), leaf(50), leaf(30), leaf(60)];
                let spanner = leaf(20)
                    .with(P::ColumnSpan(crate::property::ColumnSpan::All))
                    .with(P::MarginTop(crate::property::Length::Px(7)));
                node.children.insert(at, spanner);
                rows.push((format!("{direction:?} {height:?} {fill:?} {at}"), node));
            }
        }
    }
    rows
}

/// Balancing content that can break: lines, divisible blocks, an
/// unbreakable group (`break-inside: avoid`), a monolithic box and a forced
/// break, at two, three and four columns.
pub(super) fn balanced() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for n in [2, 3, 4] {
        for content in ["lines", "avoid", "monolith", "forced", "mixed"] {
            let mut node = container(Direction::Ltr, 403, n, None);
            node.children = match content {
                "lines" => vec![paragraph(9), leaf(13)],
                "avoid" => vec![
                    leaf(31),
                    paragraph(3).with(P::BreakInside(BreakInside::Avoid)),
                    leaf(47),
                ],
                "monolith" => vec![
                    leaf(20),
                    leaf(70).with(P::Overflow(exact_layout::Overflow::Hidden)),
                    paragraph(4),
                ],
                "forced" => vec![
                    paragraph(5),
                    leaf(30).with(P::BreakBefore(BreakBetween::Column)),
                    leaf(25),
                ],
                _ => {
                    let mut group = Node::default().with(P::BreakInside(BreakInside::Avoid));
                    group.children = vec![leaf(15), paragraph(2)];
                    vec![paragraph(3), group, leaf(33), paragraph(4)]
                }
            };
            rows.push((format!("{n} {content}"), node));
        }
    }
    rows
}

/// A multi-column container that is a scroll container, a flex item or a
/// grid item, and one nested in another's column, short and taller than
/// the outer column.
pub(super) fn composed() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for height in [None, Some(70)] {
        for kind in [
            "scroller",
            "flex-item",
            "grid-item",
            "nested-short",
            "nested-tall",
        ] {
            let mut columns = container(Direction::Ltr, 403, 3, height);
            columns.children = vec![leaf(30), paragraph(4), leaf(40)];
            let node = match kind {
                "scroller" => columns.with(P::Overflow(exact_layout::Overflow::Auto)),
                "flex-item" => Node {
                    children: vec![columns],
                    ..Node::default().with(P::Display(exact_layout::Display::Flex))
                },
                "grid-item" => Node {
                    children: vec![columns],
                    ..Node::default()
                        .with(P::Display(exact_layout::Display::Grid))
                        .with(P::GridColumns(crate::property::Template::Tracks(vec![
                            crate::property::Track::fixed(490),
                        ])))
                },
                _ => {
                    let tall = if kind == "nested-tall" { 120 } else { 40 };
                    let mut inner = container(Direction::Ltr, 180, 2, Some(tall));
                    inner.children = vec![leaf(30), leaf(30), leaf(25)];
                    let mut outer = container(Direction::Ltr, 403, 2, height);
                    outer.children = vec![leaf(20), inner, leaf(20)];
                    outer
                }
            };
            rows.push((format!("{kind} {height:?}"), node));
        }
    }
    rows
}

/// A flex row or a two-track grid whose items stand side by side across a
/// column end: sized empty items divide there, an item with lines keeps
/// the container whole.
pub(super) fn rows_side_by_side() -> Vec<(String, Node)> {
    let mut rows = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for display in [exact_layout::Display::Flex, exact_layout::Display::Grid] {
            for (first, second, text) in [(20, 50, false), (45, 75, false), (20, 50, true)] {
                let mut row = Node::default().with(P::Display(display));
                if display == exact_layout::Display::Grid {
                    row.set(P::GridColumns(crate::property::Template::Tracks(vec![
                        crate::property::Track::fixed(60),
                        crate::property::Track::fixed(60),
                    ])));
                }
                let second = if text { paragraph(3) } else { leaf(second) };
                row.children = vec![leaf(first), second];
                let mut node = container(direction, 403, 3, Some(40));
                node.children = vec![leaf(15), row, leaf(10)];
                let kind = if display == exact_layout::Display::Flex {
                    "flex"
                } else {
                    "grid"
                };
                rows.push((format!("{direction:?} {kind} {first} {text}"), node));
            }
        }
    }
    rows
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_column_nested_controls_match_their_captures() {
    for (family, cases) in [
        ("column-nested", nested()),
        ("column-lines", lines()),
        ("column-placed", placed()),
        ("column-spanners", spanners()),
        ("column-balanced", balanced()),
        ("column-composed", composed()),
        ("column-side-by-side", rows_side_by_side()),
    ] {
        browser_matches_capture_for(corpus(), family, &cases);
    }
}

/// Seeds: each rule the families capture, removed from one document, is
/// refused by that document's browser capture, while the document as
/// captured agrees.
#[test]
fn seeded_break_rules_are_refused_by_the_browser_captures() {
    use crate::{
        captures::{data_path, parse_frames},
        engine::{read_for, Reading},
        geometry::compare_all,
    };
    let compare = |family: &str, name: &str, node: &Node| {
        let data = std::fs::read_to_string(data_path(&format!("controls-{family}.tsv"))).unwrap();
        let mut fields = data
            .lines()
            .map(|row| row.split('\t'))
            .find_map(|mut f| (f.next() == Some(name)).then_some(f))
            .unwrap();
        fields.next().unwrap();
        let expected = parse_frames(0, fields).unwrap();
        let Reading::Frames(actual) = read_for(corpus(), node).unwrap() else {
            panic!("{name}: no frames");
        };
        compare_all(&expected, &actual).difference
    };
    let find = |rows: Vec<(String, Node)>, name: &str| {
        rows.into_iter().find(|(n, _)| n == name).unwrap().1
    };
    let seeds: [(&str, &str, fn(&mut Node)); 5] = [
        ("column-lines", "Ltr 71 3 4", |n| {
            n.children[1].set(P::Orphans(count(1)))
        }),
        ("column-lines", "Ltr 71 1 6", |n| {
            n.children[1].set(P::Widows(count(1)))
        }),
        ("column-nested", "Ltr 61 4 none", |n| {
            n.children[1].set(P::PaddingTop(Extent::Px(0)))
        }),
        ("column-nested", "Ltr 61 0 after-column", |n| {
            n.children[1].children[0].set(P::BreakAfter(BreakBetween::Auto))
        }),
        ("column-nested", "Ltr 97 0 inside-avoid", |n| {
            n.children[1].set(P::BreakInside(BreakInside::Auto))
        }),
    ];
    for (family, name, seed) in seeds {
        let rows = if family == "column-lines" {
            lines()
        } else {
            nested()
        };
        let mut node = find(rows, name);
        assert_eq!(compare(family, name, &node), None, "{name}");
        seed(&mut node);
        let refused = compare(family, name, &node);
        assert!(
            refused.is_some(),
            "{family} {name}: the seed was not refused"
        );
        println!("{family} {name}: {refused:?}");
    }
}

fn later_static() -> Vec<(String, Node)> {
    use exact_layout::Position;
    let mut cases = Vec::new();
    for dir in [Direction::Ltr, Direction::Rtl] {
        for prior in [39, 40, 41, 83] {
            for nested in [false, true] {
                let mut positioned = leaf(12)
                    .with(P::Width(Size::Px(20)))
                    .with(P::Position(Position::Absolute));
                positioned.children.push(leaf(5));
                let mut root =
                    container(dir, 300, 3, Some(40)).with(P::Position(Position::Relative));
                let mut flow = vec![leaf(prior), positioned, leaf(51)];
                if nested {
                    flow = vec![Node {
                        children: flow,
                        ..Node::default()
                    }];
                }
                root.children = flow;
                cases.push((format!("{dir:?} prior {prior} nested {nested}"), root));
            }
        }
    }
    for dir in [Direction::Ltr, Direction::Rtl] {
        for margin in [0, 20, 53] {
            let mut positioned = leaf(12)
                .with(P::Width(Size::Px(20)))
                .with(P::Position(Position::Absolute));
            positioned.children.push(leaf(5));
            let mut before = leaf(30);
            let mut wrapper = Node::default();
            if margin == 0 {
                before.set(P::BreakAfter(BreakBetween::Column));
            } else {
                wrapper.set(P::MarginTop(crate::property::Length::Px(margin)));
            }
            wrapper.children = vec![positioned, leaf(20)];
            let mut root = container(dir, 300, 3, Some(40)).with(P::Position(Position::Relative));
            root.children = vec![before, wrapper, leaf(51)];
            cases.push((format!("{dir:?} break margin {margin}"), root));
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_later_column_static() {
    browser_matches_capture_for(corpus(), "column-later-static", &later_static());
}

#[test]
fn later_column_static() {
    let cases = later_static();
    let compare = |seed: fn(&mut crate::geometry::Frames)| {
        super::column_short::differing("column-later-static", &cases, seed)
    };
    assert_eq!(compare(|_| {}), Vec::<String>::new());
    // Seed the unbroken position: the preceding box starts in the first
    // track, and its block size is the hypothetical top before any cuts.
    let unbroken = compare(|frames| {
        let i = frames.len() - 3;
        let flow = frames[i - 1].as_ref().unwrap();
        let prior_height = flow.scroll[1] * 64;
        frames[i].as_mut().unwrap().rect[1] = prior_height;
    });
    assert_eq!(unbroken.len(), 14, "{unbroken:?}");
}

fn nested_balance() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for dir in [Direction::Ltr, Direction::Rtl] {
        for before in [13, 43] {
            for children in [0, 3] {
                let mut inner = container(dir, 100, 2, None);
                inner.children = (0..children).map(|_| leaf(31)).collect();
                let mut outer = container(dir, 250, 2, None);
                outer.children = vec![leaf(before), inner, leaf(48)];
                cases.push((
                    format!("{dir:?} before {before} children {children}"),
                    outer,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_inner_column_balance() {
    browser_matches_capture_for(corpus(), "inner-column-balance", &nested_balance());
}

#[test]
fn inner_column_balance() {
    let differences =
        super::column_short::differing("inner-column-balance", &nested_balance(), |_| {});
    for (name, _) in nested_balance() {
        let refusal = format!("{name}: Refused(\"UnsupportedFragmentation(\\\"a nested multi-column container in a balanced row\\\")\")");
        assert_eq!(
            differences.contains(&refusal),
            name.ends_with("children 3"),
            "{differences:#?}"
        );
    }
    assert_eq!(differences.len(), 4, "{differences:#?}");
}

fn positioned_contents() -> Vec<(String, Node)> {
    use crate::property::{Length, Template, Track};
    use exact_layout::{Display, Position};
    let mut cases = Vec::new();
    for dir in [Direction::Ltr, Direction::Rtl] {
        for display in [Display::Block, Display::Flex, Display::Grid] {
            for (top, second) in [(5, 15), (35, 15), (47, 15), (5, 55)] {
                let mut positioned = leaf(15)
                    .with(P::Position(Position::Absolute))
                    .with(P::Top(Length::Px(top)))
                    .with(P::Left(Length::Px(3)))
                    .with(P::Width(Size::Px(12)));
                positioned.children.push(leaf(10));
                let mut relative = leaf(80)
                    .with(P::Position(Position::Relative))
                    .with(P::Display(display));
                if display == Display::Grid {
                    relative.set(P::GridColumns(Template::Tracks(vec![Track::fixed(20); 2])));
                }
                relative.children = vec![
                    leaf(60).with(P::Width(Size::Px(20))),
                    leaf(second).with(P::Width(Size::Px(20))),
                    positioned,
                ];
                let mut root = container(dir, 260, 3, Some(40));
                root.children.push(relative);
                cases.push((
                    format!("{dir:?} {display:?} top {top} second {second}"),
                    root,
                ));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_fragmented_positioned_contents() {
    browser_matches_capture_for(
        corpus(),
        "column-positioned-contents",
        &positioned_contents(),
    );
}

#[test]
fn fragmented_positioned_contents() {
    let cases = positioned_contents();
    let differences = super::column_short::differing("column-positioned-contents", &cases, |_| {});
    let mut expected = Vec::new();
    for (name, _) in &cases {
        let key = if name.contains("Block") && name.ends_with("second 55") {
            "positioned subtree in fragmented flow"
        } else {
            continue;
        };
        expected.push(format!(
            r#"{name}: Refused("UnsupportedFragmentation(\"{key}\")")"#
        ));
    }
    assert_eq!(differences, expected);
    let unset = super::column_short::compare_as(
        corpus(),
        "column-positioned-contents",
        &cases,
        |root| {
            let mut root = root.clone();
            root.children[0].children[2].set(P::Top(crate::property::Length::Px(0)));
            root
        },
        |_| {},
    );
    assert_eq!(unset.len(), cases.len());
}

fn balanced_static_anchors() -> Vec<(String, Node)> {
    use crate::property::Length;
    use exact_layout::{Overflow, Position};
    let mut cases = Vec::new();
    for dir in [Direction::Ltr, Direction::Rtl] {
        for before in [0, 30, 61] {
            for clipped in [false, true] {
                for definite in [false, true] {
                    let mut child = Node::default().with(P::Position(Position::Absolute));
                    if definite {
                        child.set(P::Width(Size::Px(14)));
                        child.set(P::Height(Size::Px(11)));
                    }
                    let mut anchor = Node {
                        children: vec![child],
                        ..Node::default()
                    }
                    .with(P::MarginTop(Length::Px(33)));
                    if clipped {
                        anchor.set(P::Overflow(Overflow::Hidden));
                    }
                    let root = Node {
                        children: vec![leaf(before), anchor, leaf(19)],
                        ..container(dir, 230, 2, None)
                    }
                    .with(P::Position(Position::Relative));
                    cases.push((
                        format!("{dir:?} before {before} clipped {clipped} definite {definite}"),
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
fn browser_balanced_static_anchors() {
    browser_matches_capture_for(
        corpus(),
        "balanced-static-anchor",
        &balanced_static_anchors(),
    );
}

#[test]
fn balanced_static_anchor_matches() {
    let differences = super::column_short::differing(
        "balanced-static-anchor",
        &balanced_static_anchors(),
        |_| {},
    );
    assert!(differences.is_empty(), "{differences:#?}");
    let seed = super::column_short::differing(
        "balanced-static-anchor",
        &balanced_static_anchors(),
        |frames| {
            let p = frames[3].as_mut().unwrap();
            p.rect[0] = 0;
            p.rect[1] = 0;
        },
    );
    assert!(
        !seed.is_empty(),
        "untranslated or unresolved rectangles must differ"
    );
}

fn nested_track_sizes() -> Vec<(String, Node)> {
    use crate::property::Length;
    use exact_layout::Overflow;
    let mut cases = Vec::new();
    for before in [0, 31] {
        for margin in [0, 53] {
            for padding in [0, 6] {
                for scroller in [false, true] {
                    let mut inner = container(Direction::Ltr, 120, 2, None)
                        .with(P::Width(Size::Percent(75)))
                        .with(P::MarginTop(Length::Percent(margin)))
                        .with(P::PaddingTop(Extent::Px(padding)));
                    if scroller {
                        inner.set(P::Overflow(Overflow::Hidden));
                        inner
                            .children
                            .push(leaf(19).with(P::MarginTop(Length::Px(7))));
                    }
                    let outer = Node {
                        children: vec![leaf(before), inner, leaf(37)],
                        ..container(Direction::Ltr, 280, 3, None)
                    };
                    cases.push((
                        format!(
                            "prior {before} margin {margin} padding {padding} scroller {scroller}"
                        ),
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
fn browser_nested_track_sizes() {
    browser_matches_capture_for(corpus(), "nested-track-sizes", &nested_track_sizes());
}
#[test]
fn nested_track_sizes_match() {
    let differences =
        super::column_short::differing("nested-track-sizes", &nested_track_sizes(), |_| {});
    assert!(differences.is_empty(), "{differences:#?}");
    let seed =
        super::column_short::differing("nested-track-sizes", &nested_track_sizes(), |frames| {
            let p = frames[2].as_mut().unwrap();
            p.rect[2] = 280 * 64;
        });
    assert!(
        !seed.is_empty(),
        "untranslated or unresolved rectangles must differ"
    );
}

fn inner_sequential_extent() -> Vec<(String, Node)> {
    use exact_layout::Overflow;
    let mut cases = Vec::new();
    for height in [None, Some(70)] {
        for outer_fill in [ColumnFill::Auto, ColumnFill::Balance] {
            for inner_fill in [ColumnFill::Auto, ColumnFill::Balance] {
                for surrounding in [
                    None,
                    Some((0, 0)),
                    Some((0, 55)),
                    Some((17, 0)),
                    Some((17, 55)),
                ] {
                    for (padding, clipped) in
                        [(0, false), (6, false), (6, true), (0, true), (9, false)]
                    {
                        let mut inner = container(Direction::Ltr, 90, 2, None)
                            .with(P::ColumnFill(inner_fill))
                            .with(P::PaddingTop(Extent::Px(padding)));
                        if padding == 9 {
                            inner.set(P::PaddingBottom(Extent::Px(4)));
                            inner.set(P::BorderTop(Border(2)));
                            inner.set(P::BorderBottom(Border(3)));
                        }
                        if clipped {
                            inner.set(P::Overflow(Overflow::Hidden));
                        }
                        let mut root = container(Direction::Ltr, 240, 2, height)
                            .with(P::ColumnFill(outer_fill));
                        if let Some((prior, after)) = surrounding {
                            root.children = vec![leaf(prior), inner, leaf(after)];
                        } else {
                            root.children = vec![inner];
                        }
                        cases.push((format!("{height:?} outer {outer_fill:?} inner {inner_fill:?} surrounding {surrounding:?} padding {padding} clipped {clipped}"),root));
                    }
                }
            }
        }
    }
    cases
}
#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_inner_sequential_extent() {
    browser_matches_capture_for(
        corpus(),
        "inner-sequential-extent",
        &inner_sequential_extent(),
    );
}
#[test]
fn inner_sequential_extent_matches() {
    let cases = inner_sequential_extent();
    let compare = |seed: fn(&mut crate::geometry::Frames)| {
        super::column_short::differing("inner-sequential-extent", &cases, seed)
    };
    let refused = compare(|_| {});
    assert_eq!(refused.len(), 9, "{refused:#?}");
    assert!(refused.iter().all(|r| r.ends_with(r#": Refused("UnsupportedFragmentation(\"an inner column track ending in its block-end border\")")"#)), "{refused:#?}");
    let truncated = compare(|frames| {
        let inner = if frames.len() == 2 { 1 } else { 2 };
        let frame = frames[inner].as_mut().unwrap();
        frame.scroll[1] = frame.rect[3] / 64;
    });
    assert!(truncated.len() > refused.len(), "{truncated:#?}");
}

fn parallel_positioned_percent() -> Vec<(String, Node)> {
    use crate::property::{Length, Template, Track};
    use exact_layout::{Display, Position};
    let mut cases = Vec::new();
    for display in [Display::Flex, Display::Grid] {
        for parent_height in [None, Some(80)] {
            for top in [6, 35, 53] {
                for height in [25, 60] {
                    let mut row = Node::default()
                        .with(P::Position(Position::Relative))
                        .with(P::Display(display));
                    if let Some(h) = parent_height {
                        row.set(P::Height(Size::Px(h)));
                    }
                    if display == Display::Grid {
                        row.set(P::GridColumns(Template::Tracks(vec![Track::fixed(22); 2])));
                    }
                    row.children = vec![
                        leaf(76).with(P::Width(Size::Px(22))),
                        leaf(54).with(P::Width(Size::Px(22))),
                        Node::default()
                            .with(P::Position(Position::Absolute))
                            .with(P::Top(Length::Px(top)))
                            .with(P::Left(Length::Px(4)))
                            .with(P::Width(Size::Px(12)))
                            .with(P::Height(Size::Percent(height))),
                    ];
                    let outer = Node {
                        children: vec![row],
                        ..container(Direction::Ltr, 250, 3, Some(40))
                    };
                    cases.push((
                        format!("{display:?} parent {parent_height:?} top {top} height {height}%"),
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
fn browser_parallel_positioned_percent() {
    browser_matches_capture_for(
        corpus(),
        "parallel-positioned-percent",
        &parallel_positioned_percent(),
    );
}
#[test]
fn parallel_positioned_percent_matches() {
    let differences = super::column_short::differing(
        "parallel-positioned-percent",
        &parallel_positioned_percent(),
        |_| {},
    );
    assert!(differences.is_empty(), "{differences:#?}");
    let seeded = super::column_short::compare_as(
        corpus(),
        "parallel-positioned-percent",
        &parallel_positioned_percent(),
        |n| {
            let mut n = n.clone();
            n.children[0].children[2].set(P::Height(Size::Px(0)));
            n
        },
        |_| {},
    );
    assert_eq!(seeded.len(), 24);
}
