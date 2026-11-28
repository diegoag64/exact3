//! Rules stated for every containing solver, and forms the specifications
//! treat as the same, captured from the pinned browser: a positioned
//! ratio-only box in a block, flex and grid containing block; a justified
//! line in a bare text node and in an undecorated span; a justified line that
//! starts with a skipped space, in both directions; the one fit predicate of
//! greedy and balanced lines at shortfalls around one layout unit; and the
//! scroll containers narrower than their gutter that a mirror moved.
use super::inline::{browser_matches_capture, compare, matches_browser, span};
use crate::{
    document::{Element, Node},
    property::{Extent, Length, Maximum, Property as P, Size},
};
use exact_layout::{Direction, Display, OverflowWrap, Position, TextAlign, TextWrap, WhiteSpace};

pub(super) fn positioned() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for (width, height, view) in [(111, 78, [2, 1]), (407, 191, [73, 31])] {
            for direction in [Direction::Ltr, Direction::Rtl] {
                for (name, rules) in [
                    ("empty", vec![]),
                    ("left", vec![P::Left(Length::Px(17))]),
                    (
                        "left and right",
                        vec![P::Left(Length::Px(17)), P::Right(Length::Px(29))],
                    ),
                    ("definite height", vec![P::Height(Size::Px(33))]),
                    (
                        "maximum",
                        vec![P::MaxWidth(Maximum::Length(Extent::Px(51)))],
                    ),
                ] {
                    let mut svg = Node {
                        element: Element::Svg(Some(view)),
                        ..Node::default()
                    }
                    .with(P::Position(Position::Absolute));
                    for rule in rules {
                        svg.set(rule);
                    }
                    let root = Node {
                        children: vec![svg],
                        ..Node::default()
                    }
                    .with(P::Display(display))
                    .with(P::Width(Size::Px(width)))
                    .with(P::Height(Size::Px(height)))
                    .with(P::Direction(direction))
                    .with(P::Position(Position::Relative));
                    cases.push((
                        format!("{display:?} {direction:?} {width}x{height} {view:?} {name}"),
                        root,
                    ));
                }
            }
        }
    }
    cases
}

/// A justified `break-spaces` paragraph whose text is a bare text node or
/// an undecorated span's, and one whose first line starts with a space and
/// ends inside a word, in both directions.
pub(super) fn justified() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (font, extra) in [(7, 1), (13, 65), (19, 159)] {
            for leading in [0, 1, 2] {
                for wrapped in [false, true] {
                    let text = " ".repeat(leading) + "X   XXXXXXX";
                    let width = (leading as u16 + 4) * font * 64 + extra;
                    let mut node = Node::default();
                    if wrapped {
                        node.children.push(span(&text));
                    } else {
                        node.text = text;
                    }
                    let node = node
                        .with(P::Direction(direction))
                        .with(P::FontSize(font))
                        .with(P::WhiteSpace(WhiteSpace::BreakSpaces))
                        .with(P::TextAlign(TextAlign::Justify))
                        .with(P::Width(Size::Units(width)));
                    let form = if wrapped { "span" } else { "bare" };
                    cases.push((
                        format!("{direction:?} {font}px {leading} leading {form} {width}u"),
                        node,
                    ));
                }
            }
            for (leading, units) in [(1, 0), (1, 17), (2, 0), (2, 41)] {
                let text = " ".repeat(leading) + "X XX XXXXXXXXXXXXXXXX";
                let width = (leading as u16 + 7) * font * 64 + units;
                let node = Node {
                    text,
                    ..Node::default()
                }
                .with(P::Direction(direction))
                .with(P::FontSize(font))
                .with(P::WhiteSpace(WhiteSpace::BreakSpaces))
                .with(P::OverflowWrap(OverflowWrap::Anywhere))
                .with(P::TextAlign(TextAlign::Justify))
                .with(P::Width(Size::Units(width)));
                cases.push((
                    format!("{direction:?} {font}px {leading} leading space then word {width}u"),
                    node,
                ));
            }
        }
    }
    cases
}

/// Paragraphs whose widest candidate line is two units short of its offer,
/// at it, and one, two and three units over, greedy and balanced.
pub(super) fn fit() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for wrap in [TextWrap::Wrap, TextWrap::Balance] {
        for (font, text, fitting) in [(10, "XX XX XX XX XX", 5), (13, "X XXX XX X XXXX X", 6)] {
            for delta in [-2i32, 0, 1, 2, 3] {
                let width = u16::try_from(fitting * font * 64 - delta).unwrap();
                let node = Node {
                    text: text.into(),
                    ..Node::default()
                }
                .with(P::FontSize(font as u16))
                .with(P::TextWrap(wrap))
                .with(P::Width(Size::Units(width)));
                cases.push((
                    format!("{wrap:?} {font}px {text:?} {delta} units short"),
                    node,
                ));
            }
        }
    }
    cases
}

