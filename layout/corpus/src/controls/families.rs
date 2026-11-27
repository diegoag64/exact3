//! The control families, one a solver rule. Each sweeps its parameters past
//! the generator's range; names state the parameters.
use super::{Control, Extra, C};
use crate::property::{
    Border, Extent, Factor, Justify, JustifySelf, Length, Line, Place, Property as P, Ratio, Size,
    Template, Track,
};
use exact_layout::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, Display, FlexDirection, FlexWrap,
    FloatSide, JustifyContent, Overflow, Position, TextAlign, WhiteSpace,
};

fn control(family: &'static str, name: String, root: C) -> Control {
    Control {
        family,
        name,
        root,
        job_root: false,
    }
}

/// A width or height in sixty-fourths, as whole pixels where it is one.
fn size(units: u32) -> Size {
    if units % 64 == 0 {
        Size::Px(u16::try_from(units / 64).unwrap())
    } else {
        Size::Units(u16::try_from(units).unwrap())
    }
}

pub fn all() -> Vec<Control> {
    let mut all = Vec::new();
    for family in [
        flex_shares,
        grid_distribution,
        content_area,
        zero_area,
        contents,
        overfull,
        grid_ratio,
        grid_static_position,
        flex_relative_overflow,
        relative_percent,
        flex_alignment,
        block_scroll_padding,
        reachable_bounds,
    ] {
        all.extend(family());
    }
    all
}

/// Flex shares (CSS Flexbox §9.7): one to twelve items, grow and shrink
/// factors, bases whose inner size is negative (a zero border-box basis with
/// padding), and free space from minus to plus several pixels in sixty-fourths.
fn flex_shares() -> Vec<Control> {
    let mut out = Vec::new();
    let mut state = 0x5eed_u64;
    let mut next = |n: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % n
    };
    for case in 0..240 {
        let n = [1, 2, 3, 4, 5, 7, 12][case % 7];
        let grow = case % 2 == 0;
        let mut items = Vec::new();
        let mut outer = 0i64;
        let mut label = String::new();
        for _ in 0..n {
            let negative = next(4) == 0;
            let padding = if negative { 1 + next(3) as u16 } else { 0 };
            let basis = if negative { 0 } else { next(40 * 64) as u16 };
            let factor = [0, 1, 3, 4, 7, 12][next(6) as usize];
            outer += i64::from(basis) + i64::from(padding) * 64;
            let mut item = C::div()
                .p(P::FlexBasis(Size::Units(basis)))
                .p(P::MinWidth(Size::Px(0)))
                .p(P::Height(Size::Px(4)))
                .p(if grow {
                    P::FlexGrow(Factor(factor))
                } else {
                    P::FlexShrink(Factor(factor))
                });
            if !grow {
                item = item.p(P::FlexGrow(Factor(0)));
            }
            if negative {
                item = item
                    .p(P::BoxSizing(BoxSizing::BorderBox))
                    .p(P::PaddingLeft(Extent::Px(padding)));
            }
            label.push_str(&format!("{basis}+{padding}px*{factor} "));
            items.push(item);
        }
        let delta = next(12 * 64 + 1) as i64 - 6 * 64;
        let delta = if grow { delta.abs() } else { -delta.abs() };
        let width = (outer + delta).max(0) as u32;
        let root = C::div()
            .p(P::Display(Display::Flex))
            .p(P::Width(size(width)))
            .children(items);
        let kind = if grow { "grow" } else { "shrink" };
        out.push(control(
            "flex-shares",
            format!("{kind} w{width} {label}"),
            root,
        ));
    }
    // Two growing items, one a zero border-box basis inside 60 px of padding.
    let padded = C::div()
        .p(P::FlexBasis(Size::Px(0)))
        .p(P::MinWidth(Size::Px(0)))
        .p(P::Height(Size::Px(10)))
        .p(P::FlexGrow(Factor(4)));
    let root = C::div()
        .p(P::Display(Display::Flex))
        .p(P::Width(Size::Px(100)))
        .child(
            padded
                .clone()
                .p(P::BoxSizing(BoxSizing::BorderBox))
                .p(P::PaddingLeft(Extent::Px(30)))
                .p(P::PaddingRight(Extent::Px(30))),
        )
        .child(padded);
    out.push(control("flex-shares", "padded pair 30+30px".into(), root));
    // Sub-pixel negative inner bases: a zero border-box basis with a few
    // sixty-fourths of padding beside zero bases, against a capacity of a
    // few sixty-fourths.
    for padding in [1u16, 2, 5, 33] {
        for grows in [[12u16, 4, 4, 4], [4, 4, 0, 0], [1, 12, 2, 7]] {
            for capacity in [0u32, 1, 2, 3, 7, 64] {
                let items = grows.iter().enumerate().map(|(i, &g)| {
                    let item = C::div()
                        .p(P::FlexBasis(Size::Px(0)))
                        .p(P::MinWidth(Size::Px(0)))
                        .p(P::Height(Size::Px(4)))
                        .p(P::FlexGrow(Factor(g)));
                    if i == 0 {
                        item.p(P::BoxSizing(BoxSizing::BorderBox))
                            .p(P::PaddingLeft(Extent::Units(padding)))
                    } else {
                        item
                    }
                });
                let width = u32::from(padding) + capacity;
                let root = C::div()
                    .p(P::Display(Display::Flex))
                    .p(P::Width(size(width)))
                    .children(items);
                out.push(control(
                    "flex-shares",
                    format!("padding {padding}u grows {grows:?} capacity {capacity}u"),
                    root,
                ));
            }
        }
    }
    out
}

