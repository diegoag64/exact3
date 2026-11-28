//! A flex or grid scroll container's content alignment does not open its start
//! side: an overflowing line or item placed before the scrollport's start
//! edge by `justify-content` or `align-content` is unreachable, and the
//! scrollable area runs from the start edge to the farthest end (the pinned
//! browser). Rows and columns, each direction, centred and end-packed main
//! axes, wrapped lines packed in the cross axis, a grid's tracks packed in
//! both axes, and content one unit, a pixel and many pixels past the port.
use super::{
    read::read,
    tests::{browser_captures, captures_for, ledger_for},
    Control, C,
};
use crate::property::{Breadth, Extent, Factor, Property as P, Size, Template, Track};
use exact_layout::{
    AlignContent, Direction, Display, FlexDirection, FlexWrap, JustifyContent, Overflow,
};

const FILE: &str = "controls-scroll-content-alignment.tsv";

fn cases() -> Vec<Control> {
    let mut out = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for flow in [
            FlexDirection::Row,
            FlexDirection::Column,
            FlexDirection::RowReverse,
            FlexDirection::ColumnReverse,
        ] {
            for justify in [
                JustifyContent::Center,
                JustifyContent::FlexEnd,
                JustifyContent::End,
                JustifyContent::SpaceAround,
                JustifyContent::Start,
                JustifyContent::SpaceBetween,
                JustifyContent::SpaceEvenly,
            ] {
                for over in [1u16, 64, 2_877] {
                    let row = matches!(flow, FlexDirection::Row | FlexDirection::RowReverse);
                    let (main, cross) = (5_000 + over, 1_280u16);
                    let item = C::div()
                        .p(P::Width(Size::Units(if row { main } else { cross })))
                        .p(P::Height(Size::Units(if row { cross } else { main })))
                        .p(P::FlexShrink(Factor(0)));
                    let scroller = C::div()
                        .p(P::Display(Display::Flex))
                        .p(P::Direction(direction))
                        .p(P::FlexDirection(flow))
                        .p(P::JustifyContent(justify))
                        .p(P::Overflow(Overflow::Auto))
                        .p(P::Width(Size::Px(78)))
                        .p(P::Height(Size::Px(78)))
                        .child(item);
                    let root = C::div().child(scroller);
                    out.push(Control {
                        family: "scroll-content-alignment",
                        name: format!("{direction:?} {flow:?} {justify:?} {over}u over"),
                        root,
                        job_root: false,
                    });
                }
            }
        }
        for align in [
            AlignContent::Center,
            AlignContent::FlexEnd,
            AlignContent::SpaceAround,
        ] {
            for over in [1u16, 64, 2_877] {
                let item = |width| {
                    C::div()
                        .p(P::Width(Size::Px(width)))
                        .p(P::Height(Size::Units((5_000 + over) / 2)))
                        .p(P::FlexShrink(Factor(0)))
                };
                for (wrap, name) in [
                    (FlexWrap::Wrap, "wrap"),
                    (FlexWrap::WrapReverse, "wrap-reverse"),
                ] {
                    let scroller = C::div()
                        .p(P::Display(Display::Flex))
                        .p(P::Direction(direction))
                        .p(P::FlexWrap(wrap))
                        .p(P::AlignContent(align))
                        .p(P::Overflow(Overflow::Auto))
                        .p(P::Width(Size::Px(78)))
                        .p(P::Height(Size::Px(78)))
                        .children([item(50), item(50)]);
                    let root = C::div().child(scroller);
                    out.push(Control {
                        family: "scroll-content-alignment",
                        name: format!("{direction:?} {name} {align:?} {over}u over"),
                        root,
                        job_root: false,
                    });
                }
            }
        }
        for justify in [
            JustifyContent::Center,
            JustifyContent::End,
            JustifyContent::FlexEnd,
        ] {
            for over in [1u16, 64, 2_877] {
                let track = Track::Breadth(Breadth::length(Extent::Units(5_000 + over)));
                let scroller = C::div()
                    .p(P::Display(Display::Grid))
                    .p(P::Direction(direction))
                    .p(P::GridColumns(Template::tracks(vec![track])))
                    .p(P::GridRows(Template::tracks(vec![track])))
                    .p(P::JustifyContent(justify))
                    .p(P::AlignContent(match justify {
                        JustifyContent::Center => AlignContent::Center,
                        JustifyContent::End => AlignContent::End,
                        _ => AlignContent::FlexEnd,
                    }))
                    .p(P::Overflow(Overflow::Auto))
                    .p(P::Width(Size::Px(78)))
                    .p(P::Height(Size::Px(78)))
                    .child(C::div());
                let root = C::div().child(scroller);
                out.push(Control {
                    family: "scroll-content-alignment",
                    name: format!("{direction:?} grid {justify:?} {over}u over"),
                    root,
                    job_root: false,
                });
            }
        }
    }
    for nested in [false, true] {
        let item = C::div()
            .p(P::Width(Size::Px(140)))
            .p(P::MarginLeft(crate::property::Length::Px(-12)))
            .p(P::FlexShrink(Factor(0)));
        let scroller = C::div()
            .p(P::Display(Display::Flex))
            .p(P::Overflow(Overflow::Auto))
            .p(P::Width(Size::Px(78)))
            .p(P::Height(Size::Px(40)))
            .p(P::JustifyContent(JustifyContent::Center))
            .p(P::Position(exact_layout::Position::Relative))
            .child(item);
        let root = if nested {
            C::div()
                .p(P::Overflow(Overflow::Auto))
                .p(P::Width(Size::Px(55)))
                .child(scroller)
        } else {
            C::div().child(scroller)
        };
        out.push(Control {
            family: "scroll-content-alignment",
            name: format!("positioned negative margin nested {nested}"),
            root,
            job_root: false,
        });
    }
    out
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_scroll_content_alignment_matches_its_capture() {
    browser_captures(FILE, &cases());
}

