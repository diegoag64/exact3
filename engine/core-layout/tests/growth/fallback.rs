use exact_layout::*;
use std::ops::Range;

/// The face depends on the scalar's byte offset in the paragraph.
pub struct Fallback;

impl Shaper for Fallback {
    fn shape(&mut self, request: &ShapeRequest<'_>) -> ShapedRun {
        DeterministicShaper::default().shape(request)
    }

    fn metrics(&mut self, font: FontId) -> FontMetrics {
        DeterministicShaper::default().metrics(font)
    }

    fn fallback(
        &mut self,
        text: &str,
        style: &FontStyle,
        lang: Lang,
    ) -> Vec<(Range<usize>, FontId)> {
        self.fallback_window(text, 0..text.len(), style, lang)
    }

    fn fallback_window(
        &mut self,
        text: &str,
        target: Range<usize>,
        style: &FontStyle,
        _: Lang,
    ) -> Vec<(Range<usize>, FontId)> {
        text[target.clone()]
            .char_indices()
            .map(|(at, ch)| {
                let face = FontId(((target.start + at) % 2) as u32).at_size(style.size);
                (at..at + ch.len_utf8(), face)
            })
            .collect()
    }

    fn word_boundaries(&mut self, _: &str, _: Lang) -> Option<Segmentation> {
        None
    }

    fn capabilities(&self) -> ShaperCapabilities {
        DeterministicShaper::default().capabilities()
    }
}

pub fn matches_faces(lines: &[LineRecord], text: &str) -> bool {
    let Some(line) = lines.first().filter(|_| lines.len() == 1) else {
        return false;
    };
    let expected = Fallback.fallback(text, &FontStyle::default(), Lang(0));
    line.glyphs.len() == expected.len()
        && line
            .glyphs
            .iter()
            .zip(expected)
            .all(|(g, (source, font))| g.source == source && g.face == font.0)
}