/// Grid content distribution (CSS Box Alignment §5.3, CSS Grid §11.5): two
/// to two thousand tracks, free space from zero to thousands of units, each
/// distribution value, both directions.
fn grid_distribution() -> Vec<Control> {
    let mut out = Vec::new();
    let values = [
        JustifyContent::Start,
        JustifyContent::End,
        JustifyContent::Center,
        JustifyContent::SpaceBetween,
        JustifyContent::SpaceAround,
        JustifyContent::SpaceEvenly,
    ];
    for &tracks in &[2u32, 3, 5, 64, 1025, 2000] {
        let breadth = if tracks > 64 { 16 } else { 64 };
        for &free in &[0u32, 1, 31, 63, 65, 960, 6401, 64 * 300 + 17] {
            for (v, value) in values.iter().enumerate() {
                for direction in [Direction::Ltr, Direction::Rtl] {
                    if tracks >= 2000 && (free % 2 == 1) != (v % 2 == 1) {
                        continue;
                    }
                    let width = tracks * breadth + free;
                    let item = |line: u32| {
                        C::div()
                            .p(P::GridColumnStart(Line::line(line as i16)))
                            .p(P::GridRowStart(Line::line(1)))
                            .p(P::Height(Size::Px(2)))
                    };
                    let root = C::div()
                        .p(P::Display(Display::Grid))
                        .p(P::Direction(direction))
                        .p(P::Width(size(width)))
                        .p(P::GridColumns(Template::tracks(vec![
                            Track::Breadth(
                                crate::property::Breadth::length(Extent::Units(breadth as u16))
                            );
                            tracks as usize
                        ])))
                        .p(P::JustifyContent(*value))
                        .children([item(1), item(2), item(tracks)]);
                    out.push(control(
                        "grid-distribution",
                        format!("{tracks}x{breadth}u free {free}u {value:?} {direction:?}"),
                        root,
                    ));
                }
            }
        }
    }
    // Whole-pixel tracks with less than a unit of gap each.
    for (tracks, free) in [(1025u16, 15u16), (1025, 16), (700, 99)] {
        let item = |line: u16| C::div().p(P::GridColumnStart(Line::line(line as i16)));
        let root = C::div()
            .p(P::Display(Display::Grid))
            .p(P::Width(Size::Px(tracks + free)))
            .p(P::GridColumns(Template::tracks(vec![
                Track::fixed(1);
                tracks as usize
            ])))
            .p(P::JustifyContent(JustifyContent::SpaceBetween))
            .children([item(1), item(2), item(tracks)]);
        out.push(control(
            "grid-distribution",
            format!("{tracks}x1px free {free}px SpaceBetween"),
            root,
        ));
    }
    // The block axis: rows distributed by `align-content`.
    for &rows in &[2u32, 7, 300] {
        for &free in &[0u32, 1, 33, 960, 64 * 50 + 3] {
            for value in [
                AlignContent::End,
                AlignContent::Center,
                AlignContent::SpaceBetween,
                AlignContent::SpaceAround,
                AlignContent::SpaceEvenly,
            ] {
                let item = |line: u32| C::div().p(P::GridRowStart(Line::line(line as i16)));
                let root = C::div()
                    .p(P::Display(Display::Grid))
                    .p(P::Height(size(rows * 64 + free)))
                    .p(P::GridRows(Template::tracks(vec![
                        Track::fixed(1);
                        rows as usize
                    ])))
                    .p(P::AlignContent(value))
                    .children([item(1), item(rows)]);
                out.push(control(
                    "grid-distribution",
                    format!("rows {rows} free {free}u {value:?}"),
                    root,
                ));
            }
        }
    }
    out
}

