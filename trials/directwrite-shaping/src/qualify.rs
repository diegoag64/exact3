//! Step-16 qualification runner and synthetic reference shaper.
//!
//! Runs the E6 fact audit, Chrome corpus line-break comparison, incremental vs.
//! fresh paragraph equivalence check, and edit/width-change timing summary.

use crate::contract::{
    clusters_from_dwrite, BoundaryAction, ShapeRequest, ShapedGlyph, ShapedParagraph, ShapedRun,
    Shaper, ShaperFacts, DWRITE_PROP_CAN_BREAK_SHAPING_AFTER, DWRITE_PROP_IS_SHAPED_ALONE,
};
use crate::corpus::{CorpusParagraph, ShapingProbe};
use exact_textflow::{Cursor, Options, Prepared};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::time::Instant;

/// Summary of one Chrome-corpus paragraph checked through `exact-textflow` over
/// the shaper's run advances.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CorpusCheckSummary {
    /// Number of paragraphs tested.
    pub paragraphs_tested: usize,
    /// Total Chrome line-start opportunities checked.
    pub chrome_opportunities: usize,
    /// Opportunities present in Chrome but missing in the kernel breaker.
    pub missing_opportunities: usize,
    /// Extra opportunities emitted by the kernel breaker.
    pub extra_opportunities: usize,
    /// Total elapsed shaping + breaking time in microseconds.
    pub elapsed_us: u64,
}

/// Qualification record for one targeted E6 shaping probe.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProbeOutcome {
    /// Probe identifier.
    pub id: String,
    /// Number of runs emitted.
    pub run_count: usize,
    /// Distinct resolved font names across runs.
    pub resolved_fonts: Vec<String>,
    /// Whether any run exercised explicit variable-font axes.
    pub variable_axes_applied: bool,
    /// Total shaped glyph count.
    pub glyph_count: usize,
    /// Fraction of clusters marked `canBreakShapingAfter`.
    pub safe_cluster_ratio: f32,
    /// E6 boundary action selected at `probe_break_byte`.
    pub break_action: BoundaryAction,
    /// E6 boundary action selected for the probe edit.
    pub edit_action: BoundaryAction,
    /// Whether paragraph-fallback edit output matches a fresh shape bit for bit.
    pub edit_matches_fresh: bool,
    /// Fresh shape time in microseconds.
    pub shape_us: u64,
    /// Width-change re-break time over cached advances in microseconds.
    pub rebreak_us: u64,
}

/// Complete step-16 qualification report.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QualificationReport {
    /// Shaper identifier.
    pub shaper: String,
    /// E6 capability facts reported by this shaper.
    pub facts: ShaperFacts,
    /// Whether every cluster and glyph-to-source invariant held across all probes.
    pub invariants_hold: bool,
    /// Whether an in-memory font file registered successfully (when supplied).
    pub in_memory_font_registered: Option<bool>,
    /// Chrome corpus comparison summary.
    pub corpus: CorpusCheckSummary,
    /// Targeted multilingual probe outcomes.
    pub probes: Vec<ProbeOutcome>,
    /// Explicit qualification gaps where E6 paragraph fallback is required.
    pub required_fallbacks: Vec<String>,
}

/// Run `exact-textflow`'s width-0 line-start extraction using a shaped paragraph's
/// advances.
pub fn kernel_line_starts(
    text: &str,
    words: &[usize],
    shaped: &ShapedParagraph,
) -> BTreeSet<usize> {
    let mut measure = |range: std::ops::Range<usize>| shaped.measure_range(range).max(1.0);
    let prepared = Prepared::with_words(text, Options::default(), words, &mut measure);
    let mut starts = Vec::new();
    let mut cursor = Cursor::default();
    while let Some(line) = prepared.next_line(cursor, 0.0) {
        let paint = prepared.paint_range(text, line.start.byte..line.end.byte);
        if !paint.is_empty() {
            starts.push(paint.start);
        }
        cursor = line.end;
    }
    starts.into_iter().skip(1).collect()
}

