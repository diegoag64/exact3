//! Target-host plan-admission diagnostics with source ranges for `exact check [host]`.

use exact_core_plan::AdmissionSite;
use exact_diag::{ids, Diagnostic, Range};
use exact_plan::{BindingKind, Opcode, Plan};
use exact_schema::StyleId;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(super) struct AdmissionContext<'a> {
    pub plan: &'a Plan,
    pub map: &'a contract::SourceMap,
    pub cwd: &'a Path,
    pub target: &'a str,
    pub host: &'a str,
}

pub(super) type Sites = BTreeMap<String, BTreeSet<AdmissionSite>>;

/// Emit ranged per-construct diagnostics for a `core-plan` admission refusal.
pub(super) fn push_admission_missing(
    ctx: &AdmissionContext<'_>,
    missing: &BTreeMap<String, usize>,
    admission_sites: &Sites,
    guidance_for: impl Fn(&str) -> Option<String>,
    findings: &mut Vec<Diagnostic>,
    text_lines: &mut Vec<String>,
    error_count: &mut usize,
) {
    let sources: BTreeMap<&Path, &str> = ctx.map.compiled_sources().collect();
    for (key, &count) in missing {
        *error_count += 1;
        let hint = guidance_for(key);
        let msg = match &hint {
            Some(h) => format!(
                "{} host does not admit `{key}` ({count} occurrence{}); fix: {h}",
                ctx.host,
                if count == 1 { "" } else { "s" }
            ),
            None => format!(
                "{} host does not admit `{key}` ({count} occurrence{})",
                ctx.host,
                if count == 1 { "" } else { "s" }
            ),
        };
        let mut diag = Diagnostic::new(ids::CHECK_FINDING, msg).actual(key.clone());
        if let Some(h) = hint {
            diag = diag.expected(h);
        }
        let ranges = match admission_sites.get(key) {
            Some(ids) => mapped_ranges(ctx, &sources, ids),
            None => ranges_for_key(ctx, &sources, key),
        };
        findings.push(locate(ctx, diag, ranges, text_lines));
    }
}

pub(super) fn locate(
    ctx: &AdmissionContext<'_>,
    mut diag: Diagnostic,
    ranges: Vec<(String, Range)>,
    text_lines: &mut Vec<String>,
) -> Diagnostic {
    let mut ranges = ranges.into_iter();
    if let Some((file, range)) = ranges.next() {
        text_lines.push(format!(
            "{file}:{}:{}: {}",
            range.line, range.column, diag.message
        ));
        diag = diag.range(range);
        for (file, range) in ranges {
            let key = diag.actual.as_deref().unwrap_or("this construct");
            text_lines.push(format!(
                "{file}:{}:{}: also uses `{key}`",
                range.line, range.column
            ));
            let note = format!("Another authored use of `{key}`.");
            diag = diag.related(range, note);
        }
    } else {
        text_lines.push(format!("{} ({}): {}", ctx.target, ctx.host, diag.message));
    }
    diag
}

pub(super) fn refusal_ranges(
    ctx: &AdmissionContext<'_>,
    key: Option<&str>,
    nodes: &[exact_plan::NodesId],
) -> Vec<(String, Range)> {
    let sources = ctx.map.compiled_sources().collect();
    if nodes.is_empty() {
        return key
            .and_then(|k| range_for_refusal_key(ctx, &sources, k))
            .into_iter()
            .collect();
    }
    let ids = nodes.iter().copied().map(AdmissionSite::Node).collect();
    mapped_ranges(ctx, &sources, &ids)
}

/// Attach a best-effort source range to a host refusal message when its key maps to a plan site.
fn range_for_refusal_key(
    ctx: &AdmissionContext<'_>,
    sources: &BTreeMap<&Path, &str>,
    key: &str,
) -> Option<(String, Range)> {
    if let Some((index, name)) = host_style(key) {
        let (kind, id) = style_id_by_key(name)
            .map(|id| (BindingKind::Style, id as u16))
            .or_else(|| prop_id_by_key(name).map(|id| (BindingKind::Prop, id)))?;
        let (file, span) = ctx
            .map
            .binding_source(index, kind, id)
            .or_else(|| ctx.map.node(index).map(|(file, (start, _))| (file, start)))?;
        return span_to_range(ctx.cwd, sources, file, span);
    }
    ranges_for_key(ctx, sources, key).into_iter().next()
}

fn host_style(key: &str) -> Option<(usize, &str)> {
    let (index, name) = key.strip_prefix("host.ios.node.")?.split_once(".style.")?;
    Some((index.parse().ok()?, name))
}

/// UIKit and the engine can reject the same authored style independently.
pub(super) fn reported_host_style(
    previous: &[Diagnostic],
    key: Option<&str>,
    ranges: &[(String, Range)],
) -> bool {
    let Some((_, name)) = key.and_then(host_style) else {
        return false;
    };
    let [(_, range)] = ranges else { return false };
    previous.iter().any(|diag| {
        let key = diag.actual.as_deref().unwrap_or("");
        key.strip_prefix("value.")
            .unwrap_or(key)
            .strip_prefix("style.")
            == Some(name)
            && (diag.range.as_ref() == Some(range)
                || diag.related.iter().any(|loc| &loc.range == range))
    })
}