/// A line's content area (CSS Inline 3 §5): font sizes crossed with line
/// heights in half-pixel steps, two runs of different line height on one
/// baseline, a glyphless preserved tab, and an inline box with block-axis
/// padding and border.
fn content_area() -> Vec<Control> {
    let mut out = Vec::new();
    let scroller = || {
        C::div()
            .p(P::Width(Size::Px(100)))
            .p(P::Overflow(Overflow::Hidden))
    };
    for font in [10u16, 13, 16, 20, 25] {
        for half in 0..=(2 * font as i32 + 6) {
            let units = half * 32;
            let root = scroller().child(
                C::div()
                    .p(P::FontSize(font))
                    .x(Extra::LineHeightUnits(units))
                    .text("X"),
            );
            out.push(control(
                "content-area",
                format!("font {font} line {}px", f64::from(units) / 64.),
                root,
            ));
        }
    }
    for (a, b) in [
        (9 * 64, 10 * 64),
        (576, 608),
        (13 * 64 + 32, 6 * 64),
        (0, 20 * 64),
    ] {
        for font in [10u16, 16] {
            let root = scroller().child(
                C::div()
                    .p(P::FontSize(font))
                    .x(Extra::LineHeightUnits(a))
                    .text("X")
                    .child(C::span().x(Extra::LineHeightUnits(b)).text("X")),
            );
            out.push(control(
                "content-area",
                format!("font {font} runs {a}u and {b}u"),
                root,
            ));
        }
    }
    // Inline boxes with block-axis edges: above and below, nested, on two
    // lines, beside text of another line height.
    for line in [0u16, 6, 30] {
        for (name, span) in [
            (
                "top padding and border",
                C::span()
                    .p(P::PaddingTop(Extent::Px(9)))
                    .p(P::BorderTop(Border(4)))
                    .text("XX"),
            ),
            (
                "nested",
                C::span()
                    .p(P::PaddingBottom(Extent::Px(5)))
                    .child(C::span().p(P::BorderBottom(Border(3))).text("X"))
                    .text("X"),
            ),
            (
                "two lines",
                C::span()
                    .p(P::PaddingBottom(Extent::Px(7)))
                    .text("XXXX XXXX XXXX XXXX"),
            ),
            (
                "taller line height",
                C::span()
                    .p(P::PaddingBottom(Extent::Px(2)))
                    .x(Extra::LineHeightUnits(40 * 64 + 32))
                    .text("X"),
            ),
        ] {
            let root = scroller().child(
                C::div()
                    .p(P::FontSize(16))
                    .p(P::LineHeight(line))
                    .text("X ")
                    .child(span),
            );
            out.push(control(
                "content-area",
                format!("inline {name} line {line}px"),
                root,
            ));
        }
    }
    for line in [0u16, 4, 8] {
        let root = scroller().child(
            C::div()
                .p(P::FontSize(16))
                .p(P::LineHeight(line))
                .p(P::WhiteSpace(WhiteSpace::Pre))
                .text("\t"),
        );
        out.push(control("content-area", format!("tab line {line}px"), root));
        let root = scroller().child(
            C::div()
                .p(P::FontSize(16))
                .p(P::LineHeight(line))
                .text("X")
                .child(
                    C::span()
                        .p(P::PaddingTop(Extent::Px(3)))
                        .p(P::PaddingBottom(Extent::Px(20)))
                        .p(P::BorderBottom(Border(2)))
                        .text("X"),
                ),
        );
        out.push(control(
            "content-area",
            format!("padded inline line {line}px"),
            root,
        ));
    }
    out
}

