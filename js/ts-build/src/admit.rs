use crate::{node_module_pkg, AdmitCounts, BuildError};
use exact_js_admit::{admit_and_rewrite_traps, admit_source, GrantedCapabilities, ModuleOrigin};
use exact_js_prelude::check_forbidden_globals;

use oxc_allocator::Allocator;
use oxc_ast::ast::Statement;
use oxc_parser::Parser;
use oxc_span::SourceType;
use serde::Deserialize;
use std::collections::BTreeMap;

fn malformed_map() -> BuildError {
    crate::bundle_error("invalid source map for the immediate bundler inputs")
}

fn decode_segment(segment: &str, offsets: &mut [i64; 5]) -> Option<usize> {
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut value, mut shift, mut field) = (0i64, 0, 0);
    for byte in segment.bytes() {
        let digit = B64.iter().position(|&b| b == byte)? as i64;
        if shift > 30 {
            return None;
        }
        value |= (digit & 31) << shift;
        shift += 5;
        if digit & 32 == 0 {
            let magnitude = value >> 1;
            let delta = if value & 1 == 0 {
                magnitude
            } else {
                -magnitude
            };
            let offset = offsets.get_mut(field)?;
            *offset = offset.checked_add(delta)?;
            if *offset < 0 || (field == 0 && delta < 0) {
                return None;
            }
            field += 1;
            value = 0;
            shift = 0;
        }
    }
    (shift == 0 && matches!(field, 1 | 4 | 5)).then_some(field)
}

#[derive(Deserialize)]
struct SourceMap {
    version: u8,
    sources: Vec<String>,
    #[serde(default)]
    names: Vec<String>,
    mappings: String,
}

fn decode_line_origins(
    map: &str,
    lines: &[&str],
    inputs: &[&str],
) -> Result<Vec<ModuleOrigin>, BuildError> {
    use ModuleOrigin::{AppAuthored, NodeModules};
    let map: SourceMap = serde_json::from_str(map).map_err(|_| malformed_map())?;
    if map.version != 3 {
        return Err(malformed_map());
    }
    let inputs: BTreeMap<_, _> = inputs
        .iter()
        .map(|&path| {
            let origin = if node_module_pkg(path).is_some() {
                NodeModules
            } else {
                AppAuthored
            };
            (path, origin)
        })
        .collect();
    let origins = map
        .sources
        .iter()
        .map(|path| inputs.get(path.as_str()).copied().ok_or_else(malformed_map))
        .collect::<Result<Vec<_>, _>>()?;
    let mut hints = vec![None; lines.len()];
    let mut offsets = [0; 5];
    for (line, segments) in map.mappings.split(';').enumerate() {
        if segments.is_empty() {
            continue;
        }
        let hint = hints.get_mut(line).ok_or_else(malformed_map)?;
        offsets[0] = 0;
        for segment in segments.split(',') {
            let fields = decode_segment(segment, &mut offsets).ok_or_else(malformed_map)?;
            let origin = if fields == 1 {
                AppAuthored
            } else {
                *origins.get(offsets[1] as usize).ok_or_else(malformed_map)?
            };
            if fields == 5 && map.names.get(offsets[4] as usize).is_none() {
                return Err(malformed_map());
            }
            if *hint != Some(AppAuthored) {
                *hint = Some(origin);
            }
        }
    }
    let mut next = AppAuthored;
    let next: Vec<_> = hints
        .iter()
        .zip(lines)
        .rev()
        .map(|(&hint, line)| {
            next = hint
                .or_else(|| (!line.trim().is_empty()).then_some(AppAuthored))
                .unwrap_or(next);
            next
        })
        .collect();
    let mut prev = AppAuthored;
    Ok(hints
        .into_iter()
        .zip(lines)
        .zip(next.into_iter().rev())
        .map(|((hint, line), next)| {
            prev = hint.unwrap_or_else(|| {
                if line.trim().is_empty() && prev == NodeModules {
                    next
                } else {
                    AppAuthored
                }
            });
            prev
        })
        .collect())
}

pub fn admit_bundle_with_origins(
    bundle_mjs: &str,
    sourcemap_json: &str,
    immediate_inputs: &[&str],
    grants: GrantedCapabilities,
) -> Result<(String, bool, AdmitCounts), BuildError> {
    let lines: Vec<&str> = bundle_mjs.split_inclusive('\n').collect();
    let origins = decode_line_origins(sourcemap_json, &lines, immediate_inputs)?;
    let mut counts = AdmitCounts {
        sourcemap_lines: lines.len(),
        ..Default::default()
    };
    let mut out = String::with_capacity(bundle_mjs.len());
    let (mut i, mut byte_off) = (0, 0);
    let raw_fail = |tag: &str, f: &exact_js_admit::Finding, base: usize| {
        let l = base + f.line.max(1);
        let msg = format!(
            "JS admission refused `{}` in {tag} at bundle line {l}: {}",
            f.symbol, f.reason
        );
        BuildError::new("contract-ts-admission", msg)
    };
    while i < lines.len() {
        let (origin, start_line, start_byte) = (origins[i], i, byte_off);
        while i < lines.len() && origins[i] == origin {
            byte_off += lines[i].len();
            i += 1;
        }
        let seg = &bundle_mjs[start_byte..byte_off];
        counts.admit_segments += 1;
        counts.admit_bytes += seg.len();
        if origin == ModuleOrigin::AppAuthored {
            let rep = admit_source(seg, origin, grants);
            if let Some(f) = rep.findings.first().or(rep.admitted_traps.first()) {
                return Err(raw_fail("app", f, start_line));
            }
            out.push_str(seg);
        } else {
            let (rewritten, _) = admit_and_rewrite_traps(seg, origin, grants)
                .map_err(|rep| raw_fail("node_modules", &rep.findings[0], start_line))?;
            out.push_str(&rewritten);
        }
    }
    counts.prelude_bytes = out.len();
    check_forbidden_globals(&out)
        .map_err(|f| BuildError::new("contract-ts-admission", format!("bundle refused: {f}")))?;
    counts.intl_bytes = out.len();
    let uses_intl = detect_uses_intl(&out);
    Ok((out, uses_intl, counts))
}

fn detect_uses_intl(src: &str) -> bool {
    !exact_js_syntax::intl_references(src, exact_js_syntax::Mode::Module)
        .0
        .is_empty()
}

/// The Hermes wrapper consumes a named export clause on one line.
pub fn format_exports(mut bundle: String) -> Result<String, BuildError> {
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, &bundle, SourceType::mjs()).parse();
    if let Some(error) = parsed.diagnostics.first() {
        return Err(crate::bundle_error(format!(
            "invalid admitted module: {}",
            error.message
        )));
    }
    let exports: Vec<_> = parsed
        .program
        .body
        .iter()
        .filter_map(|stmt| {
            let Statement::ExportNamedDeclaration(export) = stmt else {
                return None;
            };
            let span = export.span;
            let clause = span
                .source_text(&bundle)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            Some((span.start as usize..span.end as usize, clause))
        })
        .collect();
    for (range, clause) in exports.into_iter().rev() {
        bundle.replace_range(range, &clause);
    }
    Ok(bundle)
}

#[cfg(test)]
#[path = "admit_tests.rs"]
mod tests;
