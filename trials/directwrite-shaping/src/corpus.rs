//! Multilingual qualification corpus for `LLP 1172.004` step 16.
//!
//! Reads `exact3`'s recorded Chrome line-break corpus (`textflow/tests/corpus/breaks.txt`)
//! and adds targeted shaping probes covering complex scripts, bidi, surrogate pairs,
//! variable-font optical size, and unsafe-to-break / cross-run boundaries.

use crate::contract::{ShapeRequest, TextDirection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Embedded copy of `exact3`'s recorded browser line-break corpus.
pub const RECORDED_BREAKS: &str = include_str!("../../../textflow/tests/corpus/breaks.txt");

/// One paragraph from the recorded Chrome corpus.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CorpusParagraph {
    /// Corpus identifier (for example `"mixed-app-text"`, `"ar-al-bukhala"`).
    pub corpus_id: String,
    /// BCP 47 language tag from the corpus header.
    pub lang: String,
    /// Base paragraph direction from the corpus header.
    pub direction: TextDirection,
    /// Zero-based paragraph index inside `corpus_id`.
    pub index: usize,
    /// Paragraph UTF-8 text.
    pub text: String,
    /// Recorded Chrome width-0 line-start byte offsets.
    pub chrome_starts: Vec<usize>,
    /// Recorded Chrome SA word boundaries (Thai, Lao, Khmer, Myanmar).
    pub chrome_words: Vec<usize>,
}

/// Parse `textflow/tests/corpus/breaks.txt` into Chrome-referenced paragraphs.
pub fn load_chrome_corpus(raw: &str) -> Vec<CorpusParagraph> {
    let mut out = Vec::new();
    let mut current_id = String::new();
    let mut current_lang = String::from("en-US");
    let mut current_dir = TextDirection::Ltr;
    let mut para_idx = 0usize;

    let mut pending_text: Option<String> = None;
    let mut pending_data: BTreeMap<String, Vec<usize>> = BTreeMap::new();

    let flush = |out: &mut Vec<CorpusParagraph>,
                 id: &str,
                 lang: &str,
                 dir: TextDirection,
                 idx: &mut usize,
                 text: &mut Option<String>,
                 data: &mut BTreeMap<String, Vec<usize>>| {
        if let Some(t) = text.take() {
            let chrome_starts = data.remove("chrome").unwrap_or_default();
            let chrome_words = data.remove("chrome-words").unwrap_or_default();
            data.clear();
            out.push(CorpusParagraph {
                corpus_id: id.to_string(),
                lang: lang.to_string(),
                direction: dir,
                index: *idx,
                text: t,
                chrome_starts,
                chrome_words,
            });
            *idx += 1;
        }
    };

    for line in raw.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(header) = line.strip_prefix("@ ") {
            flush(
                &mut out,
                &current_id,
                &current_lang,
                current_dir,
                &mut para_idx,
                &mut pending_text,
                &mut pending_data,
            );
            let mut parts = header.split_whitespace();
            current_id = parts.next().unwrap_or("unknown").to_string();
            current_lang = parts.next().unwrap_or("en").to_string();
            current_dir = match parts.next() {
                Some("rtl") => TextDirection::Rtl,
                _ => TextDirection::Ltr,
            };
            para_idx = 0;
        } else if let Some(entry) = line.strip_prefix("= ") {
            let mut fields = entry.split(' ');
            let key = fields.next().unwrap_or("");
            if key == "chrome" || key == "chrome-words" {
                let offsets = fields.filter_map(|s| s.parse::<usize>().ok()).collect();
                pending_data.insert(key.to_string(), offsets);
            }
        } else {
            flush(
                &mut out,
                &current_id,
                &current_lang,
                current_dir,
                &mut para_idx,
                &mut pending_text,
                &mut pending_data,
            );
            pending_text = Some(line.to_string());
        }
    }
    flush(
        &mut out,
        &current_id,
        &current_lang,
        current_dir,
        &mut para_idx,
        &mut pending_text,
        &mut pending_data,
    );
    out
}