fn ranges_for_key(
    ctx: &AdmissionContext<'_>,
    sources: &BTreeMap<&Path, &str>,
    key: &str,
) -> Vec<(String, Range)> {
    if let Some(name) = key.strip_prefix("command.") {
        let sites = call_sites(ctx, |op, id| {
            op == Opcode::Command && ctx.plan.str(id) == name
        });
        return sites
            .into_iter()
            .filter_map(|(file, span)| span_to_range(ctx.cwd, sources, file, span))
            .collect();
    }
    let style = key
        .strip_prefix("style.")
        .or_else(|| key.strip_prefix("value.style."))
        .and_then(style_id_by_key)
        .map(|id| (BindingKind::Style, id as u16));
    let binding = style.or_else(|| {
        let name = key
            .strip_prefix("prop.")
            .or_else(|| key.strip_prefix("value.prop."))?;
        prop_id_by_key(name).map(|id| (BindingKind::Prop, id))
    });
    if let Some((kind, wire)) = binding {
        let ids = ctx
            .plan
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, b)| b.kind == kind && b.id == wire)
            .map(|(idx, _)| AdmissionSite::Binding(exact_plan::BindingsId(idx as u32)))
            .collect();
        return mapped_ranges(ctx, sources, &ids);
    }
    let event_name = key.strip_prefix("handlers.event.");
    let node_name = key.strip_prefix("node.");
    let sites = ctx
        .plan
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| {
            let start = || ctx.map.node(idx).map(|(file, (span, _))| (file, span));
            if let Some(name) = event_name {
                let event = node
                    .handlers
                    .iter()
                    .map(|id| ctx.plan.handler(id).event)
                    .find(|event| format!("{event:?}").eq_ignore_ascii_case(name))?;
                ctx.map.handler_source(idx, event).or_else(start)
            } else {
                let name = node_name?;
                exact_schema::NodeType::from_wire(node.node_type)
                    .filter(|ty| ty.name().eq_ignore_ascii_case(name))?;
                start()
            }
        })
        .collect::<BTreeSet<_>>();
    sites
        .into_iter()
        .filter_map(|(file, span)| span_to_range(ctx.cwd, sources, file, span))
        .collect()
}

fn call_sites<'a>(
    ctx: &'a AdmissionContext<'_>,
    matches: impl Fn(Opcode, exact_plan::StrId) -> bool,
) -> BTreeSet<(&'a Path, contract_syntax::Span)> {
    let mut sites = BTreeSet::new();
    for (index, action) in ctx.plan.actions.iter().enumerate() {
        let id = exact_plan::ActionsId(index as u32);
        for op in exact_plan::bytecode::instructions(ctx.plan.code(action.body)).flatten() {
            let name = match op.op {
                Opcode::Command => op.args[0],
                Opcode::Send => op.args[1],
                _ => continue,
            };
            if matches(op.op, exact_plan::StrId(name as u32)) {
                sites.extend(ctx.map.command(id, op.pc));
            }
        }
    }
    sites
}

fn mapped_ranges(
    ctx: &AdmissionContext<'_>,
    sources: &BTreeMap<&Path, &str>,
    ids: &BTreeSet<AdmissionSite>,
) -> Vec<(String, Range)> {
    let mut sites = BTreeSet::new();
    let binding_source = |index: usize, id| {
        let binding = ctx.plan.binding(id);
        ctx.map
            .binding_source(index, binding.kind, binding.id)
            .or_else(|| ctx.map.node(index).map(|(file, (span, _))| (file, span)))
    };
    for row in ids {
        match row {
            AdmissionSite::Node(id) => sites.extend(
                ctx.map
                    .node(id.0 as usize)
                    .map(|(file, (span, _))| (file, span)),
            ),
            AdmissionSite::ModuleSource(_) | AdmissionSite::Send(_) => {}
            AdmissionSite::Resource(id) => sites.extend(ctx.map.resource_source(*id)),
            AdmissionSite::NodeBinding(node, id) => {
                sites.extend(binding_source(node.0 as usize, *id))
            }
            AdmissionSite::Binding(_) => {}
        }
    }
    if ids
        .iter()
        .any(|row| matches!(row, AdmissionSite::ModuleSource(_) | AdmissionSite::Send(_)))
    {
        sites.extend(call_sites(ctx, |op, name| {
            ids.contains(&AdmissionSite::ModuleSource(name))
                || (op == Opcode::Send && ids.contains(&AdmissionSite::Send(name)))
        }));
        for (index, resource) in ctx.plan.resources.iter().enumerate() {
            if ids.contains(&AdmissionSite::ModuleSource(resource.source)) {
                sites.extend(
                    ctx.map
                        .resource_source(exact_plan::ResourcesId(index as u32)),
                );
            }
        }
    }
    if ids
        .iter()
        .any(|row| matches!(row, AdmissionSite::Binding(_)))
    {
        for (idx, node) in ctx.plan.nodes.iter().enumerate() {
            for id in node
                .bindings
                .iter()
                .filter(|id| ids.contains(&AdmissionSite::Binding(*id)))
            {
                sites.extend(binding_source(idx, id));
            }
        }
    }
    sites
        .into_iter()
        .filter_map(|(file, span)| span_to_range(ctx.cwd, sources, file, span))
        .collect()
}

fn style_id_by_key(name: &str) -> Option<StyleId> {
    let kebab = name.replace('_', "-");
    StyleId::ALL.iter().copied().find(|id| {
        let s = id.name();
        s == name || s == kebab || s.trim_start_matches('-') == kebab
    })
}

fn span_to_range(
    cwd: &Path,
    sources: &BTreeMap<&Path, &str>,
    file: &Path,
    span: contract_syntax::Span,
) -> Option<(String, Range)> {
    let text = sources.get(file).copied()?;
    let (start, end) = contract::edits::span_byte_range(text, span)?;
    let display = super::rel_display(cwd, &file.to_string_lossy());
    Some((display.clone(), Range::in_text(&display, text, start, end)))
}

fn prop_id_by_key(name: &str) -> Option<u16> {
    exact_schema::PropId::ALL
        .iter()
        .find(|id| id.name().eq_ignore_ascii_case(name))
        .map(|&id| id as u16)
}
