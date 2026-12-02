use crate::{
    bidi::Paragraph,
    items::{Flow, ItemKind},
};
use exact_layout::{
    BidiLevel, Direction, FontId, LayoutUnit, NodeKey, Shaper, TextStyle, VerticalAlign,
};
use exact_text_tables::{bidi_bracket, script, script_extensions, BidiBracketType, Script};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub bytes: Range<usize>,
    pub level: BidiLevel,
    pub script: Script,
    pub font: FontId,
    pub style: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Itemization {
    pub runs: Vec<Run>,
    pub committed_through: usize,
    pub edges: Vec<Edge>,
    pub boxes: Vec<InlineBox>,
    /// Innermost box containing each scalar. Parent links share nested stacks.
    pub contexts: Vec<Option<usize>>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBox {
    pub parent: Option<usize>,
    pub node: NodeKey,
    pub align: VerticalAlign,
    pub style: usize,
    pub direction: Direction,
    pub cells: Range<usize>,
    pub boundaries: [bool; 2],
    /// Advance of the inline-axis edges, before and after the box's contents.
    pub edges: [InlineEdge; 2],
    /// The box generates no rectangle of its own (`paint_only`).
    pub culled: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InlineEdge {
    pub decoration: LayoutUnit,
    pub margin: LayoutUnit,
}
impl InlineEdge {
    pub fn advance(self) -> f64 {
        self.decoration.to_f64() + self.margin.to_f64()
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub byte: usize,
    pub start: bool,
    pub width: f64,
    pub split: bool,
}

fn specific(s: Script) -> bool {
    !matches!(s, Script::Common | Script::Inherited | Script::Unknown)
}
async fn scripts(flow: &Flow, work: &mut crate::work::Work) -> (Vec<Script>, usize) {
    let mut out = crate::work::filled(work, Script::Common, flow.cells.len()).await;
    let mut open = vec![];
    let mut choices: Vec<Script> = vec![];
    let mut start = 0;
    let mut committed = 0;
    for (i, c) in flow.cells.iter().enumerate() {
        charge!(work);
        let mut allowed = script_extensions(c.ch)
            .iter()
            .copied()
            .filter(|s| specific(*s))
            .collect::<Vec<_>>();
        if let Some((partner, kind)) = bidi_bracket(c.ch) {
            match kind {
                BidiBracketType::Open => open.push((partner, i)),
                BidiBracketType::Close => {
                    if let Some(j) = open.iter().rposition(|&(p, _)| p == c.ch) {
                        let k = open[j].1;
                        open.truncate(j);
                        if k < start && specific(out[k]) {
                            allowed = vec![out[k]]
                        }
                    }
                }
            }
        }
        if allowed.is_empty() {
            continue;
        }
        if choices.is_empty() {
            choices = allowed
        } else {
            let joint: Vec<_> = choices
                .iter()
                .copied()
                .filter(|s| allowed.contains(s))
                .collect();
            if joint.is_empty() {
                out[start..i].fill(choices[0]);
                start = i;
                choices = allowed
            } else {
                choices = joint
            }
        }
        if specific(script(c.ch)) {
            committed = flow.byte(i + 1)
        }
    }
    out[start..].fill(choices.first().copied().unwrap_or(Script::Common));
    (out, committed)
}
fn same_metrics(a: &TextStyle, b: &TextStyle) -> bool {
    a.font == b.font
        && a.lang == b.lang
        && a.letter_spacing == b.letter_spacing
        && a.word_spacing == b.word_spacing
        && a.vertical_align == b.vertical_align
}
/// A cell that is a run of its own. An undecorated empty inline box is not:
/// its paint position is invisible to shaping, so a run (and a ligature)
/// continues across it.
fn special(kind: &ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::AtomicInline { .. }
            | ItemKind::EmptyInline { decorated: true }
            | ItemKind::Tab
            | ItemKind::ForcedBreak
    )
}
async fn edges(flow: &Flow, work: &mut crate::work::Work) -> Vec<Edge> {
    let mut stack = vec![];
    let mut edges = vec![];
    for e in &flow.edges {
        charge!(work);
        let (start, parts, mut split) = match e.kind {
            ItemKind::InlineBoxStart {
                padding_start,
                border_start,
                margin_start,
                vertical_align,
                ..
            } => (
                true,
                [padding_start, border_start, margin_start],
                vertical_align != VerticalAlign::Baseline,
            ),
            ItemKind::InlineBoxEnd {
                padding_end,
                border_end,
                margin_end,
                ..
            } => (false, [padding_end, border_end, margin_end], false),
            _ => continue,
        };
        split |= parts.iter().any(|&w| w != LayoutUnit::ZERO);
        if start {
            stack.push(edges.len())
        } else if let Some(j) = stack.pop() {
            let opener: &mut Edge = &mut edges[j];
            split |= opener.split;
            opener.split = split
        }
        edges.push(Edge {
            byte: e.bytes.start,
            start,
            width: parts.into_iter().map(LayoutUnit::to_f64).sum(),
            split,
        });
    }
    edges
}
pub fn itemize(
    flow: &Flow,
    styles: &[TextStyle],
    bidi: &Paragraph,
    shaper: &mut dyn Shaper,
) -> Itemization {
    crate::work::finish(itemize_steps(
        flow,
        styles,
        bidi,
        shaper,
        &mut Default::default(),
    ))
}
pub(crate) async fn itemize_steps(
    flow: &Flow,
    styles: &[TextStyle],
    bidi: &Paragraph,
    shaper: &mut dyn Shaper,
    work: &mut crate::work::Work,
) -> Itemization {
    let (scripts, committed_through) = scripts(flow, work).await;
    let edges = edges(flow, work).await;
    let mut splits = Vec::with_capacity(edges.len());
    for edge in &edges {
        charge!(work);
        if edge.split {
            splits.push(edge.byte);
        }
    }
    let mut boxes = crate::work::Parts::<InlineBox>::default();
    // The table has a place for each cell from the start, so a box's cells move none.
    let mut contexts = Vec::with_capacity(flow.cells.len());
    let mut active = None;
    for edge in &flow.edges {
        charge!(work);
        let at = flow.index(edge.bytes.start);
        crate::work::grow(work, &mut contexts, active, at).await;
        match edge.kind {
            ItemKind::InlineBoxStart {
                node,
                direction,
                continuation,
                vertical_align,
                padding_start,
                border_start,
                margin_start,
                paint_only,
                ..
            } => {
                let key = boxes.len();
                boxes.push(InlineBox {
                    culled: paint_only,
                    parent: active,
                    node,
                    align: vertical_align,
                    style: edge.style,
                    direction,
                    cells: at..flow.cells.len(),
                    boundaries: [!continuation, false],
                    edges: [
                        InlineEdge {
                            decoration: padding_start + border_start,
                            margin: margin_start,
                        },
                        InlineEdge::default(),
                    ],
                });
                active = Some(key)
            }
            ItemKind::InlineBoxEnd {
                padding_end,
                border_end,
                margin_end,
                ..
            } => {
                if let Some(i) = active {
                    let bx = boxes.get_mut(i);
                    bx.cells.end = at;
                    bx.boundaries[1] = true;
                    bx.edges[1] = InlineEdge {
                        decoration: padding_end + border_end,
                        margin: margin_end,
                    };
                    active = bx.parent;
                }
            }
            _ => (),
        }
    }
    crate::work::grow(work, &mut contexts, active, flow.cells.len()).await;
    let boxes = boxes.gather(work).await;
    let mut runs = crate::work::Parts::default();
    // Removed format characters belong to the surrounding shaping run. In
    // particular, a discretionary hyphen inside a joining word stays invisible.
    let mut preceding = bidi.base;
    let levels = crate::work::collect(
        work,
        bidi.levels.iter().map(|level| {
            preceding = level.unwrap_or(preceding);
            preceding
        }),
    )
    .await;
    let mut i = 0;
    while i < flow.cells.len() {
        charge!(work);
        let start = i;
        let c = &flow.cells[i];
        let style = &styles[c.style];
        let level = BidiLevel(levels[i]);
        i += 1;
        while i < flow.cells.len() {
            charge!(work);
            let next = &flow.cells[i];
            if special(&c.kind)
                || special(&next.kind)
                || scripts[start] != scripts[i]
                || levels[i] != level.0
                || !same_metrics(style, &styles[next.style])
                || splits.binary_search(&next.byte).is_ok()
            {
                break;
            }
            i += 1;
        }
        let bytes = c.byte..flow.byte(i);
        let s = &flow.text[bytes.clone()];
        let fonts = shaper.fallback(s, &style.font, style.lang);
        let clusters = if fonts.len() > 1 {
            Some(crate::grapheme::boundary_steps(s, i - start, work).await)
        } else {
            None
        };
        let mut consumed = 0;
        for (range, font) in fonts {
            charge!(work);
            assert!(
                range.start == consumed && range.start < range.end && s.is_char_boundary(range.end),
                "invalid fallback range"
            );
            assert!(
                clusters
                    .as_ref()
                    .is_none_or(|bounds| bounds.binary_search(&range.end).is_ok()),
                "fallback split a grapheme"
            );
            consumed = range.end;
            runs.push(Run {
                bytes: bytes.start + range.start..bytes.start + range.end,
                level,
                font,
                script: scripts[start],
                style: c.style,
            });
        }
        assert_eq!(consumed, s.len(), "font fallback left text uncovered");
    }
    Itemization {
        runs: runs.gather(work).await,
        committed_through,
        edges,
        boxes,
        contexts,
    }
}
