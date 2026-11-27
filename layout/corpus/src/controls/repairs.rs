//! Controls on the boundaries of the inline repairs: each case is an input a
//! reading of the layout and text crates named, measured by the pinned
//! browser. One family, one case list; the replay names every case that
//! differs.
use super::inline::{browser_matches_capture, compare, span};
use crate::{
    document::Node,
    property::{Border, Extent, Length, Property as P, Size, Vertical},
};
use exact_layout::{Direction, Position, TextAlign, WhiteSpace};

pub(super) const FAMILY: &str = "inline-repairs";

fn div(children: Vec<Node>) -> Node {
    Node {
        children,
        ..Node::default()
    }
}

fn with_text(text: &str, children: Vec<Node>) -> Node {
    Node {
        text: text.into(),
        children,
        ..Node::default()
    }
}

fn nest(outer: Node, inner: Node) -> Node {
    Node {
        children: vec![inner],
        ..outer
    }
}

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases: Vec<(String, Node)> = Vec::new();
    let mut add = |name: String, node: Node| cases.push((name, node));
    for direction in [Direction::Ltr, Direction::Rtl] {
        let d = |node: Node| node.with(P::Direction(direction)).with(P::FontSize(20));
        // A parent piece encloses its descendants' block-axis edges.
        for (label, inner) in [
            (
                "padding-top 1px",
                span("XX").with(P::PaddingTop(Extent::Px(1))),
            ),
            (
                "border-bottom 2px",
                span("XX").with(P::BorderBottom(Border(2))),
            ),
            (
                "padding-bottom 5px border-top 3px",
                span("XX")
                    .with(P::PaddingBottom(Extent::Px(5)))
                    .with(P::BorderTop(Border(3))),
            ),
        ] {
            for outer_decorated in [false, true] {
                let mut outer = span("a ");
                if outer_decorated {
                    outer = outer.with(P::BorderTop(Border(1)));
                }
                add(
                    format!("{direction:?} enclose {label} outer decorated {outer_decorated}"),
                    d(with_text("b ", vec![nest(outer, inner.clone())]))
                        .with(P::Width(Size::Px(300))),
                );
            }
        }
        // An undecorated empty span collapses with the white space around it.
        for (label, before, after) in [
            ("a / b", "a ", " b"),
            ("a/ b", "a", " b"),
            ("a /b", "a ", "b"),
        ] {
            add(
                format!("{direction:?} collapse across empty span {label}"),
                d(with_text(before, vec![span(""), span(after)])).with(P::Width(Size::Px(300))),
            );
        }
        // An empty span is not a character of the bidirectional paragraph.
        for (label, before, after) in [("1/2", "1", "2"), ("a$/5", "a$", "5"), ("1,/5", "1,", "5")]
        {
            add(
                format!("{direction:?} bidi across empty span {label}"),
                d(with_text(before, vec![span(""), span(after)])).with(P::Width(Size::Px(300))),
            );
        }
        // A decorated span holding only a soft hyphen keeps its piece.
        for (label, pad) in [("padding 8px", 8), ("padding 1px", 1)] {
            add(
                format!("{direction:?} soft hyphen span {label}"),
                d(with_text(
                    "a ",
                    vec![
                        span("\u{ad}")
                            .with(P::PaddingLeft(Extent::Px(pad)))
                            .with(P::PaddingRight(Extent::Px(pad))),
                        span("X"),
                    ],
                ))
                .with(P::Width(Size::Px(300))),
            );
        }
        // A phantom line between blocks does not carry a margin twice.
        for margin in [20, -6] {
            add(
                format!("{direction:?} phantom line after margin {margin}px"),
                d(div(vec![
                    div(vec![])
                        .with(P::Height(Size::Px(10)))
                        .with(P::MarginBottom(Length::Px(margin))),
                    div(vec![span("")]),
                    div(vec![]).with(P::Height(Size::Px(10))),
                ])),
            );
            add(
                format!("{direction:?} anonymous phantom line after margin {margin}px"),
                d(div(vec![
                    div(vec![])
                        .with(P::Height(Size::Px(10)))
                        .with(P::MarginBottom(Length::Px(margin))),
                    span(""),
                    div(vec![]).with(P::Height(Size::Px(10))),
                ])),
            );
        }
        // An empty span before a preserved newline keeps the blank line.
        for mode in [WhiteSpace::PreLine, WhiteSpace::Pre, WhiteSpace::PreWrap] {
            add(
                format!("{direction:?} empty span before newline {mode:?}"),
                d(div(vec![span(""), span("\nX")]))
                    .with(P::WhiteSpace(mode))
                    .with(P::Width(Size::Px(300))),
            );
        }
        // Relative positioning moves a wrapped span's pieces and text.
        for (left, top) in [(12, 0), (-7, 5)] {
            add(
                format!("{direction:?} relative span left {left}px top {top}px"),
                d(with_text(
                    "a ",
                    vec![span("bb cc dd ee")
                        .with(P::Position(Position::Relative))
                        .with(P::Left(Length::Px(left)))
                        .with(P::Top(Length::Px(top)))
                        .with(P::BorderLeft(Border(2)))
                        .with(P::BorderRight(Border(3)))],
                ))
                .with(P::Width(Size::Px(70))),
            );
        }
        // Vertical alignment by percentage of the line height.
        for percent in [50, -25] {
            add(
                format!("{direction:?} vertical-align {percent}%"),
                d(with_text(
                    "a ",
                    vec![span("bb").with(P::VerticalAlign(Vertical::Percent(percent)))],
                ))
                .with(P::LineHeight(20))
                .with(P::Width(Size::Px(300))),
            );
        }
        // Which child decorations a culled parent's rectangles enclose.
        for (label, child) in [
            (
                "margin-left 5px",
                span("XX").with(P::MarginLeft(Length::Px(5))),
            ),
            (
                "padding-left 5px",
                span("XX").with(P::PaddingLeft(Extent::Px(5))),
            ),
            ("border-left 5px", span("XX").with(P::BorderLeft(Border(5)))),
            (
                "padding-top 3px",
                span("XX").with(P::PaddingTop(Extent::Px(3))),
            ),
            (
                "border-bottom 3px",
                span("XX").with(P::BorderBottom(Border(3))),
            ),
            (
                "margin-left 5px padding-top 3px",
                span("XX")
                    .with(P::MarginLeft(Length::Px(5)))
                    .with(P::PaddingTop(Extent::Px(3))),
            ),
            (
                "padding-left 2px padding-top 3px",
                span("XX")
                    .with(P::PaddingLeft(Extent::Px(2)))
                    .with(P::PaddingTop(Extent::Px(3))),
            ),
        ] {
            for text in ["a ", ""] {
                add(
                    format!("{direction:?} culled parent text {text:?} child {label}"),
                    d(with_text("b ", vec![nest(span(text), child.clone())]))
                        .with(P::Width(Size::Px(300))),
                );
            }
        }
        for (label, child) in [
            (
                "same font super",
                span("XX").with(P::VerticalAlign(Vertical::Super)),
            ),
            (
                "same font offset 4px",
                span("XX").with(P::VerticalAlign(Vertical::Offset(4))),
            ),
            ("font 30px", span("XX").with(P::FontSize(30))),
            (
                "grandchild margin-left 5px",
                nest(span("c "), span("XX").with(P::MarginLeft(Length::Px(5)))),
            ),
            (
                "grandchild font 12px",
                nest(span("c "), span("XX").with(P::FontSize(12))),
            ),
        ] {
            add(
                format!("{direction:?} culled parent text \"a \" child {label}"),
                d(with_text("b ", vec![nest(span("a "), child)])).with(P::Width(Size::Px(300))),
            );
        }
        // A float inside an inline after preserved lines enters the
        // exclusion space at its source position.
        for (side, lines) in [
            (exact_layout::FloatSide::Left, "aa\nbb\n"),
            (exact_layout::FloatSide::Right, "aa\nbb\ncc "),
            (exact_layout::FloatSide::Left, "aa bb cc dd "),
            (exact_layout::FloatSide::Right, "aaaaaaa bbbbbb "),
        ] {
            add(
                format!("{direction:?} float {side:?} inside an inline after {lines:?}"),
                d(div(vec![Node {
                    children: vec![div(vec![])
                        .with(P::Float(side))
                        .with(P::Width(Size::Px(30)))
                        .with(P::Height(Size::Px(30)))],
                    ..span(lines)
                }]))
                .with(P::WhiteSpace(WhiteSpace::PreWrap))
                .with(P::Width(Size::Px(200))),
            );
        }
        // A culled box's text wrapped at a hanging space.
        for (mode, text) in [
            (WhiteSpace::PreWrap, "aa bb cc dd "),
            (WhiteSpace::PreWrap, "aa bb cc dd"),
            (WhiteSpace::Normal, "aa bb cc dd "),
        ] {
            add(
                format!("{direction:?} culled span wrapped at a space {mode:?} {text:?}"),
                d(div(vec![span(text)]))
                    .with(P::WhiteSpace(mode))
                    .with(P::Width(Size::Px(200))),
            );
        }
        // Which vertical alignments make a box generate its own rectangle.
        for (outer, inner) in [
            (Vertical::Offset(10), Vertical::Super),
            (Vertical::Super, Vertical::Baseline),
            (Vertical::Offset(10), Vertical::Baseline),
            (Vertical::Middle, Vertical::Baseline),
            (Vertical::Baseline, Vertical::Super),
        ] {
            add(
                format!("{direction:?} culled outer {outer:?} inner {inner:?}"),
                d(with_text(
                    "a ",
                    vec![nest(
                        span("zz ").with(P::VerticalAlign(outer)),
                        span("y")
                            .with(P::VerticalAlign(inner))
                            .with(P::FontSize(12)),
                    )],
                ))
                .with(P::Width(Size::Px(300))),
            );
        }
        // A tab in a raised span contributes overflow at its own baseline.
        add(
            format!("{direction:?} tab in raised span"),
            d(with_text(
                "a",
                vec![span("x\tb")
                    .with(P::FontSize(40))
                    .with(P::VerticalAlign(Vertical::Offset(30)))],
            ))
            .with(P::WhiteSpace(WhiteSpace::Pre))
            .with(P::Width(Size::Px(300)))
            .with(P::Height(Size::Px(10))),
        );
        // A closing edge does not reject a line whose content fits.
        for (width, font, border, text) in [
            (32, 8, 1, "XXX X XX "),
            (82, 20, 3, "XX XX"),
            (60, 20, 1, "XXX"),
            (61, 20, 1, "XXX"),
        ] {
            add(
                format!(
                    "{direction:?} closing edge {width}px font {font}px border {border}px {text:?}"
                ),
                d(div(vec![span(text).with(P::BorderRight(Border(border)))]))
                    .with(P::FontSize(font))
                    .with(P::Width(Size::Px(width))),
            );
        }
        // A box closed after a collapsible space at a soft wrap may overflow.
        for (width, following) in [(151, true), (151, false), (150, true), (149, true)] {
            add(
                format!("{direction:?} closing edge after a trailing space {width}px following {following}"),
                d(div({
                    let mut children = vec![span("XXX XXX ")
                        .with(P::MarginLeft(Length::Px(5)))
                        .with(P::PaddingLeft(Extent::Px(4)))
                        .with(P::BorderRight(Border(1)))
                        .with(P::MarginRight(Length::Px(2)))];
                    if following {
                        children.push(span("YY"));
                    }
                    children
                }))
                .with(P::Width(Size::Px(width))),
            );
        }
        // A preserved trailing space that carries an edge hangs.
        for (width, following) in [(80, false), (80, true), (100, true)] {
            add(
                format!("{direction:?} pre-wrap padded span ending in a space {width}px following {following}"),
                d(div({
                    let mut children = vec![span("XXX ").with(P::PaddingRight(Extent::Px(4)))];
                    if following {
                        children.push(span("YY"));
                    }
                    children
                }))
                .with(P::WhiteSpace(WhiteSpace::PreWrap))
                .with(P::Width(Size::Px(width))),
            );
        }
        for (label, mode, text, pad) in [
            ("normal end padding 40px", WhiteSpace::Normal, "XXX", 40),
            ("pre-wrap end padding 30px", WhiteSpace::PreWrap, "XXX ", 30),
            (
                "pre-wrap two spaces end padding 4px",
                WhiteSpace::PreWrap,
                "XX  ",
                4,
            ),
        ] {
            add(
                format!("{direction:?} overflow of a closing edge, {label}"),
                d(div(vec![span(text).with(P::PaddingRight(Extent::Px(pad)))]))
                    .with(P::WhiteSpace(mode))
                    .with(P::Width(Size::Px(80))),
            );
        }
        // Justification of preserved spaces that break, with remainders.
        for width in [83, 84, 85, 86, 87] {
            add(
                format!("{direction:?} justify break-spaces {width}px"),
                d(with_text(
                    "XXXX  XXX XXXXX   XXXX \n XXXX\nX\nXX \n X   XXXXX   XXX \n ",
                    vec![],
                ))
                .with(P::FontSize(13))
                .with(P::WhiteSpace(WhiteSpace::BreakSpaces))
                .with(P::TextAlign(TextAlign::Justify))
                .with(P::Width(Size::Px(width))),
            );
        }
        // Justification whose spare width does not divide by the gaps.
        for width in [101, 103, 107] {
            add(
                format!("{direction:?} justify remainder {width}px"),
                d(with_text("a b c d e f g h", vec![]))
                    .with(P::TextAlign(TextAlign::Justify))
                    .with(P::Width(Size::Px(width))),
            );
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_inline_repairs_match_their_captures() {
    browser_matches_capture(FAMILY, &controls());
}

/// The cases that still differ, each a known limit: a justified line whose
/// spare width does not divide by its gaps ends one sixty-fourth past the
/// available width at the pinned browser and does not in the engine.
const AWAITED: &[&str] = &[
    "Ltr justify break-spaces 84px",
    "Ltr justify break-spaces 85px",
    "Ltr justify break-spaces 87px",
    "Rtl justify break-spaces 84px",
    "Rtl justify break-spaces 85px",
    "Rtl justify break-spaces 87px",
];

#[test]
fn inline_repairs_match_the_browser() {
    let differences = compare(FAMILY, &controls(), |_| {});
    let unexpected: Vec<_> = differences
        .iter()
        .filter(|(name, _)| !AWAITED.contains(&name.as_str()))
        .map(|(name, result)| format!("{name}: {result:?}"))
        .collect();
    assert!(unexpected.is_empty(), "{}", unexpected.join("\n"));
    let mut awaited: Vec<_> = differences.iter().map(|(name, _)| name.as_str()).collect();
    let mut expected = AWAITED.to_vec();
    awaited.sort_unstable();
    expected.sort_unstable();
    assert_eq!(awaited, expected, "an awaited case now matches");
}

#[test]
fn seeded_inline_repair_controls_are_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[0].as_mut().unwrap().rect[2] += 1;
    });
    assert_eq!(differences.len(), cases.len());
}