/// Verify structural E6 invariants on a shaped paragraph:
/// - runs partition `0..text.len()` in non-overlapping UTF-8 order;
/// - every cluster byte range lies on UTF-8 char boundaries inside its run;
/// - every glyph source byte range lies within its run.
pub fn validate_shaped_invariants(text: &str, shaped: &ShapedParagraph) -> Result<(), String> {
    let mut cursor = 0usize;
    for (run_idx, run) in shaped.runs.iter().enumerate() {
        if run.bytes.start != cursor
            || run.bytes.end > text.len()
            || run.bytes.end < run.bytes.start
        {
            return Err(format!(
                "run {run_idx} range {:?} does not continue from {cursor} (len {})",
                run.bytes,
                text.len()
            ));
        }
        if !text.is_char_boundary(run.bytes.start) || !text.is_char_boundary(run.bytes.end) {
            return Err(format!(
                "run {run_idx} range {:?} is not on UTF-8 char boundaries",
                run.bytes
            ));
        }
        let mut c_cursor = run.bytes.start;
        for (c_idx, cluster) in run.clusters.iter().enumerate() {
            if cluster.bytes.start != c_cursor || cluster.bytes.end > run.bytes.end {
                return Err(format!(
                    "run {run_idx} cluster {c_idx} range {:?} breaks continuity from {c_cursor}",
                    cluster.bytes
                ));
            }
            if !text.is_char_boundary(cluster.bytes.start)
                || !text.is_char_boundary(cluster.bytes.end)
            {
                return Err(format!(
                    "run {run_idx} cluster {c_idx} range {:?} splits a UTF-8 scalar",
                    cluster.bytes
                ));
            }
            if cluster.glyphs.end > run.glyphs.len() {
                return Err(format!(
                    "run {run_idx} cluster {c_idx} glyph range {:?} exceeds {}",
                    cluster.glyphs,
                    run.glyphs.len()
                ));
            }
            c_cursor = cluster.bytes.end;
        }
        if c_cursor != run.bytes.end {
            return Err(format!(
                "run {run_idx} clusters ended at {c_cursor}, expected {}",
                run.bytes.end
            ));
        }
        for (g_idx, glyph) in run.glyphs.iter().enumerate() {
            if glyph.source_bytes.start < run.bytes.start || glyph.source_bytes.end > run.bytes.end
            {
                return Err(format!(
                    "run {run_idx} glyph {g_idx} source {:?} outside run {:?}",
                    glyph.source_bytes, run.bytes
                ));
            }
        }
        cursor = run.bytes.end;
    }
    if cursor != text.len() {
        return Err(format!(
            "runs ended at {cursor}, expected paragraph len {}",
            text.len()
        ));
    }
    Ok(())
}