/// The generated documents whose mirror put a scroll container narrower
/// than its gutter on the right-to-left side, and their originals. Seed
/// 9227's mirror is not here: the harness refuses a right-to-left scroller
/// narrower than its bar, whose client rectangle the browser clamps.
pub(super) fn mirrored() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for seed in [9167, 9323] {
        let original = crate::generate::generate(seed);
        let mut mirrored = original.clone();
        super::equivalent::mirror(&mut mirrored, true);
        cases.push((format!("seed {seed}"), original));
        cases.push((format!("seed {seed} mirrored"), mirrored));
    }
    cases
}

/// A grid item that acquires a vertical bar in its own measurement inside a
/// scroller that acquires one in the same round: the outer gutter narrows
/// the item, whose content may then overflow its other axis.
pub(super) fn offer_change() -> Vec<(String, Node)> {
    use crate::property::{Template, Track};
    use exact_layout::Overflow;
    let mut cases = Vec::new();
    for display in [Display::Grid, Display::Flex] {
        for outer in [140, 161] {
            for content in [110, 120, 126, 131, 140] {
                let item = Node {
                    children: vec![Node::default()
                        .with(P::Width(Size::Px(content)))
                        .with(P::Height(Size::Px(80)))],
                    ..Node::default()
                }
                .with(P::Height(Size::Px(50)))
                .with(P::FlexGrow(crate::property::Factor(4)))
                .with(P::Overflow(Overflow::Auto));
                let container = Node {
                    children: vec![item],
                    ..Node::default()
                }
                .with(P::Display(display))
                .with(P::GridColumns(Template::Tracks(vec![Track::Breadth(
                    crate::property::Breadth::fr(1),
                )])));
                let root = Node {
                    children: vec![container, Node::default().with(P::Height(Size::Px(120)))],
                    ..Node::default()
                }
                .with(P::Width(Size::Px(outer)))
                .with(P::Height(Size::Px(100)))
                .with(P::Overflow(Overflow::Auto));
                cases.push((
                    format!("{display:?} {outer}px outer {content}px content"),
                    root,
                ));
            }
        }
    }
    cases
}

/// Justified `break-spaces` lines whose snapped ranges end one unit past
/// the content box, inside a nonzero end border, at widths around the half
/// pixel the browser's scrolling width rounds at; and a padded span ending a
/// line inside the end border.
pub(super) fn line_end_in_border() -> Vec<(String, Node)> {
    use crate::property::Border;
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (font, leading, stop, edge) in [
            (7u16, 1usize, 5usize, 3167u16),
            (7, 1, 5, 3295),
            (7, 2, 5, 3615),
            (7, 5, 3, 4063),
            (13, 1, 5, 5855),
            (13, 2, 5, 6687),
        ] {
            for width in [edge - 1, edge, edge + 1] {
                let text = " ".repeat(leading) + "X" + &" ".repeat(stop) + "XXXXXXX";
                let node = Node {
                    text,
                    ..Node::default()
                }
                .with(P::Direction(direction))
                .with(P::FontSize(font))
                .with(P::WhiteSpace(WhiteSpace::BreakSpaces))
                .with(P::TextAlign(TextAlign::Justify))
                .with(P::BorderRight(Border(3)))
                .with(P::BorderLeft(Border(3)))
                .with(P::Width(Size::Units(width)));
                cases.push((
                    format!(
                        "{direction:?} {font}px {leading} leading {stop} gap {width}u justified"
                    ),
                    node,
                ));
            }
        }
        for font in [7u16, 13] {
            for padding in [3, 9] {
                let mut item = span("XX");
                item.set(P::PaddingRight(Extent::Px(padding)));
                let node = Node {
                    text: "XX XX ".into(),
                    children: vec![item],
                    ..Node::default()
                }
                .with(P::Direction(direction))
                .with(P::FontSize(font))
                .with(P::BorderRight(crate::property::Border(11)))
                .with(P::BorderLeft(crate::property::Border(11)))
                .with(P::Width(Size::Px(8 * font + 4)));
                cases.push((
                    format!("{direction:?} {font}px span with {padding}px end padding"),
                    node,
                ));
            }
        }
    }
    cases
}

