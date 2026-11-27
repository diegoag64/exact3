use super::*;
use exact_text::lines::{Line, Prepared};
use std::collections::HashMap;
fn range(bytes: &mut Vec<u8>, r: &std::ops::Range<usize>) {
    for n in [r.start, r.end] {
        bytes.extend((n as u64).to_le_bytes())
    }
}
pub(super) struct LineOutput {
    line: Line,
    offset: LayoutPoint,
    glyph: usize,
    atomic: usize,
    /// The line's inline content area, top and bottom from the line box's
    /// top, measured from the engine's baselines.
    block_extent: [U; 2],
    font_edges: Option<(usize, [U; 2])>,
    /// The next flow cell to visit, and the end of the line's cells.
    cells: [usize; 2],
    /// The browser's baseline: the largest ascent plus floored ascent-side
    /// half-leading over the strut and the line's baseline-aligned boxes.
    floored_baseline: Option<U>,
    /// The last style visited: its floored baseline, and the extent from the
    /// baseline that a glyphless or padded cell of it contributes.
    floor_cache: Option<(usize, U, [U; 2])>,
}

/// A style's ascent and descent, and its ascent plus the ascent-side
/// half-leading floored to a whole pixel (CSS Inline 3 §5; the pinned
/// browser's content-area controls).
fn font_extents(
    style: &TextStyle,
    shaper: &mut impl Shaper,
) -> Result<([U; 2], U), UnitDiagnostic> {
    let metrics = shaper.metrics(style.font.font);
    let ascent = f64::from(metrics.ascent);
    let descent = f64::from(metrics.descent);
    let half_leading = style
        .line_height
        .map_or(f64::from(metrics.line_gap), |height| {
            height.to_f64() - ascent - descent
        })
        / 2.;
    Ok((
        [
            U::saturating_from_f64(-ascent, Rounding::Floor)?,
            U::saturating_from_f64(descent, Rounding::Ceil)?,
        ],
        U::saturating_from_f64(ascent + half_leading.floor(), Rounding::Floor)?,
    ))
}
impl LineOutput {
    pub fn new(f: &mut BlockFrame, line: Line, mut offset: LayoutPoint, inline_shift: U) -> Self {
        f.adjoins = false;
        f.has_content = true;
        f.pending = MarginStrut::default();
        f.cursor = LayoutSum::ZERO
            .add_unit(offset.y)
            .add_unit(line.block)
            .add_unit(line.height);
        f.width = f.width.max(line.origin + line.used + inline_shift);
        offset.x = offset.x + inline_shift;
        f.baseline(
            Some(line.baseline),
            Some(line.baseline),
            offset.y + line.block,
        );
        let bytes = &mut f.lines;
        range(bytes, &line.bytes);
        range(bytes, &line.source);
        for (i, n) in [
            offset.x + line.origin,
            offset.y + line.block,
            line.height,
            line.baseline,
            line.used,
        ]
        .into_iter()
        .enumerate()
        {
            if i == 1 {
                f.alignment.coordinate(bytes.len());
            }
            bytes.extend(n.raw().to_le_bytes())
        }
        bytes.push(line.forced.into());
        bytes.extend((line.glyphs.len() as u64).to_le_bytes());

        Self {
            block_extent: [U::MAX, U::MIN],
            font_edges: None,
            cells: [usize::MAX; 2],
            floored_baseline: None,
            floor_cache: None,
            line,
            offset,
            glyph: 0,
            atomic: 0,
        }
    }

    fn publish_overflow(&self, f: &mut BlockFrame, ctx: &StepContext<'_>) {
        // CSS Overflow 3 §2.2 and CSS Inline 3 §5: the line box and its
        // inline content area contribute separately. End padding follows flow.
        let top = self.offset.y + self.line.block;
        // Content areas hang from the browser's baseline, not the engine's.
        let shift = self
            .floored_baseline
            .map_or(Z, |baseline| baseline - self.line.baseline);
        let extent = if self.block_extent[0] <= self.block_extent[1] {
            [
                (self.block_extent[0] + shift).min(Z),
                (self.block_extent[1] + shift).max(self.line.height),
            ]
        } else {
            [Z, self.line.height]
        };
        let start = top + extent[0];
        let padding = f
            .scroll_content
            .is_some()
            .then_some(f.metrics.padding.bottom)
            .unwrap_or(Z);
        let end = top + extent[1].max(self.line.height + padding);
        let left = self.offset.x + self.line.origin;
        if f.scroll_content.is_none() {
            f.include_overflow(
                LayoutRect {
                    x: left,
                    y: start,
                    width: self.line.used,
                    height: end - start,
                },
                LayoutPoint::default(),
            );
        }
        if let Some(scroll) = &mut f.scroll_content {
            scroll.include_flow(
                point(left, start),
                LayoutSize {
                    width: self.line.used,
                    height: end - start,
                },
                LayoutSides::default(),
                LayoutSides {
                    bottom: Z,
                    ..f.metrics.padding
                },
                ctx.tree.style(ctx.node).writing.reversed_physical_axes(),
            );
        }
    }

