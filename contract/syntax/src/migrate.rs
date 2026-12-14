//! Source-preserving edits for retired Contract spellings. The parser identifies
//! each construct; comments, literals and user-declared functions stay unchanged.

use crate::{Span, SyntaxError};

mod press;

pub(crate) struct Edit {
    start: Span,
    end: Span,
    text: String,
}

impl Edit {
    pub(crate) fn new(start: Span, end: Span, text: impl Into<String>) -> Self {
        Self {
            start,
            end,
            text: text.into(),
        }
    }
}

/// Rewrite retired spellings, including Contract Slate v1 declarations/operators and
/// literal list projections and press paints moved into an active part. Other syntax errors refuse the migration
/// without changing the source.
pub fn migrate(src: &str) -> Result<String, Vec<SyntaxError>> {
    let (mut parsed, mut edits) = crate::parser::parsed_with_edits(src, 0);
    let needs_slate = parsed
        .as_ref()
        .is_err_and(|p| p.errors.iter().any(|e| is_slate_legacy(e.id)));
    let slate;
    let source = if needs_slate {
        slate = crate::fmt_slate::rewrite_legacy(src);
        (parsed, edits) = crate::parser::parsed_with_edits(&slate, 0);
        slate.as_str()
    } else {
        src
    };
    if let Err(mut partial) = parsed {
        partial.errors.retain(|e| !is_retired(e.id));
        if !partial.errors.is_empty() {
            return Err(partial.errors);
        }
    }
    let mut after = apply_edits(source, edits);
    if needs_slate {
        after = crate::fmt::format(&after).map_err(|e| vec![e])?;
    }
    // Finish expression repairs before moving their source into state parts.
    let file = crate::parse(&after).map_err(|e| vec![e])?;
    after = press::rewrite(&after, &file)?;
    crate::parse(&after).map_err(|e| vec![e])?;
    Ok(after)
}

fn apply_edits(src: &str, edits: Vec<Edit>) -> String {
    if edits.is_empty() {
        return src.to_string();
    }
    let mut starts = vec![0];
    starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
    let offset = |span: Span, end: bool| {
        starts[span.line as usize - 1] + (if end { span.end_col } else { span.col }) as usize - 1
    };
    let mut edits: Vec<_> = edits
        .into_iter()
        .map(|e| (offset(e.start, false), offset(e.end, true), e.text))
        .collect();
    edits.sort_by_key(|(start, end, _)| (*start, *end));
    let mut after = src.to_string();
    for (start, end, text) in edits.into_iter().rev() {
        after.replace_range(start..end, &text);
    }
    after
}

/// Whether a diagnostic requires a Slate declaration or token rewrite.
pub fn is_slate_legacy(id: &str) -> bool {
    matches!(
        id,
        "syntax-legacy-shape"
            | "syntax-legacy-enum"
            | "syntax-legacy-fn-return"
            | "syntax-legacy-boolean-op"
            | "syntax-legacy-else-if"
            | "syntax-legacy-brace-block"
    )
}

/// Byte-offset edits for every retired spelling found in `src` (`LLP 1223.003` D2).
pub fn retired_edits(src: &str) -> Vec<(usize, usize, String)> {
    let (_, edits) = crate::parser::parsed_with_edits(src, 0);
    let mut starts = vec![0usize];
    starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
    let offset = |span: Span, end: bool| -> usize {
        let base = starts
            .get((span.line as usize).saturating_sub(1))
            .copied()
            .unwrap_or(src.len());
        let col = if end { span.end_col } else { span.col };
        let mut at = (base + col.saturating_sub(1) as usize).min(src.len());
        while at > 0 && !src.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let mut out: Vec<_> = edits
        .into_iter()
        .map(|e| (offset(e.start, false), offset(e.end, true), e.text))
        .collect();
    out.sort_by_key(|(start, end, _)| (*start, *end));
    out
}

/// Whether a diagnostic names a retired spelling repaired by this migrator.
pub fn is_retired(id: &str) -> bool {
    matches!(
        id,
        "syntax-list-type"
            | "syntax-method-form"
            | "syntax-view-keyword"
            | "syntax-else-keyword"
            | "syntax-match-default"
    )
}