/// A replaced ratio box with a cyclic percentage inline size or maximum,
/// as the only child of a shrink-to-fit block, flex and grid container.
pub(super) fn cyclic() -> Vec<(String, Node)> {
    use crate::property::Ratio;
    use exact_layout::BoxSizing;
    let mut cases = Vec::new();
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for (width, ratio, padding) in [(117, [7, 1], 17), (407, [89, 2], 13)] {
            for (name, rule) in [
                ("41% width", P::Width(Size::Percent(41))),
                ("100% width", P::Width(Size::Percent(100))),
                (
                    "50% maximum",
                    P::MaxWidth(Maximum::Length(Extent::Percent(50))),
                ),
            ] {
                for sizing in [BoxSizing::ContentBox, BoxSizing::BorderBox] {
                    let leaf = Node {
                        element: Element::Svg(None),
                        ..Node::default()
                    }
                    .with(P::Display(Display::Block))
                    .with(rule.clone())
                    .with(P::PaddingTop(Extent::Px(padding)))
                    .with(P::PaddingLeft(Extent::Px(5)))
                    .with(P::BoxSizing(sizing))
                    .with(P::AspectRatio(Ratio::new(ratio[0], ratio[1])));
                    let container = Node {
                        children: vec![leaf],
                        ..Node::default()
                    }
                    .with(P::Display(display))
                    .with(P::Position(Position::Absolute));
                    let root = Node {
                        children: vec![container],
                        ..Node::default()
                    }
                    .with(P::Width(Size::Px(width)))
                    .with(P::Position(Position::Relative));
                    cases.push((
                        format!("{display:?} {width}px {ratio:?} {name} {sizing:?}"),
                        root,
                    ));
                }
            }
        }
    }
    cases
}

const FAMILIES: [(&str, fn() -> Vec<(String, Node)>); 7] = [
    ("cyclic-replaced-solvers", cyclic),
    ("line-end-in-border", line_end_in_border),
    ("scrollbar-offer-change", offer_change),
    ("positioned-natural-ratio-solvers", positioned),
    ("justified-spaces-forms", justified),
    ("fit-predicate-modes", fit),
    ("mirrored-narrow-scrollers", mirrored),
];

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_every_solver_controls_match_their_captures() {
    for (family, cases) in FAMILIES {
        browser_matches_capture(family, &cases());
    }
}

/// The fit family's balanced paragraphs of five equal words have three
/// balances of equal squared slack; the pinned browser puts the short line
/// in the middle and the engine's balancer first. Those three are awaited
/// by name (`layout/parity/AWAITED.md`); every other control matches.
const AWAITED_TIES: [&str; 3] = [
    "Balance 10px \"XX XX XX XX XX\" -2 units short",
    "Balance 10px \"XX XX XX XX XX\" 0 units short",
    "Balance 10px \"XX XX XX XX XX\" 1 units short",
];

/// The pinned browser keeps the bars a flex item acquired while an outer
/// scroller gains its own, after the outer gutter narrows the item, as it
/// does for the grid items of the same family, which match. The corpus host
/// observes a grid item's measurement only: these flex items are laid out,
/// not measured, so it adds a horizontal bar. Awaited by name
/// (`layout/parity/AWAITED.md`).
const AWAITED_FLEX_BARS: [&str; 5] = [
    "Flex 140px outer 120px content",
    "Flex 140px outer 126px content",
    "Flex 140px outer 131px content",
    "Flex 140px outer 140px content",
    "Flex 161px outer 140px content",
];

#[test]
fn every_solver_controls_match_the_browser() {
    for (family, cases) in FAMILIES {
        let awaited: &[&str] = match family {
            "fit-predicate-modes" => &AWAITED_TIES,
            "scrollbar-offer-change" => &AWAITED_FLEX_BARS,
            _ => &[],
        };
        if !awaited.is_empty() {
            let differing: Vec<_> = compare(family, &cases(), |_| {})
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            assert_eq!(differing, awaited, "{family}");
        } else {
            matches_browser(family, &cases());
        }
    }
}

/// Seed: a grid that clamps a ratio-only positioned box to its zero
/// intrinsic maximum.
#[test]
fn seeded_grid_positioned_ratio_collapse_is_refused() {
    let cases = positioned();
    let differences = compare("positioned-natural-ratio-solvers", &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] = 0;
    });
    let name = "Grid Ltr 111x78 [2, 1] empty";
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!(
        (edge.node, edge.edge, edge.expected, edge.actual),
        (1, "width", Some(111 * 64), Some(0))
    );
}

/// Seed: a line that loses the snapped range end inside a span.
#[test]
fn seeded_span_range_end_is_refused() {
    let cases = justified();
    let differences = compare("justified-spaces-forms", &cases, |frames| {
        if let Some(text) = frames
            .last_mut()
            .unwrap()
            .as_mut()
            .and_then(|f| f.text.as_mut())
        {
            text[0][2] -= 1;
        }
    });
    assert!(
        differences
            .iter()
            .any(|(case, result)| case == "Ltr 7px 1 leading span 2241u"
                && result.difference.is_some_and(|d| d.edge == "line-width")),
        "{differences:?}"
    );
}