/// Boxes with zero area in one axis and extent in the other, with
/// descendants, positioned and not (CSS Overflow 3 §2.2).
fn zero_area() -> Vec<Control> {
    let mut out = Vec::new();
    // Zero-area scrollers holding a line of text or a positioned zero-area
    // box, in block and flex.
    for flex in [false, true] {
        for axis in 0..2 {
            for (kind, child) in [
                ("text", C::div().p(P::FontSize(10)).text("XXXXX")),
                (
                    "absolute 80x0",
                    C::div()
                        .p(P::Position(Position::Absolute))
                        .p(P::Width(Size::Px(80)))
                        .p(P::Height(Size::Px(0))),
                ),
                (
                    "absolute 0x5",
                    C::div()
                        .p(P::Position(Position::Absolute))
                        .p(P::Width(Size::Px(0)))
                        .p(P::Height(Size::Px(5))),
                ),
            ] {
                let [w, h] = if axis == 0 { [1, 0] } else { [0, 1] };
                let mut zero = C::div()
                    .p(P::Position(Position::Relative))
                    .p(P::Width(Size::Px(w)))
                    .p(P::Height(Size::Px(h)))
                    .p(P::Overflow(Overflow::Hidden));
                if flex {
                    zero = zero.p(P::Display(Display::Flex));
                }
                let root = C::div()
                    .p(P::Width(Size::Px(50)))
                    .p(P::Height(Size::Px(50)))
                    .p(P::Overflow(Overflow::Hidden))
                    .child(zero.child(child));
                out.push(control(
                    "zero-area",
                    format!("scroller {w}x{h} flex {flex} holding {kind}"),
                    root,
                ));
            }
        }
    }
    for position in [Position::Static, Position::Relative, Position::Absolute] {
        for axis in 0..2 {
            for extent in [1u16, 60, 200] {
                for (cw, ch) in [(1u16, 1u16), (0, 5), (80, 0)] {
                    for clip in [false, true] {
                        let mut zero = C::div().p(P::Position(position));
                        zero = if axis == 0 {
                            zero.p(P::Width(Size::Px(extent))).p(P::Height(Size::Px(0)))
                        } else {
                            zero.p(P::Width(Size::Px(0))).p(P::Height(Size::Px(extent)))
                        };
                        if clip {
                            zero = zero.p(P::Overflow(Overflow::Hidden));
                        }
                        let child = C::div()
                            .p(P::Width(Size::Px(cw)))
                            .p(P::Height(Size::Px(ch)));
                        let root = C::div()
                            .p(P::Position(Position::Relative))
                            .p(P::Width(Size::Px(50)))
                            .p(P::Height(Size::Px(50)))
                            .p(P::Overflow(Overflow::Hidden))
                            .child(zero.child(child));
                        out.push(control(
                            "zero-area",
                            format!(
                                "{position:?} axis {axis} extent {extent} child {cw}x{ch} clip {clip}"
                            ),
                            root,
                        ));
                    }
                }
            }
        }
    }
    out
}

/// `display: contents` wrappers holding text beside elements, nested, in
/// block, flex and grid (CSS Display 3 §2.5).
fn contents() -> Vec<Control> {
    let mut out = Vec::new();
    let containers: [(&str, fn(C) -> C); 4] = [
        ("block", |c| c),
        ("flex", |c| c.p(P::Display(Display::Flex))),
        ("column-flex", |c| {
            c.p(P::Display(Display::Flex))
                .p(P::FlexDirection(FlexDirection::Column))
        }),
        ("grid", |c| {
            c.p(P::Display(Display::Grid))
                .p(P::GridColumns(Template::tracks(vec![
                    Track::fixed(60),
                    Track::fixed(60),
                ])))
        }),
    ];
    let wrap = || C::div().p(P::Display(Display::Contents));
    let item = || C::div().p(P::Width(Size::Px(20))).p(P::Height(Size::Px(5)));
    let shapes: [(&str, fn(C, C) -> C); 8] = [
        ("text then box", |w, i| w.text("Label").child(i)),
        ("box then text", |w, i| w.child(i).text("XX")),
        ("text only", |w, _| w.text("XXX")),
        ("nested text", |w, i| {
            w.child(
                C::div()
                    .p(P::Display(Display::Contents))
                    .text("XX")
                    .child(i),
            )
        }),
        ("two levels", |w, i| {
            w.text("X").child(
                C::div()
                    .p(P::Display(Display::Contents))
                    .child(i)
                    .text("XX"),
            )
        }),
        ("box only", |w, i| w.child(i)),
        ("blank text", |w, i| w.text("   ").child(i)),
        ("styled wrapper", |w, i| {
            w.p(P::PaddingLeft(Extent::Px(7)))
                .p(P::Width(Size::Px(3)))
                .p(P::MarginTop(Length::Px(4)))
                .text("XX")
                .child(i)
        }),
    ];
    // The container's own text, before and beside its boxes.
    for (container, style) in containers {
        for rtl in [false, true] {
            for blank in [false, true] {
                let mut root = style(C::div().p(P::Width(Size::Px(200))).p(P::FontSize(10)));
                if rtl {
                    root = root.p(P::Direction(Direction::Rtl));
                }
                root = root
                    .text(if blank { " " } else { "XX X" })
                    .child(item())
                    .child(wrap().text("XXX"));
                out.push(control(
                    "contents",
                    format!("{container} own text rtl {rtl} blank {blank}"),
                    root,
                ));
            }
        }
    }
    for (container, style) in containers {
        for (shape, build) in shapes {
            for before in [false, true] {
                let mut root = style(C::div().p(P::Width(Size::Px(200))).p(P::FontSize(10)));
                if before {
                    root = root.child(item());
                }
                root = root.child(build(wrap(), item())).child(item());
                out.push(control(
                    "contents",
                    format!("{container} {shape} sibling-before {before}"),
                    root,
                ));
            }
        }
    }
    out
}