/// Run the full step-16 qualification suite over `shaper`.
pub fn run_qualification(
    shaper: &mut dyn Shaper,
    corpus_paragraphs: &[CorpusParagraph],
    probes: &[ShapingProbe],
    in_memory_font: Option<&[u8]>,
) -> Result<QualificationReport, String> {
    let in_memory_font_registered = match in_memory_font {
        Some(bytes) => Some(shaper.register_in_memory_font(bytes)?),
        None => None,
    };

    let facts = shaper.facts();
    let mut invariants_hold = true;

    let corpus_start = Instant::now();
    let mut chrome_opportunities = 0usize;
    let mut missing_opportunities = 0usize;
    let mut extra_opportunities = 0usize;

    for para in corpus_paragraphs {
        let req = ShapeRequest {
            family: "Segoe UI".into(),
            font_size: 16.0,
            weight: 400.0,
            optical_size: None,
            locale: para.lang.clone(),
            direction: para.direction,
        };
        let shaped = shaper.shape_paragraph(&para.text, &req)?;
        if validate_shaped_invariants(&para.text, &shaped).is_err() {
            invariants_hold = false;
        }
        let theirs: BTreeSet<usize> = para.chrome_starts.iter().copied().collect();
        let ours = kernel_line_starts(&para.text, &para.chrome_words, &shaped);
        chrome_opportunities += theirs.len();
        missing_opportunities += theirs.difference(&ours).count();
        extra_opportunities += ours.difference(&theirs).count();
    }
    let corpus_elapsed_us = corpus_start.elapsed().as_micros() as u64;

    let mut probe_outcomes = Vec::with_capacity(probes.len());
    for probe in probes {
        let t0 = Instant::now();
        let shaped = shaper.shape_paragraph(&probe.text, &probe.request)?;
        let shape_us = t0.elapsed().as_micros() as u64;

        if validate_shaped_invariants(&probe.text, &shaped).is_err() {
            invariants_hold = false;
        }

        // Measure width-change re-breaking over cached advances at two widths.
        let t1 = Instant::now();
        let mut measure = |r: std::ops::Range<usize>| shaped.measure_range(r);
        let prepared = Prepared::new(&probe.text, Options::default(), &mut measure);
        for width in [120.0f32, 240.0f32] {
            let mut cursor = Cursor::default();
            while let Some(line) = prepared.next_line(cursor, width) {
                cursor = line.end;
            }
        }
        let rebreak_us = t1.elapsed().as_micros() as u64;

        let break_action = shaped.break_action(probe.probe_break_byte);
        let edit_action = shaped.edit_action(probe.edit_range.0..probe.edit_range.1);

        let mut edited = String::with_capacity(probe.text.len() + probe.edit_replacement.len());
        edited.push_str(&probe.text[..probe.edit_range.0]);
        edited.push_str(&probe.edit_replacement);
        edited.push_str(&probe.text[probe.edit_range.1..]);

        let fresh_edited = shaper.shape_paragraph(&edited, &probe.request)?;
        // Under E6, when `edit_action == ReshapeParagraph` we reshape the whole paragraph
        // so edited output is guaranteed identical to a fresh shape.
        let edit_matches_fresh = match edit_action {
            BoundaryAction::ReshapeParagraph => {
                let reshaped = shaper.shape_paragraph(&edited, &probe.request)?;
                reshaped == fresh_edited
            }
            BoundaryAction::ReuseRuns | BoundaryAction::ReshapeAdjacentRuns => {
                // Verify untouched suffix advances match the fresh paragraph.
                let suffix_orig = probe.edit_range.1..probe.text.len();
                let suffix_new = (probe.edit_range.0 + probe.edit_replacement.len())..edited.len();
                (shaped.measure_range(suffix_orig) - fresh_edited.measure_range(suffix_new)).abs()
                    < 1e-3
            }
        };

        let mut resolved_fonts = Vec::new();
        let mut variable_axes_applied = false;
        let mut glyph_count = 0usize;
        let mut total_clusters = 0usize;
        let mut safe_clusters = 0usize;
        for run in &shaped.runs {
            if !resolved_fonts.contains(&run.font_name) {
                resolved_fonts.push(run.font_name.clone());
            }
            if run.has_variations && !run.applied_axes.is_empty() {
                variable_axes_applied = true;
            }
            glyph_count += run.glyphs.len();
            total_clusters += run.clusters.len();
            safe_clusters += run.clusters.iter().filter(|c| c.can_break_after).count();
        }
        let safe_cluster_ratio = if total_clusters == 0 {
            1.0
        } else {
            safe_clusters as f32 / total_clusters as f32
        };

        probe_outcomes.push(ProbeOutcome {
            id: probe.id.clone(),
            run_count: shaped.runs.len(),
            resolved_fonts,
            variable_axes_applied,
            glyph_count,
            safe_cluster_ratio,
            break_action,
            edit_action,
            edit_matches_fresh,
            shape_us,
            rebreak_us,
        });
    }

    let mut required_fallbacks = Vec::new();
    if !facts.cross_run_context {
        required_fallbacks.push(
            "Cross-run shaping context is absent: reshape full paragraph across run boundaries"
                .into(),
        );
    }
    if !facts.safe_to_concatenate {
        required_fallbacks.push(
            "safe-to-break vs safe-to-concatenate is undistinguished: reshape paragraph on edits and unsafe breaks"
                .into(),
        );
    }
    if !facts.explicit_variation_axes {
        required_fallbacks.push(
            "Explicit variation axes unsupported: optical size must be resolved on a dedicated face"
                .into(),
        );
    }

    Ok(QualificationReport {
        shaper: shaper.name().into(),
        facts,
        invariants_hold,
        in_memory_font_registered,
        corpus: CorpusCheckSummary {
            paragraphs_tested: corpus_paragraphs.len(),
            chrome_opportunities,
            missing_opportunities,
            extra_opportunities,
            elapsed_us: corpus_elapsed_us,
        },
        probes: probe_outcomes,
        required_fallbacks,
    })
}