    /// At most 128 of the line's flow cells a call: each baseline-aligned
    /// style's floored baseline, and the content area of a tab, which emits
    /// no glyph. The strut takes part before the first cell.
    fn visit_cells(
        &mut self,
        prepared: &Prepared,
        box_edges: &HashMap<usize, Vec<(usize, [U; 2])>>,
        shaper: &mut impl Shaper,
    ) -> Result<bool, UnitDiagnostic> {
        let flow = &prepared.flow;
        if self.cells[0] == usize::MAX {
            self.cells = [
                flow.index(self.line.bytes.start),
                flow.index(self.line.bytes.end),
            ];
            self.floored_baseline = Some(font_extents(&prepared.styles[0], shaper)?.1);
        }
        let [start, end] = self.cells;
        let stop = end.min(start + 128);
        for cell in &flow.cells[start..stop] {
            let style = &prepared.styles[cell.style];
            if style.vertical_align != VerticalAlign::Baseline {
                continue;
            }
            let tab = cell.kind == exact_text::items::ItemKind::Tab;
            let boxes = box_edges.get(&cell.style);
            let (baseline, extent) = match self.floor_cache {
                Some((previous, baseline, extent)) if previous == cell.style => (baseline, extent),
                _ => {
                    let (mut extent, baseline) = font_extents(style, shaper)?;
                    for &(font, [above, below]) in boxes.into_iter().flatten() {
                        let (edges, _) = font_extents(&prepared.styles[font], shaper)?;
                        extent = [
                            extent[0].min(edges[0] - above),
                            extent[1].max(edges[1] + below),
                        ];
                    }
                    (baseline, extent)
                }
            };
            self.floor_cache = Some((cell.style, baseline, extent));
            self.floored_baseline = self.floored_baseline.max(Some(baseline));
            if tab || boxes.is_some() {
                self.block_extent[0] = self.block_extent[0].min(self.line.baseline + extent[0]);
                self.block_extent[1] = self.block_extent[1].max(self.line.baseline + extent[1]);
            }
        }
        self.cells[0] = stop;
        Ok(stop == end)
    }

    pub fn step(
        &mut self,
        f: &mut BlockFrame,
        ctx: &StepContext<'_>,
        fragments: &HashMap<NodeKey, FragmentId>,
        prepared: &Prepared,
        box_edges: &HashMap<usize, Vec<(usize, [U; 2])>>,
        shaper: &mut impl Shaper,
    ) -> Result<bool, UnitDiagnostic> {
        if !self.visit_cells(prepared, box_edges, shaper)? {
            return Ok(false);
        }
        let bytes = &mut f.lines;
        let line = &self.line;
        let offset = self.offset;
        let end = (self.glyph + 128).min(line.glyphs.len());
        for g in &line.glyphs[self.glyph..end] {
            let cell = prepared.flow.index(g.glyph.cluster as usize);
            let style = prepared.flow.cells[cell].style;
            let edges = match self.font_edges {
                Some((previous, edges)) if previous == style => edges,
                _ => font_extents(&prepared.styles[style], shaper)?.0,
            };
            self.font_edges = Some((style, edges));
            self.block_extent[0] = self.block_extent[0].min(g.baseline + edges[0]);
            self.block_extent[1] = self.block_extent[1].max(g.baseline + edges[1]);
            for n in [
                g.glyph.id,
                g.glyph.cluster,
                g.font.0,
                g.glyph.advance.to_bits(),
                g.glyph.x_offset.to_bits(),
                g.glyph.y_offset.to_bits(),
            ] {
                bytes.extend(n.to_le_bytes())
            }
            range(bytes, &g.source);
            bytes.extend((offset.x + g.inline).raw().to_le_bytes());
            f.alignment.coordinate(bytes.len());
            bytes.extend((offset.y + line.block + g.baseline).raw().to_le_bytes());
        }

        self.glyph = end;
        if end < line.glyphs.len() {
            return Ok(false);
        }

        if self.atomic == 0 {
            bytes.extend((line.atomics.len() as u64).to_le_bytes());
            self.publish_overflow(f, ctx);
        }
        let bytes = &mut f.lines;
        if let Some(a) = line.atomics.get(self.atomic) {
            bytes.extend(a.node.index.to_le_bytes());
            bytes.extend(a.node.generation.to_le_bytes());
            range(bytes, &a.source);
            for (i, n) in [
                a.inline + offset.x,
                line.block + a.top + offset.y,
                a.size.width,
                a.size.height,
            ]
            .into_iter()
            .enumerate()
            {
                if i == 1 {
                    f.alignment.coordinate(bytes.len());
                }
                bytes.extend(n.raw().to_le_bytes())
            }

            let pos = translate(offset, point(a.inline, line.block + a.top));
            if let Some(&id) = fragments.get(&a.node) {
                let style = ctx.tree.style(a.node);
                let calc = ctx.tree.calc_table();
                let m = sides(style.margin, f.metrics.inner(0), calc)?;
                let mut at = translate(pos, point(m.left, m.top));
                if style.position == Position::Relative {
                    // CSS 2 §9.4.3: the box moves after the line is laid
                    // out; its advance and baseline stay where they were.
                    let basis = f.child_percent_basis();
                    let writing = ctx.tree.style(ctx.node).writing;
                    at = translate(at, relative_offset(style.inset, basis, writing, calc)?);
                }
                f.place(ctx, id, at);
            } else {
                f.pending_oof.push_back(OutOfFlow {
                    node: a.node,
                    static_position: pos,
                    static_writing: ctx.tree.style(ctx.node).writing,
                    containing_block: None,
                    static_rect: None,
                });
            }
            self.atomic += 1;
        }
        Ok(self.atomic == line.atomics.len())
    }
}