/// Overfull lines (CSS Text 3 §6.1): a paragraph direction that differs from
/// the container's (a right-to-left mark under `unicode-bidi: plaintext`), and
/// lines whose offer a float narrows.
fn overfull() -> Vec<Control> {
    let mut out = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for plaintext in [false, true] {
            for text in [
                "XXXXXXXX",
                "\u{200f}XXXXXXXX",
                "\u{200f}XX",
                "XXXXXXXX\n\u{200f}XXXXXXX",
                "\u{200f}XX XXXXXXX\nXX",
            ] {
                for align in [
                    None,
                    Some(TextAlign::Start),
                    Some(TextAlign::End),
                    Some(TextAlign::Left),
                    Some(TextAlign::Right),
                    Some(TextAlign::Center),
                ] {
                    for float in [None, Some(FloatSide::Left), Some(FloatSide::Right)] {
                        let mut root = C::div()
                            .p(P::Width(Size::Px(50)))
                            .p(P::FontSize(10))
                            .p(P::Direction(direction))
                            .p(P::Overflow(Overflow::Hidden));
                        if let Some(align) = align {
                            root = root.p(P::TextAlign(align));
                        }
                        if plaintext {
                            root = root.x(Extra::UnicodeBidiPlaintext);
                        }
                        let mut paragraph = C::div().text(text);
                        if text.contains('\n') {
                            paragraph = paragraph.p(P::WhiteSpace(WhiteSpace::PreLine));
                        }
                        if plaintext {
                            paragraph = paragraph.x(Extra::UnicodeBidiPlaintext);
                        }
                        if let Some(side) = float {
                            root = root.child(
                                C::div()
                                    .x(Extra::Float(side))
                                    .p(P::Width(Size::Px(12)))
                                    .p(P::Height(Size::Px(30))),
                            );
                        }
                        root = root.child(paragraph);
                        out.push(control(
                            "overfull",
                            format!(
                                "{direction:?} plaintext {plaintext} text {text:?} align {align:?} float {float:?}"
                            ),
                            root,
                        ));
                    }
                }
            }
        }
    }
    out
}

/// A non-stretched grid item with a preferred ratio (CSS Grid §6.2 and
/// §6.6), against stretched ones and definite sizes.
fn grid_ratio() -> Vec<Control> {
    let mut out = Vec::new();
    let alignments = [
        None,
        Some(Place::Start),
        Some(Place::Center),
        Some(Place::End),
    ];
    for ratio in [None, Some((1, 1)), Some((3, 2)), Some((1, 4))] {
        for justify in alignments {
            for align in alignments {
                for (text, edges) in [
                    ("X", None),
                    ("XXXX XX", None),
                    ("", None),
                    ("XX", Some(BoxSizing::ContentBox)),
                    ("XXXX XX", Some(BoxSizing::BorderBox)),
                ] {
                    for column in [
                        Track::fixed(200),
                        Track::Breadth(crate::property::Breadth::Floor(
                            crate::property::Floor::Auto,
                        )),
                    ] {
                        let mut item = C::div().p(P::FontSize(10)).text(text);
                        if let Some(sizing) = edges {
                            item = item
                                .p(P::BoxSizing(sizing))
                                .p(P::PaddingLeft(Extent::Px(3)))
                                .p(P::PaddingTop(Extent::Px(5)))
                                .p(P::BorderRight(Border(2)));
                        }
                        if let Some((w, h)) = ratio {
                            item = item.p(P::AspectRatio(Ratio::new(w, h)));
                        }
                        if let Some(place) = justify {
                            item =
                                item.p(P::JustifySelf(JustifySelf::Justify(Justify::Position {
                                    place,
                                    safe: false,
                                })));
                        }
                        if let Some(place) = align {
                            item = item.p(P::AlignSelf(match place {
                                Place::Start => AlignSelf::Start,
                                Place::Center => AlignSelf::Center,
                                _ => AlignSelf::End,
                            }));
                        }
                        let auto = column != Track::fixed(200);
                        let root = C::div()
                            .p(P::Display(Display::Grid))
                            .p(P::Width(Size::Px(200)))
                            .p(P::GridColumns(Template::tracks(vec![column])))
                            .child(item);
                        out.push(control(
                            "grid-ratio",
                            format!(
                                "ratio {ratio:?} justify {justify:?} align {align:?} text {text:?} edges {edges:?} auto-column {auto}"
                            ),
                            root,
                        ));
                    }
                }
            }
        }
    }
    out
}