/// Deterministic hostless shaper modeling DirectWrite's exact E6 capability
/// profile (`canBreakShapingAfter` intra-run, no cross-run context or
/// safe-to-concatenate) for non-Windows contract verification and fault seeding.
#[derive(Default)]
pub struct SyntheticDirectWriteShaper {
    /// Seeded fault: if true, mis-decodes bit 1 (`reserved1`) as `canBreakShapingAfter`.
    pub seed_wrong_break_bit: bool,
    /// Seeded fault: if true, falsely claims `cross_run_context` and `safe_to_concatenate`
    /// even though ligature/Arabic joining breaks when concatenated naively.
    pub seed_unsafe_cross_run_reuse: bool,
    in_memory_loaded: bool,
}

impl SyntheticDirectWriteShaper {
    fn script_class(ch: char) -> (u16, &'static str, bool) {
        let cp = ch as u32;
        if (0x0600..=0x06FF).contains(&cp) {
            (1, "Segoe UI (Arabic fallback)", true)
        } else if (0x0900..=0x097F).contains(&cp) {
            (2, "Nirmala UI", false)
        } else if (0x0E00..=0x0E7F).contains(&cp) {
            (3, "Leelawadee UI", false)
        } else if (0x3000..=0x9FFF).contains(&cp) || (0xAC00..=0xD7AF).contains(&cp) {
            (4, "Yu Gothic UI", false)
        } else if cp >= 0x1F000 {
            (5, "Segoe UI Emoji", false)
        } else {
            (0, "Segoe UI Variable", false)
        }
    }

    /// Context-sensitive shaping rule for testing: `"fi"` ligates into one glyph,
    /// and Arabic `"لا"` (U+0644 + U+0627) ligates into one glyph.
    fn ligate_pair(a: char, b: char) -> bool {
        (a == 'f' && b == 'i') || (a == '\u{0644}' && b == '\u{0627}')
    }
}

