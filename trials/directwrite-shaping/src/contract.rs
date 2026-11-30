//! Shaping contract model for `LLP 1172.004` E6 and step 16.
//!
//! Encodes the facts E6 requires from a platform shaper, decodes DirectWrite's
//! `DWRITE_SHAPING_TEXT_PROPERTIES` bitfield, converts UTF-16 shaping clusters
//! to UTF-8 byte ranges, and determines when a line break or edit can reuse
//! interior runs versus falling back to a full paragraph reshape.

use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Bit 0 (`0x0001`) of `DWRITE_SHAPING_TEXT_PROPERTIES`: `isShapedAlone`.
pub const DWRITE_PROP_IS_SHAPED_ALONE: u16 = 1 << 0;

/// Bit 1 (`0x0002`) of `DWRITE_SHAPING_TEXT_PROPERTIES`: `reserved1`.
pub const DWRITE_PROP_RESERVED1: u16 = 1 << 1;

/// Bit 2 (`0x0004`) of `DWRITE_SHAPING_TEXT_PROPERTIES`: `canBreakShapingAfter`.
///
/// DirectWrite declares `isShapedAlone : 1`, `reserved1 : 1`,
/// `canBreakShapingAfter : 1`, `reserved : 13` in `dwrite.h`.
pub const DWRITE_PROP_CAN_BREAK_SHAPING_AFTER: u16 = 1 << 2;

/// Decoded flags from one `DWRITE_SHAPING_TEXT_PROPERTIES` entry.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ShapingTextFlags {
    /// Whether the character shapes independently of neighbors (`isShapedAlone`).
    pub is_shaped_alone: bool,
    /// Whether shaping can break after this UTF-16 code unit within its run
    /// (`canBreakShapingAfter`).
    pub can_break_shaping_after: bool,
}

impl ShapingTextFlags {
    /// Decode a raw `DWRITE_SHAPING_TEXT_PROPERTIES::_bitfield`.
    pub const fn from_dwrite_bitfield(bits: u16) -> Self {
        Self {
            is_shaped_alone: (bits & DWRITE_PROP_IS_SHAPED_ALONE) != 0,
            can_break_shaping_after: (bits & DWRITE_PROP_CAN_BREAK_SHAPING_AFTER) != 0,
        }
    }

    /// Encode back to a `DWRITE_SHAPING_TEXT_PROPERTIES::_bitfield`.
    pub const fn to_dwrite_bitfield(self) -> u16 {
        (if self.is_shaped_alone {
            DWRITE_PROP_IS_SHAPED_ALONE
        } else {
            0
        }) | (if self.can_break_shaping_after {
            DWRITE_PROP_CAN_BREAK_SHAPING_AFTER
        } else {
            0
        })
    }
}

/// Capabilities reported by a shaper against `LLP 1172.004` E6.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ShaperFacts {
    /// Logical character-to-glyph cluster mapping per run.
    pub clusters: bool,
    /// Glyph-to-source UTF-8 byte range mapping.
    pub glyph_to_source: bool,
    /// Resolved fallback font identity per run.
    pub fallback_font: bool,
    /// Intra-run safe-to-break signal (`canBreakShapingAfter` on DirectWrite).
    pub intra_run_break_safety: bool,
    /// Cross-run shaping context dependency signal.
    pub cross_run_context: bool,
    /// Distinction between safe-to-break and safe-to-concatenate boundaries.
    pub safe_to_concatenate: bool,
    /// Explicit variation-axis instancing (`opsz`, `wght`) on the shaping face.
    pub explicit_variation_axes: bool,
}

/// Strategy selected for a candidate break or edit boundary under E6.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum BoundaryAction {
    /// Interior runs keep their shaped glyphs without reshaping across the cut.
    ReuseRuns,
    /// Only the adjacent runs around the boundary require reshaping.
    ReshapeAdjacentRuns,
    /// The shaper lacks the required safety guarantee here; reshape the whole
    /// paragraph (`LLP 1172.004` E6).
    ReshapeParagraph,
}

/// Paragraph reading direction.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TextDirection {
    /// Left-to-right base direction.
    Ltr,
    /// Right-to-left base direction.
    Rtl,
}

