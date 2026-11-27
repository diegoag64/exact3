use super::*;
use crate::{
    grapheme,
    items::{Flow, ItemKind},
    whitespace::wraps,
};
use exact_layout::{
    Lang, LineBreak, OverflowWrap, Segmentation, Shaper, TextStyle, WhiteSpace, WordBreak,
};
#[derive(Clone, Copy, Debug, Default)]
pub struct CssLineBreakConfig {
    pub white_space: WhiteSpace,
    pub line_break: LineBreak,
    pub word_break: WordBreak,
    pub overflow_wrap: OverflowWrap,
    pub lang: Lang,
}
impl From<&TextStyle> for CssLineBreakConfig {
    fn from(s: &TextStyle) -> Self {
        Self {
            white_space: if s.text_wrap == exact_layout::TextWrap::Nowrap {
                WhiteSpace::Nowrap
            } else {
                s.white_space
            },
            line_break: s.line_break,
            word_break: s.word_break,
            overflow_wrap: s.overflow_wrap,
            lang: s.lang,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BreakKind {
    Soft,
    Forced,
    Emergency,
    End,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CssBreak {
    pub byte: usize,
    pub kind: BreakKind,
    pub after_lookahead: BreakState,
    pub state: BreakState,
}
pub fn css_breaks(
    text: &str,
    config: CssLineBreakConfig,
    shaper: &mut dyn Shaper,
) -> Vec<CssBreak> {
    let words = if text.chars().any(|c| line_break_class(c) == SA) {
        shaper.word_boundaries(text, config.lang)
    } else {
        None
    };
    tailored(text, config, words.as_ref().map_or(&[], |w| &w.boundaries))
}
pub(crate) fn for_flow(
    flow: &Flow,
    styles: &[TextStyle],
    shaper: &mut dyn Shaper,
    clusters: &[usize],
    state: BreakState,
) -> (Vec<CssBreak>, Vec<Segmentation>) {
    if !flow.has_empty_inline {
        return breaks_in_flow(flow, styles, shaper, clusters, state);
    }

    let BreakInput {
        visible, original, ..
    } = project_break_input(flow);
    let clusters = grapheme::boundaries(&visible.text);
    let (mut breaks, mut words) = breaks_in_flow(&visible, styles, shaper, &clusters, state);
    let map = |byte| original[visible.index(byte)];
    for b in &mut breaks {
        b.byte = if b.kind == BreakKind::Forced {
            let previous = visible.index(b.byte) - 1;
            original[previous] + visible.cells[previous].ch.len_utf8()
        } else {
            map(b.byte)
        };
    }
    for segmentation in &mut words {
        for byte in &mut segmentation.boundaries {
            *byte = map(*byte);
        }
    }
    if breaks.last().is_none_or(|b| b.byte < flow.text.len()) {
        let state = breaks.last().map_or(state, |b| b.after_lookahead);
        breaks.push(CssBreak {
            byte: flow.text.len(),
            kind: BreakKind::End,
            after_lookahead: state,
            state,
        });
    }
    (breaks, words)
}

struct BreakInput {
    visible: Flow,
    original: Vec<usize>,
    #[cfg(test)]
    cells_visited: usize,
}

fn project_break_input(flow: &Flow) -> BreakInput {
    // Empty inline boxes need a paint position and occupy no character in
    // line breaking. Keep the original byte for each retained scalar.
    let mut input = BreakInput {
        visible: Flow::default(),
        original: Vec::with_capacity(flow.cells.len() + 1),
        #[cfg(test)]
        cells_visited: 0,
    };
    for cell in &flow.cells {
        #[cfg(test)]
        {
            input.cells_visited += 1;
        }
        if !matches!(cell.kind, ItemKind::EmptyInline { .. }) {
            input.visible.push_cell(cell.clone());
            input.original.push(cell.byte);
        }
    }
    input.original.push(flow.text.len());
    input
}

#[cfg(test)]
#[test]
fn projecting_break_input_visits_each_cell_once() {
    use crate::items::Cell;
    use std::time::Instant;

    for cells in [64, 512] {
        let mut flow = Flow::default();
        for index in 0..cells {
            let empty = index % 2 == 1;
            flow.push_cell(Cell {
                byte: 0,
                source: index..index + 1,
                ch: if empty { '\u{2060}' } else { 'a' },
                style: 0,
                kind: if empty {
                    ItemKind::EmptyInline { decorated: false }
                } else {
                    ItemKind::Text
                },
            });
        }
        for seed in [false, true] {
            let start = Instant::now();
            let input = project_break_input(&flow);
            let repeated = if seed {
                project_break_input(&flow).cells_visited
            } else {
                0
            };
            let visits = input.cells_visited + repeated;
            println!(
                "{cells} cells, seed {seed}, {visits} visits in {:?}",
                start.elapsed()
            );
            assert_eq!(input.visible.text.len(), cells / 2);
            assert_eq!(visits <= cells, !seed);
        }
    }
}

fn breaks_in_flow(
    flow: &Flow,
    styles: &[TextStyle],
    shaper: &mut dyn Shaper,
    clusters: &[usize],
    state: BreakState,
) -> (Vec<CssBreak>, Vec<Segmentation>) {
    let mut recorded = vec![];
    let mut words = vec![];
    let mut start = 0;
    while start < flow.cells.len() {
        let lang = styles[flow.cells[start].style].lang;
        let mut end = start;
        let mut sa = false;
        while end < flow.cells.len() && styles[flow.cells[end].style].lang == lang {
            sa |= line_break_class(flow.cells[end].ch) == SA;
            end += 1;
        }
        let byte = flow.byte(start);
        if let Some(mut seg) = sa
            .then(|| shaper.word_boundaries(&flow.text[byte..flow.byte(end)], lang))
            .flatten()
        {
            for b in &mut seg.boundaries {
                *b += byte
            }
            words.extend_from_slice(&seg.boundaries);
            recorded.push(seg)
        }
        start = end;
    }
    let config = |byte| CssLineBreakConfig::from(&styles[flow.cells[flow.index(byte)].style]);
    (
        tailored_from(&flow.text, config, clusters, &words, state),
        recorded,
    )
}
pub fn tailored(text: &str, config: CssLineBreakConfig, words: &[usize]) -> Vec<CssBreak> {
    tailored_from(
        text,
        |_| config,
        &grapheme::boundaries(text),
        words,
        BreakState::default(),
    )
}
fn tailored_from(
    text: &str,
    at: impl Fn(usize) -> CssLineBreakConfig,
    clusters: &[usize],
    words: &[usize],
    mut state: BreakState,
) -> Vec<CssBreak> {
    let tokens = tokens(text, |i| {
        matches!(at(i).line_break, LineBreak::Strict | LineBreak::Normal)
    });
    let mut out = vec![];
    let mut i = 0;
    for byte in clusters.iter().copied().filter(|&b| b != 0) {
        while tokens.get(i).is_some_and(|p| p.0 < byte) {
            state.push(tokens[i].1);
            i += 1
        }
        let before = text[..byte].chars().next_back().unwrap();
        let config = at(byte - before.len_utf8());
        let a = line_break_class(before);
        let kind = if mandatory(a) {
            BreakKind::Forced
        } else if byte == text.len() {
            BreakKind::End
        } else if !wraps(config.white_space) {
            continue;
        } else {
            let after = text[byte..].chars().next().unwrap();
            let b = line_break_class(after);
            let uax = tokens.get(i).is_some_and(|&(pos, t)| {
                pos == byte
                    && state.allows(
                        t,
                        tokens.get(i + 1).map(|p| p.1),
                        tokens.get(i + 2).map(|p| p.1),
                    )
            });
            let word = |c| matches!(c, AL | AI | HL | NU | ID | CJ | JL | JV | JT | H2 | H3 | SA);
            let cjk = matches!(
                exact_text_tables::script(before),
                exact_text_tables::Script::Han
                    | exact_text_tables::Script::Hiragana
                    | exact_text_tables::Script::Katakana
            );
            let loose = config.line_break == LineBreak::Loose;
            let specific = match after {
                '〜' | '゠' => Some(cjk && !matches!(config.line_break, LineBreak::Strict)),
                '‐' | '–' => {
                    Some(loose && (a == ID || config.word_break == WordBreak::BreakAll && word(a)))
                }
                '々' | '〻' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ' => Some(loose),
                '・' | '：' | '；' | '･' | '‼' | '⁇' | '⁈' | '⁉' | '！' | '？' => {
                    Some(loose && cjk)
                }
                _ if a == IN && b == IN => Some(loose),
                _ if b == PO
                    && matches!(east_asian_width(after), Width::A | Width::W | Width::F) =>
                {
                    Some(loose && cjk)
                }
                _ => None,
            };
            let soft = if mandatory(b) {
                false
            } else if config.line_break == LineBreak::Anywhere
                || config.white_space == WhiteSpace::BreakSpaces && matches!(before, ' ' | '\t')
            {
                true
            } else if matches!(after, ' ' | '\t') {
                false
            } else if matches!(before, ' ' | '\t' | '\u{ad}') {
                true
            } else if a == SA && b == SA && config.word_break != WordBreak::BreakAll {
                words.binary_search(&byte).is_ok()
            } else if config.word_break == WordBreak::KeepAll
                && word(state.last.unwrap().class)
                && word(b)
            {
                false
            } else if config.word_break == WordBreak::BreakAll
                && word(state.last.unwrap().class)
                && word(b)
            {
                true
            } else if config.line_break != LineBreak::Auto && specific.is_some() {
                specific.unwrap_or(false)
            } else if before == '/' && after.is_ascii_alphanumeric()
                || before.is_ascii_punctuation() && after == '>'
            {
                false
            } else if before == '-' && after.is_ascii_digit() {
                text[..byte - 1]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
            } else {
                uax
            };
            if soft {
                BreakKind::Soft
            } else if (config.word_break == WordBreak::BreakWord
                || config.overflow_wrap != OverflowWrap::Normal)
                && !mandatory(b)
            {
                BreakKind::Emergency
            } else {
                continue;
            }
        };
        let mut after_lookahead = state;
        if let Some(&(offset, t)) = tokens.get(i) {
            if offset == byte {
                after_lookahead.push(t)
            }
        }
        out.push(CssBreak {
            byte,
            kind,
            state,
            after_lookahead,
        })
    }
    out
}