/// Seed: a reading that opens the scroller's start side as far as its
/// content (the flex scroll axes before this rule) differs on the controls
/// whose content passes the start edge by a pixel or more.
#[test]
fn scroll_content_alignment_matches_the_browser() {
    let cases = cases();
    let stored = captures_for(FILE);
    let readings: Vec<_> = cases.iter().map(read).collect();
    let actual = ledger_for(&cases, &readings, &stored);
    assert_eq!(
        actual,
        format!(
            "# family\tcontrols\tdiffering\n# scroll-content-alignment\t{}\t0\n",
            cases.len()
        )
    );
    let opened: Vec<_> = readings
        .into_iter()
        .map(|reading| {
            let mut frames = reading?;
            let scroller = frames[1].clone().unwrap();
            let [x, y, w, h] = scroller.rect;
            let items: Vec<_> = frames[2..].iter().flatten().map(|f| f.rect).collect();
            for [ix, iy, iw, ih] in items {
                for (axis, (start, end, origin, size)) in [(ix, ix + iw, x, w), (iy, iy + ih, y, h)]
                    .into_iter()
                    .enumerate()
                {
                    let low = (start - origin).min(0);
                    let high = (end - origin).max(size);
                    let extent = crate::engine::browser_pixels(high - low);
                    let frame = frames[1].as_mut().unwrap();
                    frame.scroll[axis] = frame.scroll[axis].max(extent);
                }
            }
            Ok(frames)
        })
        .collect();
    let seeded = ledger_for(&cases, &opened, &stored);
    let refused = seeded.lines().skip(2).count();
    println!(
        "an opened start side differs on {refused} of {} controls",
        cases.len()
    );
    assert!(refused >= 36, "{seeded}");
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_scroll_alignment_reaches_both_endpoints() {
    use std::path::Path;
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../parity/attribution.mjs");
    let mut browser = super::client::Client::start_with(&script, &["--scroll-controls"]).unwrap();
    let cases = cases();
    let mut differences = Vec::new();
    let mut shifted = 0;
    for chunk in cases.chunks(32) {
        let pages = chunk
            .iter()
            .map(|c| c.root.browser_html())
            .collect::<Vec<_>>();
        let captures = browser.intervals(&pages).unwrap();
        assert_eq!(captures.len(), chunk.len());
        for (control, captured) in chunk.iter().zip(captures) {
            let (_, actual) =
                super::read::layout(control, exact_layout_flex::flex_factory).unwrap();
            if actual != captured {
                differences.push(format!(
                    "{}: {actual:?}, browser {captured:?}",
                    control.name
                ));
            }
            // Shift a reachable interval while keeping its extent.
            let mut seed = actual;
            let interval = seed.iter_mut().flatten().next().unwrap();
            interval[0] -= 1;
            interval[2] -= 1;
            shifted += usize::from(seed != captured);
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    assert_eq!(shifted, cases.len());
}