/// Style parameters passed into the shaper for a qualification run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapeRequest {
    /// Primary font family name.
    pub family: String,
    /// Font size in DIPs / CSS pixels.
    pub font_size: f32,
    /// Requested weight axis (`100.0..=900.0`).
    pub weight: f32,
    /// Explicit optical-size (`opsz`) coordinate; `None` matches `font_size * 0.75`.
    pub optical_size: Option<f32>,
    /// BCP 47 locale name (for example `"en-US"`, `"ar-SA"`, `"hi-IN"`).
    pub locale: String,
    /// Base paragraph direction.
    pub direction: TextDirection,
}

impl ShapeRequest {
    /// Resolved `opsz` coordinate in typographic points (CSS px × 72/96).
    pub fn resolved_opsz(&self) -> f32 {
        self.optical_size.unwrap_or(self.font_size * 0.75)
    }
}

/// One shaped glyph with its source byte range and placement metrics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapedGlyph {
    /// Font-local glyph index.
    pub glyph_id: u16,
    /// Source UTF-8 byte range inside the paragraph.
    pub source_bytes: Range<usize>,
    /// Horizontal advance in DIPs.
    pub advance: f32,
    /// Horizontal placement offset in DIPs.
    pub x_offset: f32,
    /// Vertical placement offset in DIPs.
    pub y_offset: f32,
}

/// One cluster mapping a UTF-8 byte slice to a contiguous glyph slice inside a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShapedCluster {
    /// UTF-8 byte range in the paragraph.
    pub bytes: Range<usize>,
    /// Contiguous glyph range inside `ShapedRun::glyphs`.
    pub glyphs: Range<usize>,
    /// Whether the shaper reports shaping can break cleanly after this cluster.
    pub can_break_after: bool,
    /// Whether every code unit in this cluster shaped independently.
    pub is_shaped_alone: bool,
}

/// One shaped run produced by script, bidi, and font-fallback segmentation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapedRun {
    /// UTF-8 byte range in the paragraph.
    pub bytes: Range<usize>,
    /// Resolved font family / face identifier after fallback.
    pub font_name: String,
    /// DirectWrite font scale factor applied during fallback (`1.0` for primary).
    pub font_scale: f32,
    /// OpenType/DirectWrite script identifier.
    pub script_id: u16,
    /// Resolved Unicode bidi embedding level (odd = RTL, even = LTR).
    pub bidi_level: u8,
    /// Whether the run was instantiated with explicit variation axes.
    pub has_variations: bool,
    /// Applied variation coordinates (`(tag, value)`), such as `("opsz", 13.5)`.
    pub applied_axes: Vec<(String, f32)>,
    /// Shaped glyphs in visual order for this run.
    pub glyphs: Vec<ShapedGlyph>,
    /// Logical clusters ordered by UTF-8 byte offset.
    pub clusters: Vec<ShapedCluster>,
}

impl ShapedRun {
    /// Total horizontal advance of all glyphs in this run.
    pub fn advance(&self) -> f32 {
        self.glyphs.iter().map(|g| g.advance).sum()
    }

    /// Whether a UTF-8 byte boundary strictly inside this run is marked safe
    /// to break by `canBreakShapingAfter`.
    pub fn intra_run_safe_at(&self, byte_offset: usize) -> Option<bool> {
        if byte_offset <= self.bytes.start || byte_offset >= self.bytes.end {
            return None;
        }
        self.clusters
            .iter()
            .find(|c| c.bytes.end == byte_offset)
            .map(|c| c.can_break_after)
    }
}

/// Complete shaped paragraph output from a shaper.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapedParagraph {
    /// Capability declaration for the shaper that produced this paragraph.
    pub facts: ShaperFacts,
    /// Shaped runs covering the paragraph in logical UTF-8 order.
    pub runs: Vec<ShapedRun>,
    /// Optional platform-native line-break byte offsets for comparison.
    pub platform_breaks: Option<Vec<usize>>,
}

