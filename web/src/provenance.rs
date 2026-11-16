use std::{collections::BTreeMap, path::Path};

use exact_diag::Range;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Provenance {
    pub version: u32,
    pub inputs_sha256: String,
    pub elements: BTreeMap<String, Range>,
    pub compiler_ranges: BTreeMap<String, Range>,
}

pub fn why(site: &Path, element: &str) -> Result<Range, String> {
    let bytes = std::fs::read(site.join("provenance.json"))
        .map_err(|e| format!("Cannot read provenance: {e}; build this site with --dev"))?;
    let table: Provenance = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if table.version != 1 {
        return Err("Unsupported provenance version; rebuild this site with --dev".into());
    }
    table
        .elements
        .get(element)
        .cloned()
        .ok_or_else(|| format!("No emitted element at {element}; use its path from the route root"))
}

pub(crate) fn range(map: &contract::SourceMap, node: usize, app: &Path) -> Result<Range, String> {
    let (file, span) = map
        .node(node)
        .ok_or_else(|| format!("Node {node} has no compiler source range"))?;
    location(file, span.line, span.col, span.end_col, app)
}

pub(crate) fn declared(
    map: &contract::SourceMap,
    name: &str,
    app: &Path,
) -> Result<Option<Range>, String> {
    map.declared(name)
        .map(|(file, span)| location(file, span.line, span.col, span.end_col, app))
        .transpose()
}

fn location(file: &Path, line: u32, col: u32, end_col: u32, app: &Path) -> Result<Range, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let line = text
        .split_inclusive('\n')
        .take(line.saturating_sub(1) as usize)
        .map(str::len)
        .sum::<usize>();
    let start = line + col.saturating_sub(1) as usize;
    let end = line + end_col.saturating_sub(1) as usize;
    let file = file
        .strip_prefix(app.parent().unwrap_or(app))
        .map_err(|_| "Source lies outside the app tree")?;
    Ok(Range::in_text(file.to_string_lossy(), &text, start, end))
}

pub(crate) fn declaration(range: &Range, app: &Path) -> Result<Range, String> {
    let file = app.parent().unwrap_or(app).join(&range.file);
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let end = text[range.start..]
        .find(['\n', '\r'])
        .map_or(text.len(), |n| range.start + n);
    let end = text[..end].trim_end().len();
    Ok(Range::in_text(&range.file, &text, range.start, end))
}

/// Read the same plan-bound compiler table installed by the engine's development host.
pub(crate) fn sites(
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
) -> Result<Vec<serde_json::Value>, String> {
    let encoded = plan.encode();
    let bytes = map.development_table(&encoded, app)?;
    let table = contract::SourceMap::read_development_table(&bytes, &encoded)?;
    (0..plan.nodes.len())
        .map(|id| {
            let at = table
                .get(0, id as u64)
                .ok_or("A node has no development site; rebuild the mapped plan")?;
            Ok(serde_json::json!({"file":at.path,"position":at.position,
            "site":{"source":{"file":0,"start":at.range[0],"end":at.range[1]},"tokens":[]}}))
        })
        .collect()
}
