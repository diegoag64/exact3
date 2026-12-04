//! Target admission for the exact declaration recorded by the compiler.

use crate::{
    plan_digest, resolve,
    sources::{name_error, Sources},
    CompileError, Origin, SourceMap,
};
use contract_syntax::Span;
use exact_plan::Plan;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Targets accepted by the Contract build command.
pub const MODULE_TARGETS: &[&str] = &["ios", "macos", "tvos", "android", "web", "linux", "windows"];

fn reached(plan: &Plan) -> impl Iterator<Item = (&str, &str, &str, &str)> {
    plan.modules.iter().filter_map(|row| {
        // Legacy declarations can set substitutes, but cannot set this request mode.
        let schema = plan.str(row.request).strip_prefix("schema:")?;
        let (slice, digest) = schema.split_once(':')?;
        let name = plan.sources[row.source.0 as usize].name;
        Some((plan.str(row.package), plan.str(name), slice, digest))
    })
}

/// Sorted, deduplicated package and slice identities used by a plan.
pub fn reached_module_slices(plan: &Plan) -> Vec<(String, String)> {
    reached(plan)
        .map(|(pkg, _, slice, _)| (pkg.into(), slice.into()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

type Location = (PathBuf, [u32; 3]);

fn module_use(sources: &Sources, name: &str) -> Option<Location> {
    let at = sources.imports.iter().find(|i| i.name == name)?.span;
    Some((sources.path(at).into(), [at.line, at.col, at.end_col]))
}

/// Keep package-use locations beside the plan, tied to its bytes.
pub fn module_plan_map(plan: &Plan, bytes: &[u8], map: &SourceMap, full: bool) -> Option<String> {
    let uses: BTreeMap<_, _> = reached(plan)
        .filter_map(|(_, name, _, _)| Some((name, module_use(map.parts().1, name)?)))
        .collect();
    if uses.is_empty() {
        return full.then(|| map.json(bytes));
    }
    let mut doc = if full {
        serde_json::from_str(&map.json(bytes)).expect("compiler map is JSON")
    } else {
        json!({"digest": plan_digest(bytes)})
    };
    doc["moduleUses"] = json!(uses);
    Some(doc.to_string())
}

fn encoded_use(plan: &Plan, input: &Path) -> Option<BTreeMap<String, Location>> {
    let doc = crate::package_views::read(&input.with_extension("plan.map.json"))?;
    if doc["digest"] != plan_digest(&plan.encode()) {
        return None;
    }
    serde_json::from_value(doc["moduleUses"].clone()).ok()
}

fn declaration(pkg: &str, digest: &str, sources: Option<&Sources>, input: &Path) -> Option<Value> {
    if let Some(sources) = sources {
        let index = sources.digests.iter().position(|hash| hash == digest)?;
        return serde_json::from_str(&sources.texts[index]).ok();
    }
    // Saved source locations are for display. Resolve through the encoded
    // plan's directory and require the bytes the compiler selected.
    let dir = input.parent()?;
    let resolved = resolve::resolve(pkg, dir, &Origin::App, dir, &mut Vec::new()).ok()?;
    let bytes = std::fs::read(resolved.key).ok()?;
    (plan_digest(&bytes) == digest).then(|| serde_json::from_slice(&bytes).ok())?
}

/// Check the reached package declarations for the build's target.
pub fn check_plan_target(
    plan: &Plan,
    target: &str,
    map: Option<&SourceMap>,
    input: &Path,
) -> Result<(), Vec<CompileError>> {
    check_target(plan, target, map.map(|m| m.parts().1), input)
}

pub(crate) fn check_target(
    plan: &Plan,
    target: &str,
    sources: Option<&Sources>,
    input: &Path,
) -> Result<(), Vec<CompileError>> {
    let mut seen = BTreeSet::new();
    let mut errors = Vec::new();
    let saved = std::cell::LazyCell::new(|| encoded_use(plan, input).unwrap_or_default());
    for (pkg, name, _, digest) in
        reached(plan).filter(|(pkg, _, _, digest)| seen.insert((*pkg, *digest)))
    {
        let (id, message) = match declaration(pkg, digest, sources, input)
            .filter(|d| d["kind"] == "module-schema" && d["name"] == pkg)
        {
            Some(decl) => {
                let Some(why) = decl["targetRefusals"][target].as_str() else { continue };
                ("contract-module-target-unsupported", format!("`{pkg}` is not supported on `{target}`: {why}"))
            }
            None => ("contract-use-standard-unavailable", format!("cannot verify `{pkg}`'s compiled declaration; restore it or rebuild from source")),
        };
        let location = match sources {
            Some(sources) => module_use(sources, name),
            None => saved.get(name).cloned(),
        };
        let (file, [line, col, end]) = location.unwrap_or_else(|| (input.into(), [0; 3]));
        let mut error = name_error(id, message, Span::at(line, col, end, 0));
        error.file = Some(file.into());
        errors.push(error);
    }
    errors.is_empty().then_some(()).ok_or(errors)
}