/// Targeted E6 shaping probe covering a specific script or edge condition.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShapingProbe {
    /// Stable probe identifier.
    pub id: String,
    /// What aspect of `LLP 1172.004` E6 this probe stresses.
    pub focus: String,
    /// Paragraph text.
    pub text: String,
    /// Shape request parameters.
    pub request: ShapeRequest,
    /// Byte offset where a width-change break is probed.
    pub probe_break_byte: usize,
    /// Byte range edited in the incremental-edit check.
    pub edit_range: (usize, usize),
    /// Replacement text inserted at `edit_range`.
    pub edit_replacement: String,
}

/// Curated set of multilingual, bidi, surrogate-pair, and variable-axis probes.
pub fn shaping_probes() -> Vec<ShapingProbe> {
    let req = |family: &str, size: f32, weight: f32, locale: &str, direction: TextDirection| {
        ShapeRequest {
            family: family.to_string(),
            font_size: size,
            weight,
            optical_size: None,
            locale: locale.to_string(),
            direction,
        }
    };
    vec![
        ShapingProbe {
            id: "latin-ligature-url".into(),
            focus: "Latin URL hyphens vs negative numbers and fi/fl ligatures".into(),
            text: "office workflow https://example.com/a-2 value -2 final".into(),
            request: req(
                "Segoe UI Variable",
                16.0,
                400.0,
                "en-US",
                TextDirection::Ltr,
            ),
            probe_break_byte: 16,
            edit_range: (0, 6),
            edit_replacement: "official".into(),
        },
        ShapingProbe {
            id: "arabic-lam-alef-bidi".into(),
            focus: "Arabic RTL cursive joining, lam-alef ligature, and embedded LTR digits".into(),
            text: "لا تكسر العبارة 2026/03/10 داخل البطاقة".into(),
            request: req("Segoe UI", 18.0, 400.0, "ar-SA", TextDirection::Rtl),
            probe_break_byte: "لا تكسر ".len(),
            edit_range: (0, "لا".len()),
            edit_replacement: "لم".into(),
        },
        ShapingProbe {
            id: "devanagari-matra-conjunct".into(),
            focus: "Devanagari i-matra reordering (रि) and halant conjunct clusters".into(),
            text: "कृपया परिस्थिति बताओ! यह २४×७ सपोर्ट है।".into(),
            request: req("Nirmala UI", 18.0, 400.0, "hi-IN", TextDirection::Ltr),
            probe_break_byte: "कृपया ".len(),
            edit_range: (0, "कृपया".len()),
            edit_replacement: "तुरंत".into(),
        },
        ShapingProbe {
            id: "cjk-east-asian-width".into(),
            focus: "CJK ideographs, kinsoku punctuation, and Yen digits".into(),
            text: "Reply 「了解です」 before pasting 価格は¥12,800です。".into(),
            request: req("Yu Gothic UI", 16.0, 400.0, "ja-JP", TextDirection::Ltr),
            probe_break_byte: "Reply ".len(),
            edit_range: (0, 5),
            edit_replacement: "Note".into(),
        },
        ShapingProbe {
            id: "thai-script-fallback".into(),
            focus: "Thai combining vowel/tone clusters with system font fallback".into(),
            text: "พระองค์พร้อมหรือยัง แล้วส่งลิงก์ใหม่ทันที".into(),
            request: req("Segoe UI", 18.0, 400.0, "th-TH", TextDirection::Ltr),
            probe_break_byte: "พระองค์พร้อมหรือยัง ".len(),
            edit_range: (0, "พระ".len()),
            edit_replacement: "คน".into(),
        },
        ShapingProbe {
            id: "emoji-zwj-surrogates".into(),
            focus: "Non-BMP UTF-16 surrogate pairs and ZWJ emoji clusters".into(),
            text: "Ship 🚀 family 👨‍👩‍👧‍👦 and café\u{0301} cleanly".into(),
            request: req("Segoe UI", 16.0, 400.0, "en-US", TextDirection::Ltr),
            probe_break_byte: "Ship 🚀 ".len(),
            edit_range: (0, 4),
            edit_replacement: "Launch".into(),
        },
        ShapingProbe {
            id: "variable-opsz-display".into(),
            focus: "Explicit IDWriteFontFace5 opsz/wght instancing at display size".into(),
            text: "Display Headline 0123456789".into(),
            request: req(
                "Segoe UI Variable",
                36.0,
                600.0,
                "en-US",
                TextDirection::Ltr,
            ),
            probe_break_byte: "Display ".len(),
            edit_range: (0, 7),
            edit_replacement: "Section".into(),
        },
    ]
}