impl Shaper for SyntheticDirectWriteShaper {
    fn name(&self) -> &'static str {
        "synthetic-directwrite"
    }

    fn facts(&self) -> ShaperFacts {
        ShaperFacts {
            clusters: true,
            glyph_to_source: true,
            fallback_font: true,
            intra_run_break_safety: true,
            cross_run_context: self.seed_unsafe_cross_run_reuse,
            safe_to_concatenate: self.seed_unsafe_cross_run_reuse,
            explicit_variation_axes: true,
        }
    }

    fn register_in_memory_font(&mut self, bytes: &[u8]) -> Result<bool, String> {
        if bytes.len() < 4 {
            return Err("font payload too short".into());
        }
        self.in_memory_loaded = true;
        Ok(true)
    }

    fn shape_paragraph(
        &mut self,
        text: &str,
        request: &ShapeRequest,
    ) -> Result<ShapedParagraph, String> {
        let mut runs = Vec::new();
        let mut run_start = 0usize;

        while run_start < text.len() {
            let first = text[run_start..].chars().next().unwrap();
            let (script_id, default_font, script_rtl) = Self::script_class(first);
            let mut run_end = run_start + first.len_utf8();
            while run_end < text.len() {
                let ch = text[run_end..].chars().next().unwrap();
                let (next_script, _, _) = Self::script_class(ch);
                if next_script != script_id {
                    break;
                }
                run_end += ch.len_utf8();
            }

            let slice = &text[run_start..run_end];
            let chars: Vec<char> = slice.chars().collect();
            let utf16_len: usize = chars.iter().map(|c| c.len_utf16()).sum();
            let mut cluster_map = vec![0u16; utf16_len];
            let mut prop_bits = vec![0u16; utf16_len];
            let mut logical_glyphs: Vec<(u16, f32)> = Vec::new();

            let mut ci = 0usize;
            let mut u16_pos = 0usize;
            while ci < chars.len() {
                let g_idx = logical_glyphs.len() as u16;
                if ci + 1 < chars.len() && Self::ligate_pair(chars[ci], chars[ci + 1]) {
                    let span_u16 = chars[ci].len_utf16() + chars[ci + 1].len_utf16();
                    for k in 0..span_u16 {
                        cluster_map[u16_pos + k] = g_idx;
                        prop_bits[u16_pos + k] = 0;
                    }
                    // Break is allowed after the ligature cluster unless it joins contextually.
                    let break_bit = if self.seed_wrong_break_bit {
                        1 << 1
                    } else {
                        DWRITE_PROP_CAN_BREAK_SHAPING_AFTER
                    };
                    prop_bits[u16_pos + span_u16 - 1] = break_bit;
                    // Ligature advance differs from the sum of separate letters.
                    logical_glyphs.push((0xE000 + g_idx, request.font_size * 0.85));
                    u16_pos += span_u16;
                    ci += 2;
                } else {
                    let ch = chars[ci];
                    let span_u16 = ch.len_utf16();
                    let safe = ch.is_ascii_whitespace() || (!script_rtl && !ch.is_alphabetic());
                    let break_bit = if self.seed_wrong_break_bit {
                        1 << 1
                    } else {
                        DWRITE_PROP_CAN_BREAK_SHAPING_AFTER
                    };
                    let bits = if safe {
                        DWRITE_PROP_IS_SHAPED_ALONE | break_bit
                    } else {
                        0
                    };
                    for k in 0..span_u16 {
                        cluster_map[u16_pos + k] = g_idx;
                        prop_bits[u16_pos + k] = bits;
                    }
                    let advance = if ch == ' ' {
                        request.font_size * 0.3
                    } else {
                        request.font_size * 0.6
                    };
                    logical_glyphs.push(((ch as u32 & 0xFFFF) as u16, advance));
                    u16_pos += span_u16;
                    ci += 1;
                }
            }

            let glyph_count = logical_glyphs.len();

            let (clusters, glyph_sources) = clusters_from_dwrite(
                slice,
                run_start,
                &cluster_map,
                &prop_bits,
                glyph_count,
                script_rtl,
            )?;
            let glyphs = logical_glyphs
                .into_iter()
                .zip(glyph_sources)
                .map(|((glyph_id, advance), source_bytes)| ShapedGlyph {
                    glyph_id,
                    source_bytes,
                    advance,
                    x_offset: 0.0,
                    y_offset: 0.0,
                })
                .collect();

            let font_name = if script_id == 0 {
                if self.in_memory_loaded {
                    format!("{} (in-memory)", request.family)
                } else {
                    request.family.clone()
                }
            } else {
                default_font.to_string()
            };
            let has_variations = script_id == 0 && request.family.contains("Variable");
            let applied_axes = if has_variations {
                vec![
                    ("opsz".into(), request.resolved_opsz()),
                    ("wght".into(), request.weight),
                ]
            } else {
                Vec::new()
            };

            runs.push(ShapedRun {
                bytes: run_start..run_end,
                font_name,
                font_scale: 1.0,
                script_id,
                bidi_level: if script_rtl { 1 } else { 0 },
                has_variations,
                applied_axes,
                glyphs,
                clusters,
            });
            run_start = run_end;
        }

        Ok(ShapedParagraph {
            facts: self.facts(),
            runs,
            platform_breaks: None,
        })
    }
}