impl ShapedParagraph {
    /// Decide the E6 boundary action for a line break at `byte_offset`.
    ///
    /// At a run boundary, or whenever a shaper lacks cross-run context or
    /// safe-to-concatenate facts and the boundary is not provably safe, falls
    /// back to `ReshapeParagraph` as required by `LLP 1172.004` E6.
    pub fn break_action(&self, byte_offset: usize) -> BoundaryAction {
        if !self.facts.clusters || !self.facts.glyph_to_source {
            return BoundaryAction::ReshapeParagraph;
        }
        for run in &self.runs {
            if byte_offset == run.bytes.start || byte_offset == run.bytes.end {
                // Cross-run boundary: without cross-run context facts, reshape the paragraph.
                return if self.facts.cross_run_context && self.facts.safe_to_concatenate {
                    BoundaryAction::ReuseRuns
                } else {
                    BoundaryAction::ReshapeParagraph
                };
            }
            if byte_offset > run.bytes.start && byte_offset < run.bytes.end {
                if !self.facts.intra_run_break_safety {
                    return BoundaryAction::ReshapeParagraph;
                }
                return match run.intra_run_safe_at(byte_offset) {
                    Some(true) => BoundaryAction::ReuseRuns,
                    Some(false) if self.facts.safe_to_concatenate => {
                        BoundaryAction::ReshapeAdjacentRuns
                    }
                    _ => BoundaryAction::ReshapeParagraph,
                };
            }
        }
        BoundaryAction::ReshapeParagraph
    }

    /// Decide the E6 boundary action for an edit touching `edited_bytes`.
    pub fn edit_action(&self, edited_bytes: Range<usize>) -> BoundaryAction {
        if !self.facts.cross_run_context || !self.facts.safe_to_concatenate {
            // Without safe-to-concatenate, joining edited and untouched text can
            // form new ligatures or contextual shaping; reshape the paragraph.
            return BoundaryAction::ReshapeParagraph;
        }
        let touches_multiple = self
            .runs
            .iter()
            .filter(|r| r.bytes.start < edited_bytes.end && edited_bytes.start < r.bytes.end)
            .count()
            > 1;
        if touches_multiple {
            BoundaryAction::ReshapeParagraph
        } else {
            BoundaryAction::ReshapeAdjacentRuns
        }
    }

    /// Measure the sum of glyph advances for a UTF-8 byte range `range` by
    /// distributing cluster advances across the clusters covered by `range`.
    pub fn measure_range(&self, range: Range<usize>) -> f32 {
        let mut width = 0.0f32;
        for run in &self.runs {
            if run.bytes.end <= range.start || run.bytes.start >= range.end {
                continue;
            }
            for cluster in &run.clusters {
                if cluster.bytes.end <= range.start || cluster.bytes.start >= range.end {
                    continue;
                }
                let cluster_advance: f32 = run.glyphs[cluster.glyphs.clone()]
                    .iter()
                    .map(|g| g.advance)
                    .sum();
                let overlap_start = cluster.bytes.start.max(range.start);
                let overlap_end = cluster.bytes.end.min(range.end);
                let cluster_len = cluster.bytes.len().max(1);
                let frac = (overlap_end.saturating_sub(overlap_start)) as f32 / cluster_len as f32;
                width += cluster_advance * frac;
            }
        }
        width
    }
}

/// Build a mapping table from UTF-16 code unit offset (`0..=utf16_len`) to
/// UTF-8 byte offset (`0..=text.len()`). Surrogate mid-points map to the start
/// byte of their scalar value so cluster ranges never split a UTF-8 scalar.
pub fn utf16_to_utf8_table(text: &str) -> Vec<usize> {
    let mut map = Vec::with_capacity(text.encode_utf16().count() + 1);
    for (byte_idx, ch) in text.char_indices() {
        for _ in 0..ch.len_utf16() {
            map.push(byte_idx);
        }
    }
    map.push(text.len());
    map
}