/// A static grid with padding and an absolutely positioned child with
/// automatic insets (CSS Grid §10, CSS Position 3 §3.5.2), nested and as the
/// layout root.
fn grid_static_position() -> Vec<Control> {
    let mut out = Vec::new();
    for position in [Position::Static, Position::Relative] {
        for job_root in [false, true] {
            for padding in [0u16, 10, 3] {
                for justify in [None, Some(Place::Center), Some(Place::End)] {
                    for placed in [false, true] {
                        let mut child = C::div()
                            .p(P::Position(Position::Absolute))
                            .p(P::Width(Size::Px(5)))
                            .p(P::Height(Size::Px(5)));
                        if placed {
                            child = child
                                .p(P::GridColumnStart(Line::line(2)))
                                .p(P::GridRowStart(Line::line(1)));
                        }
                        let mut grid = C::div()
                            .p(P::Display(Display::Grid))
                            .p(P::Position(position))
                            .p(P::Width(Size::Px(100)))
                            .p(P::Height(Size::Px(40)))
                            .p(P::PaddingLeft(Extent::Px(padding)))
                            .p(P::PaddingTop(Extent::Px(padding)))
                            .p(P::GridColumns(Template::tracks(vec![
                                Track::fixed(30),
                                Track::fixed(30),
                            ])))
                            .child(C::div().p(P::Height(Size::Px(7))))
                            .child(child);
                        if let Some(place) = justify {
                            grid =
                                grid.p(P::JustifyItems(Justify::Position { place, safe: false }));
                        }
                        let root = if job_root {
                            grid
                        } else {
                            C::div()
                                .p(P::Position(Position::Relative))
                                .p(P::PaddingLeft(Extent::Px(4)))
                                .child(grid)
                        };
                        out.push(Control {
                            family: "grid-static-position",
                            name: format!(
                                "{position:?} job-root {job_root} padding {padding} justify {justify:?} placed {placed}"
                            ),
                            root,
                            job_root,
                        });
                    }
                }
            }
        }
    }
    out
}

