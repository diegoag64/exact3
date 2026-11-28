use super::{Node, Random};
use crate::document::Element;
use crate::property::{
    Border, BreakBetween, BreakInside as Inside, ColumnCount as Count, ColumnFill as Fill,
    ColumnRule as Rule, ColumnSpan as Span, Columns as Shorthand, DecorationBreak as Decoration,
    Extent, Length, Property::*, Size, Template,
};
use exact_layout::{
    Direction as Dir, Display as BoxDisplay, FloatSide, Overflow as Clipping,
    Position as Placement, WhiteSpace as Space,
};
use std::num::{NonZeroU16, NonZeroU8};

pub const STRATA: &[&str] = &[
    "fixed-blocks",
    "balanced-blocks",
    "text-and-breaks",
    "mixed-content",
    "nested-contexts",
];

fn count(n: u16) -> Count {
    Count(NonZeroU8::new(u8::try_from(n).unwrap()).unwrap())
}

fn container(r: &mut Random) -> Node {
    let width = Size::Units(r.between(85 * 64, 470 * 64));
    let columns = count(r.between(1, 5));
    let ideal = NonZeroU16::new(r.between(22, 302)).unwrap();
    let mut node = Node::default()
        .with(Width(width))
        .with(FontSize(r.between(8, 20)))
        .with(LineHeight(r.between(20, 28)));
    match r.below(4) {
        0 => node.set(ColumnCount(columns)),
        1 => node.set(ColumnWidth(ideal)),
        2 => {
            node.set(ColumnCount(columns));
            node.set(ColumnWidth(ideal));
        }
        _ => node.set(Columns(Shorthand(Some(ideal), Some(columns)))),
    }
    if !r.chance(4) {
        let fractional = Extent::Units(r.between(0, 48 * 64));
        let percent = Extent::Percent(r.between(1, 11));
        node.set(ColumnGap(r.pick(&[Extent::Px(0), fractional, percent])));
    }
    if r.chance(2) {
        node.set(Direction(Dir::Rtl));
    }
    node
}

fn block(r: &mut Random) -> Node {
    Node::default().with(Height(Size::Px(r.between(4, 68))))
}

fn paragraph(r: &mut Random) -> Node {
    Node {
        text: (0..r.between(2, 11))
            .map(|_| r.pick(&["x", "xx", "x xxxx", "xxx xx"]))
            .collect::<Vec<_>>()
            .join("\n"),
        ..Node::default().with(WhiteSpace(Space::PreWrap))
    }
}

fn branch(r: &mut Random, kinds: u64) -> Node {
    let mut node = match r.below(kinds) {
        0 => return block(r),
        1 => return paragraph(r),
        2 => Node::default(),
        3 => Node::default().with(Display(BoxDisplay::Flex)),
        4 => Node::default().with(Display(BoxDisplay::Grid)),
        5 => {
            return Node {
                element: Element::image(r.between(6, 55), r.between(8, 71)),
                ..Node::default().with(Display(BoxDisplay::Block))
            };
        }
        6 => Node::default()
            .with(Overflow(Clipping::Hidden))
            .with(Height(Size::Px(r.between(15, 57)))),
        7 => {
            return block(r)
                .with(Float(FloatSide::InlineStart))
                .with(Width(Size::Px(r.between(7, 41))));
        }
        _ => container(r).with(Height(Size::Px(r.between(21, 110)))),
    };
    node.children = (0..r.between(1, 4))
        .map(|_| if r.chance(3) { paragraph(r) } else { block(r) })
        .collect();
    node
}

pub(super) fn document(r: &mut Random, stratum: usize) -> Node {
    let mut node = container(r);
    if stratum == 0 || (stratum >= 2 && r.chance(2)) {
        node.set(Height(Size::Px(r.between(25, 144))));
        node.set(ColumnFill(Fill::Auto));
    } else if r.chance(2) {
        node.set(ColumnFill(Fill::Balance));
    }
    if r.chance(3) {
        node.set(PaddingLeft(Extent::Px(r.between(1, 14))));
        node.set(BorderTop(Border(r.between(1, 6))));
        node.set(BoxSizing(exact_layout::BoxSizing::BorderBox));
    }
    if stratum >= 3 {
        node.set(Position(Placement::Relative));
        if r.chance(4) {
            node.set(Overflow(r.pick(&[
                Clipping::Auto,
                Clipping::Hidden,
                Clipping::Scroll,
            ])));
        }
        if r.chance(4) {
            node.set(ColumnRule(Rule(count(r.between(1, 8)).0)));
        }
    }
    let children = r.between(3, 10);
    for i in 0..children {
        let mut child = match stratum {
            0 | 1 => block(r),
            2 => branch(r, 3),
            3 => branch(r, 8),
            _ => branch(r, 9),
        };
        if stratum >= 2 {
            if r.chance(4) {
                child.set(MarginTop(Length::Px(r.between(1, 12) as i16)));
            }
            if r.chance(5) {
                child.set(BreakBefore(r.pick(&[
                    BreakBetween::Auto,
                    BreakBetween::Avoid,
                    BreakBetween::AvoidColumn,
                    BreakBetween::Column,
                ])));
            }
            if r.chance(5) {
                child.set(BreakAfter(
                    r.pick(&[BreakBetween::Avoid, BreakBetween::Column]),
                ));
            }
            if r.chance(5) {
                child.set(BreakInside(r.pick(&[
                    Inside::Auto,
                    Inside::Avoid,
                    Inside::AvoidColumn,
                ])));
            }
            if !child.text.is_empty() {
                child.set(Orphans(count(r.between(1, 5))));
                child.set(Widows(count(r.between(1, 5))));
            }
            if r.chance(5) {
                child.set(DecorationBreak(
                    r.pick(&[Decoration::Slice, Decoration::Clone]),
                ));
            }
        }
        if stratum >= 3 && child.element == Element::Div && i > 0 && r.chance(7) {
            child.set(ColumnSpan(r.pick(&[Span::None, Span::All])));
        }
        if stratum >= 3 && r.chance(9) {
            child.set(Position(Placement::Absolute));
            child.set(Left(Length::Px(r.between(0, 42) as i16)));
            child.set(Top(Length::Px(r.between(0, 102) as i16)));
        }
        node.children.push(child);
    }
    if stratum == 4 && r.chance(2) {
        let display = r.pick(&[BoxDisplay::Flex, BoxDisplay::Grid]);
        let mut parent = Node::default().with(Display(display));
        if display == BoxDisplay::Grid {
            parent.set(GridColumns(Template::Tracks(vec![
                crate::property::Track::fixed(490),
            ])));
        }
        parent.children.push(node);
        parent
    } else {
        node
    }
}