/// Build logical `ShapedCluster`s and per-glyph source byte ranges from a
/// DirectWrite `cluster_map` and `DWRITE_SHAPING_TEXT_PROPERTIES` bitfields.
///
/// DirectWrite's `IDWriteTextAnalyzer::GetGlyphs` always emits `clusterMap` and
/// `glyphIndices` in ascending logical order (`0..=glyph_count`) for both LTR
/// and RTL runs; visual RTL ordering is applied later during drawing based on
/// `DWRITE_GLYPH_RUN::bidiLevel`. Validates that surrogate pairs stay intact
/// and glyph indices stay in bounds.
pub fn clusters_from_dwrite(
    run_utf8: &str,
    run_byte_offset: usize,
    cluster_map: &[u16],
    text_prop_bits: &[u16],
    glyph_count: usize,
    is_rtl: bool,
) -> Result<(Vec<ShapedCluster>, Vec<Range<usize>>), String> {
    let utf16_table = utf16_to_utf8_table(run_utf8);
    let utf16_len = utf16_table.len() - 1;
    if cluster_map.len() != utf16_len || text_prop_bits.len() != utf16_len {
        return Err(format!(
            "cluster_map ({}) and text_props ({}) must match UTF-16 length ({utf16_len})",
            cluster_map.len(),
            text_prop_bits.len()
        ));
    }
    if utf16_len == 0 {
        return Ok((
            Vec::new(),
            vec![run_byte_offset..run_byte_offset; glyph_count],
        ));
    }

    let mut clusters = Vec::new();
    let mut glyph_to_source = vec![run_byte_offset..run_byte_offset + run_utf8.len(); glyph_count];

    let mut i = 0usize;
    while i < utf16_len {
        let g_start = cluster_map[i] as usize;
        if g_start > glyph_count {
            return Err(format!(
                "cluster_map[{i}] = {g_start} out of bounds for glyph_count {glyph_count}"
            ));
        }
        let mut j = i + 1;
        while j < utf16_len && cluster_map[j] as usize == g_start {
            j += 1;
        }
        // Extend j across the low surrogate if the cluster ended mid-pair.
        if j < utf16_len && utf16_table[j] == utf16_table[j - 1] {
            return Err(format!(
                "cluster boundary at UTF-16 unit {j} splits a surrogate pair"
            ));
        }

        let glyph_range = if glyph_count == 0 {
            0..0
        } else {
            let g_end = if j < utf16_len {
                cluster_map[j] as usize
            } else {
                glyph_count
            };
            if g_end < g_start || g_end > glyph_count {
                return Err(format!(
                    "non-monotonic cluster_map (rtl={is_rtl}): {g_start}..{g_end} (glyph_count {glyph_count})"
                ));
            }
            g_start..g_end
        };

        let byte_start = run_byte_offset + utf16_table[i];
        let byte_end = run_byte_offset + utf16_table[j];
        let last_flags = ShapingTextFlags::from_dwrite_bitfield(text_prop_bits[j - 1]);
        let all_alone = text_prop_bits[i..j]
            .iter()
            .all(|&b| ShapingTextFlags::from_dwrite_bitfield(b).is_shaped_alone);

        for slot in &mut glyph_to_source[glyph_range.clone()] {
            *slot = byte_start..byte_end;
        }
        clusters.push(ShapedCluster {
            bytes: byte_start..byte_end,
            glyphs: glyph_range,
            can_break_after: last_flags.can_break_shaping_after,
            is_shaped_alone: all_alone,
        });
        i = j;
    }

    Ok((clusters, glyph_to_source))
}

/// Platform shaper interface qualified by step 16.
pub trait Shaper {
    /// Human-readable shaper name (for example `"directwrite"` or `"synthetic"`).
    fn name(&self) -> &'static str;

    /// E6 capability facts supported by this shaper.
    fn facts(&self) -> ShaperFacts;

    /// Shape a full paragraph.
    fn shape_paragraph(
        &mut self,
        text: &str,
        request: &ShapeRequest,
    ) -> Result<ShapedParagraph, String>;

    /// Register an in-memory bundled font file (TrueType/OpenType bytes) for
    /// probing `IDWriteInMemoryFontFileLoader` + custom fallback.
    fn register_in_memory_font(&mut self, _bytes: &[u8]) -> Result<bool, String> {
        Ok(false)
    }
}
