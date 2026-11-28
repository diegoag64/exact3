use super::{
    inline::{browser_matches_capture, compare, matches_browser},
    leading::mixed,
};
use crate::{
    document::Node,
    property::{Property as P, Size},
};
use exact_layout::{Direction, OverflowWrap, TextAlign, WhiteSpace, WordBreak};

const ORDER: &str = "rtl-inline-order";
const PRE_WRAP: &str = "pre-wrap-line-end";
const JUSTIFY: &str = "justify-line-end";
const LONG_WORDS: &str = "long-word-wrap";
const LAST_SPACE: &str = "justify-last-space";

fn paragraph(text: &str, font: u16, width: u16) -> Node {
    Node {
        text: text.into(),
        ..Node::default()
    }
    .with(P::FontSize(font))
    .with(P::Width(Size::Units(width)))
}

pub(super) fn pre_wrap() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for align in [TextAlign::Start, TextAlign::End, TextAlign::Center] {
        for (font, text) in [(7, "    "), (23, "xx   "), (91, "x   \nx    ")] {
            for width in [font * 64 * 3 + 1, font * 64 * 5 - 1, font * 64 * 6 + 31] {
                for direction in [Direction::Ltr, Direction::Rtl] {
                    let root = paragraph(text, font, width)
                        .with(P::TextAlign(align))
                        .with(P::Direction(direction))
                        .with(P::WhiteSpace(WhiteSpace::PreWrap));
                    cases.push((
                        format!("{direction:?} {align:?} {font}px {width}u {text:?}"),
                        root,
                    ));
                }
            }
        }
    }
    cases
}

pub(super) fn justify() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (mode, text) in [
        (WhiteSpace::Normal, "xxxx xxxxx xxxx xxxx"),
        (WhiteSpace::Normal, "xxx"),
        (WhiteSpace::PreLine, "xx xx\nxxxx xxxxx"),
        (WhiteSpace::BreakSpaces, "xxx    xxx"),
        (WhiteSpace::BreakSpaces, "xx       xxxxx"),
    ] {
        for (font, width) in [(7, 3201), (23, 7455), (91, 30017)] {
            for direction in [Direction::Ltr, Direction::Rtl] {
                let root = paragraph(text, font, width)
                    .with(P::TextAlign(TextAlign::Justify))
                    .with(P::Direction(direction))
                    .with(P::WhiteSpace(mode));
                cases.push((
                    format!("{direction:?} {mode:?} {font}px {width}u {text:?}"),
                    root,
                ));
            }
        }
    }
    cases
}

pub(super) fn long_words() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for mode in [
        WhiteSpace::Normal,
        WhiteSpace::Nowrap,
        WhiteSpace::Pre,
        WhiteSpace::PreLine,
        WhiteSpace::PreWrap,
        WhiteSpace::BreakSpaces,
    ] {
        for word_break in [
            WordBreak::Normal,
            WordBreak::BreakAll,
            WordBreak::KeepAll,
            WordBreak::BreakWord,
        ] {
            for overflow in [
                OverflowWrap::Normal,
                OverflowWrap::Anywhere,
                OverflowWrap::BreakWord,
            ] {
                for (direction, font, width) in
                    [(Direction::Ltr, 7, 1823), (Direction::Rtl, 91, 11713)]
                {
                    let root = paragraph("xx xxxxxxx\nxx  xxxx x", font, width)
                        .with(P::Direction(direction))
                        .with(P::WhiteSpace(mode))
                        .with(P::WordBreak(word_break))
                        .with(P::OverflowWrap(overflow));
                    cases.push((
                        format!("{direction:?} {mode:?} {word_break:?} {overflow:?}"),
                        root,
                    ));
                }
            }
        }
    }
    cases
}

pub(super) fn last_space() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for (direction, font) in [(Direction::Ltr, 70), (Direction::Rtl, 67)] {
        for leading in [0, 1, 3] {
            for trailing in [1, 2, 5, 8] {
                for fitted in std::iter::once(1).chain((trailing > 1).then_some(trailing)) {
                    let text = format!("{}xx{}x", " ".repeat(leading), " ".repeat(trailing));
                    // The free space divides exactly into each set of eligible gaps here.
                    let gaps = (leading + fitted - 1).max(1) as u16;
                    let width = font * 64 * (leading + 2 + fitted) as u16 + 293 * gaps;
                    let root = paragraph(&text, font, width)
                        .with(P::Direction(direction))
                        .with(P::WhiteSpace(WhiteSpace::BreakSpaces))
                        .with(P::TextAlign(TextAlign::Justify));
                    cases.push((
                        format!("{direction:?} {leading} leading {trailing} trailing {fitted} fit"),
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
fn browser_justify_last_space_matches_its_capture() {
    browser_matches_capture(LAST_SPACE, &last_space());
}

#[test]
fn justify_last_space_matches_the_browser() {
    matches_browser(LAST_SPACE, &last_space());
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_long_word_wrap_matches_its_capture() {
    browser_matches_capture(LONG_WORDS, &long_words());
}

#[test]
fn long_word_wrap_matches_the_browser() {
    matches_browser(LONG_WORDS, &long_words());
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_wrap_and_justify_match_their_captures() {
    browser_matches_capture(PRE_WRAP, &pre_wrap());
    browser_matches_capture(JUSTIFY, &justify());
}

#[test]
fn pre_wrap_line_end_matches_the_browser() {
    matches_browser(PRE_WRAP, &pre_wrap());
}

#[test]
fn justify_line_end_matches_the_browser() {
    matches_browser(JUSTIFY, &justify());
}

#[test]
fn seeded_wrapping_rectangles_are_refused() {
    for (family, cases) in [
        (PRE_WRAP, pre_wrap()),
        (JUSTIFY, justify()),
        (LONG_WORDS, long_words()),
        (LAST_SPACE, last_space()),
    ] {
        let differences = compare(family, &cases, |frames| {
            frames[0].as_mut().unwrap().text.as_mut().unwrap()[0][0] += 32;
        });
        assert_eq!(differences.len(), cases.len());
        assert!(differences
            .iter()
            .all(|(_, result)| { result.difference.is_some_and(|d| d.edge == "line-x") }));
    }
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_rtl_inline_order_matches_its_capture() {
    browser_matches_capture(ORDER, &mixed(Direction::Rtl));
}

#[test]
fn rtl_inline_order_matches_the_browser() {
    matches_browser(ORDER, &mixed(Direction::Rtl));
}

#[test]
fn seeded_rtl_inline_order_is_refused() {
    let cases = mixed(Direction::Rtl);
    let differences = compare(ORDER, &cases, |frames| {
        frames[1].as_mut().unwrap().pieces.as_mut().unwrap()[0][0] -= 64;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences
        .iter()
        .all(|(_, result)| { result.difference.is_some_and(|d| d.edge == "piece-x") }));
}