/// A zero-height or short flex container with relatively shifted children,
/// visible and scrolling (CSS Overflow 3 §2.2, CSS Position 3 §3.1).
fn flex_relative_overflow() -> Vec<Control> {
    let mut out = Vec::new();
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        for height in [0u16, 3] {
            for overflow in [Overflow::Visible, Overflow::Hidden] {
                for top in [-4i16, 0, 6] {
                    for padding in [0u16, 2] {
                        for child_height in [5u16, 0] {
                            let child = C::div()
                                .p(P::Position(Position::Relative))
                                .p(P::Top(Length::Px(top)))
                                .p(P::Width(Size::Px(8)))
                                .p(P::Height(Size::Px(child_height)))
                                .p(P::FlexShrink(Factor(0)));
                            let flex = C::div()
                                .p(P::Display(Display::Flex))
                                .p(P::FlexDirection(direction))
                                .p(P::Height(Size::Px(height)))
                                .p(P::PaddingBottom(Extent::Px(padding)))
                                .p(P::Overflow(overflow))
                                .child(child.clone())
                                .child(child.p(P::Height(Size::Px(child_height + 3))));
                            let root = C::div()
                                .p(P::Width(Size::Px(60)))
                                .p(P::Height(Size::Px(32)))
                                .p(P::Overflow(Overflow::Hidden))
                                .child(flex);
                            out.push(control(
                                "flex-relative-overflow",
                                format!(
                                    "{direction:?} height {height} {overflow:?} top {top} padding {padding} child {child_height}"
                                ),
                                root,
                            ));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Relative block-axis percentage insets (CSS Position 3 §3.1): against a
/// definite and an indefinite containing block height, in block, flex and
/// grid.
fn relative_percent() -> Vec<Control> {
    let mut out = Vec::new();
    for container in ["block", "flex", "column-flex", "grid"] {
        for definite in [false, true] {
            for inset in [
                P::Top(Length::Percent(10)),
                P::Bottom(Length::Percent(25)),
                P::Top(Length::Percent(-30)),
            ] {
                let mut root = C::div().p(P::Width(Size::Px(100)));
                if definite {
                    root = root.p(P::Height(Size::Px(80)));
                }
                root = match container {
                    "block" => root,
                    "flex" => root.p(P::Display(Display::Flex)),
                    "column-flex" => root
                        .p(P::Display(Display::Flex))
                        .p(P::FlexDirection(FlexDirection::Column)),
                    _ => root.p(P::Display(Display::Grid)),
                };
                let item = C::div()
                    .p(P::Position(Position::Relative))
                    .p(inset.clone())
                    .p(P::Height(Size::Px(10)))
                    .p(P::Width(Size::Px(10)));
                root = root.child(item).child(C::div().p(P::Height(Size::Px(30))));
                out.push(control(
                    "relative-percent",
                    format!("{container} definite {definite} {:?}", inset.declaration()),
                    root,
                ));
            }
        }
    }
    out
}

/// Flex alignment remainders (CSS Flexbox §8.1 to §8.4): each distribution
/// value and auto margins, free space in sixty-fourths, on every axis
/// direction.
fn flex_alignment() -> Vec<Control> {
    let mut out = Vec::new();
    let values = [
        JustifyContent::Center,
        JustifyContent::End,
        JustifyContent::SpaceBetween,
        JustifyContent::SpaceAround,
        JustifyContent::SpaceEvenly,
    ];
    for n in [2u32, 3, 4, 7] {
        for free in [1u32, 2, 3, 5, 63, 127, 645] {
            for direction in [FlexDirection::Row, FlexDirection::RowReverse] {
                for rtl in [false, true] {
                    for value in values.iter().map(Some).chain([None]) {
                        let width = n * 64 * 3 + free;
                        let mut root = C::div()
                            .p(P::Display(Display::Flex))
                            .p(P::FlexDirection(direction))
                            .p(P::Width(size(width)));
                        if rtl {
                            root = root.p(P::Direction(Direction::Rtl));
                        }
                        let mut item = C::div()
                            .p(P::Width(Size::Px(3)))
                            .p(P::Height(Size::Px(1)))
                            .p(P::FlexShrink(Factor(0)));
                        match value {
                            Some(v) => root = root.p(P::JustifyContent(*v)),
                            None => {
                                item = item
                                    .p(P::MarginLeft(Length::Auto))
                                    .p(P::MarginRight(Length::Auto))
                            }
                        }
                        root = root.children(vec![item; n as usize]);
                        out.push(control(
                            "flex-alignment",
                            format!(
                                "{n} items free {free}u {direction:?} rtl {rtl} {}",
                                value.map_or("auto margins".into(), |v| format!("{v:?}"))
                            ),
                            root,
                        ));
                    }
                }
            }
        }
    }
    // Centering with negative free space, and on the block axis.
    for overflow in [1u32, 3, 63, 129] {
        for direction in [
            FlexDirection::Row,
            FlexDirection::RowReverse,
            FlexDirection::Column,
            FlexDirection::ColumnReverse,
        ] {
            for rtl in [false, true] {
                let column = matches!(
                    direction,
                    FlexDirection::Column | FlexDirection::ColumnReverse
                );
                let extent = 3 * 64 * 2;
                let mut root = C::div()
                    .p(P::Display(Display::Flex))
                    .p(P::FlexDirection(direction))
                    .p(P::JustifyContent(JustifyContent::Center));
                root = if column {
                    root.p(P::Height(size(extent - overflow)))
                        .p(P::Width(Size::Px(10)))
                } else {
                    root.p(P::Width(size(extent - overflow)))
                };
                root = root.p(P::Direction(if rtl {
                    Direction::Rtl
                } else {
                    Direction::Ltr
                }));
                let item = C::div()
                    .p(P::Width(Size::Px(3)))
                    .p(P::Height(Size::Px(3)))
                    .p(P::FlexShrink(Factor(0)));
                let extra = C::div()
                    .p(P::Width(size(if column { 192 } else { 3 * 64 + 2 })))
                    .p(P::Height(size(if column { 3 * 64 + 2 } else { 192 })))
                    .p(P::FlexShrink(Factor(0)));
                let root = root.child(item).child(extra);
                out.push(control(
                    "flex-alignment",
                    format!("center overflow {overflow}u {direction:?} rtl {rtl}"),
                    root.clone(),
                ));
                let free = C::div()
                    .p(P::Display(Display::Flex))
                    .p(P::FlexDirection(direction))
                    .p(P::JustifyContent(JustifyContent::Center))
                    .p(if column {
                        P::Height(size(extent + overflow))
                    } else {
                        P::Width(size(extent + overflow))
                    })
                    .p(P::Direction(if rtl {
                        Direction::Rtl
                    } else {
                        Direction::Ltr
                    }))
                    .children(vec![
                        C::div()
                            .p(P::Width(Size::Px(3)))
                            .p(P::Height(Size::Px(3)))
                            .p(P::FlexShrink(Factor(0)));
                        2
                    ]);
                out.push(control(
                    "flex-alignment",
                    format!("center free {overflow}u {direction:?} rtl {rtl}"),
                    free,
                ));
            }
        }
    }
    // Cross-axis centering of items and of lines, wrapped and reversed.
    for free in [1u32, 3, 63] {
        for wrap in [FlexWrap::Nowrap, FlexWrap::Wrap, FlexWrap::WrapReverse] {
            for lines in [false, true] {
                let mut root = C::div()
                    .p(P::Display(Display::Flex))
                    .p(P::FlexWrap(wrap))
                    .p(P::Width(Size::Px(10)))
                    .p(P::Height(size(4 * 64 + free)))
                    .p(P::AlignItems(AlignItems::Center));
                if lines {
                    root = root.p(P::AlignContent(AlignContent::Center));
                }
                let item = C::div().p(P::Width(Size::Px(6))).p(P::Height(Size::Px(1)));
                let root = root.children([item.clone(), item.p(P::Height(Size::Px(2)))]);
                out.push(control(
                    "flex-alignment",
                    format!("cross center free {free}u {wrap:?} lines {lines}"),
                    root,
                ));
            }
        }
    }
    for free in [1u32, 2, 3, 63] {
        let root = C::div()
            .p(P::Display(Display::Flex))
            .p(P::FlexDirection(FlexDirection::Column))
            .p(P::Height(size(6 * 64 + free)))
            .p(P::AlignItems(AlignItems::Center))
            .p(P::JustifyContent(JustifyContent::SpaceAround))
            .children(vec![
                C::div()
                    .p(P::Height(Size::Px(3)))
                    .p(P::Width(Size::Px(1)));
                2
            ]);
        out.push(control(
            "flex-alignment",
            format!("column space-around free {free}u"),
            root,
        ));
    }
    out
}

/// A scrolling block's flow padding and a non-scrolling block's sizing
/// advances (CSS Overflow 3 §2.2): children wider or taller than the box,
/// zero-height wide children, margins past the end.
fn block_scroll_padding() -> Vec<Control> {
    let mut out = Vec::new();
    for overflow in [Overflow::Visible, Overflow::Hidden] {
        for padding in [0u16, 6] {
            for (cw, ch) in [(100u16, 0u16), (100, 10), (30, 90), (0, 0)] {
                for margin in [0i16, 9, -5] {
                    let child = C::div()
                        .p(P::Width(Size::Px(cw)))
                        .p(P::Height(Size::Px(ch)))
                        .p(P::MarginBottom(Length::Px(margin)))
                        .p(P::MarginRight(Length::Px(margin)));
                    let block = C::div()
                        .p(P::Width(Size::Px(70)))
                        .p(P::Height(Size::Px(40)))
                        .p(P::PaddingRight(Extent::Px(padding)))
                        .p(P::PaddingBottom(Extent::Px(padding)))
                        .p(P::Overflow(overflow))
                        .child(child);
                    let root = C::div()
                        .p(P::Width(Size::Px(80)))
                        .p(P::Overflow(Overflow::Hidden))
                        .child(block);
                    out.push(control(
                        "block-scroll-padding",
                        format!("{overflow:?} padding {padding} child {cw}x{ch} margin {margin}"),
                        root,
                    ));
                }
            }
        }
    }
    out
}

/// A scrolling box's reachable bounds (CSS Overflow 3 §2.2): overflow toward
/// the start in right-to-left, with padding and positioned descendants.
fn reachable_bounds() -> Vec<Control> {
    let mut out = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for padding in [0u16, 5] {
            for border in [0u16, 3] {
                for left in [-20i16, 0, 40] {
                    for positioned in [false, true] {
                        let mut child = C::div()
                            .p(P::Width(Size::Px(30)))
                            .p(P::Height(Size::Px(10)))
                            .p(P::Position(if positioned {
                                Position::Absolute
                            } else {
                                Position::Relative
                            }))
                            .p(P::Left(Length::Px(left)));
                        if positioned {
                            child = child.p(P::Top(Length::Px(2)));
                        }
                        let scroller = C::div()
                            .p(P::Direction(direction))
                            .p(P::Position(Position::Relative))
                            .p(P::Width(Size::Px(50)))
                            .p(P::Height(Size::Px(20)))
                            .p(P::PaddingLeft(Extent::Px(padding)))
                            .p(P::PaddingRight(Extent::Px(padding)))
                            .p(P::BorderLeft(Border(border)))
                            .p(P::Overflow(Overflow::Hidden))
                            .child(child);
                        let root = C::div()
                            .p(P::Width(Size::Px(90)))
                            .p(P::Overflow(Overflow::Hidden))
                            .child(scroller);
                        out.push(control(
                            "reachable-bounds",
                            format!(
                                "{direction:?} padding {padding} border {border} left {left} absolute {positioned}"
                            ),
                            root,
                        ));
                    }
                }
            }
        }
    }
    out
}
