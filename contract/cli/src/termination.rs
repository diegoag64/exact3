use crate::{sources::Sources, CompileError, Manifest, SourceMap};
use contract_lower::{
    termination::{Check, Coverage},
    Bound, CaptureSites, Site, Sites, LIST_STEP_LIMIT,
};
use exact_plan::{Plan, RegionKind};
use std::path::Path;

/// The compiler's termination evidence for an admitted app plan.
#[derive(Default)]
pub struct Termination {
    /// Visits by kind compared to the plan's own body tables.
    pub coverage: Coverage,
    /// Sites with list-step work.
    pub list_sites: usize,
    /// Distinct bytecode sites where a list may be iterated.
    pub list_loops: usize,
    /// Keyed render loops checked.
    pub render_loops: usize,
    /// Largest per-evaluation step bound among the checked sites.
    pub max_list_steps: u64,
    /// Largest per-render row bound across the checked loops.
    pub max_render_rows: u64,
    /// Distinct list types declaring a maximum in the plan.
    pub declared_maxima: usize,
    /// Advisory warnings that keep the fact open.
    pub warnings: Vec<CompileError>,
}

/// Termination evidence for the live app and its manifest entries.
pub struct AppTermination {
    /// The main and each successfully compiled auxiliary entry.
    pub entries: Vec<EntryTermination>,
    /// A manifest or auxiliary entry that could not be checked.
    pub refused: Vec<String>,
}

/// The checked report identified by the manifest entry it belongs to.
pub struct EntryTermination {
    /// Category such as main, widget, activity or watch.
    pub kind: &'static str,
    /// The manifest entry's identifier.
    pub name: String,
    /// Bounds and named findings from this plan.
    pub report: Termination,
}

/// Check the running plan and the same auxiliary entries the manifest build admits.
pub fn check_app_termination(plan: &Plan, app: &Path) -> Result<AppTermination, String> {
    check_app(plan, app, true)
}

/// Seed the body coverage check with a pass that skips the render bindings.
#[doc(hidden)]
pub fn check_app_termination_omitting_bindings(
    plan: &Plan,
    app: &Path,
) -> Result<AppTermination, String> {
    check_app(plan, app, false)
}

fn check_app(plan: &Plan, app: &Path, render_bindings: bool) -> Result<AppTermination, String> {
    let mut entries = vec![EntryTermination {
        kind: "main",
        name: "app".into(),
        report: check_plan(
            plan,
            &app.join("app.contract"),
            Check::with_render_bindings(plan, render_bindings),
        )?,
    }];
    let refused = match Manifest::read(app) {
        Ok(manifest) => crate::snapshot::inspect_entries(
            app,
            &manifest,
            CaptureSites::Mapped,
            |name, entry, mapped| {
                let check = Check::with_render_bindings(&entry.plan, render_bindings);
                let mut report = summarize(&entry.plan, &check);
                if let Some(mapped) = mapped {
                    report.warnings = warnings(check, mapped);
                }
                entries.push(EntryTermination {
                    kind: entry.declaration.kind(),
                    name: name.into(),
                    report,
                });
            },
        )
        .err()
        .into_iter()
        .flatten()
        .map(|error| error.to_string())
        .collect(),
        Err(error) => vec![error],
    };
    Ok(AppTermination { entries, refused })
}

/// Check the built plan once. The walked plan's source map is needed only to place warnings.
pub fn check_termination(plan: &Plan, path: &Path) -> Result<Termination, String> {
    check_plan(plan, path, Check::new(plan))
}

fn check_plan(plan: &Plan, path: &Path, check: Check<'_>) -> Result<Termination, String> {
    let mut report = summarize(plan, &check);
    if check.has_warnings() {
        report.warnings = warnings(check, source_map(path, plan)?.parts());
    }
    Ok(report)
}

fn summarize(plan: &Plan, check: &Check<'_>) -> Termination {
    let mut report = Termination {
        coverage: check.coverage(),
        list_loops: check.iteration_sites(),
        ..Termination::default()
    };
    for bound in check.bounds() {
        if bound.steps != Bound::AtMost(0) {
            report.list_sites += 1;
        }
        if let Bound::AtMost(n) = bound.steps {
            if n <= LIST_STEP_LIMIT {
                report.max_list_steps = report.max_list_steps.max(n);
            }
        }
        if matches!(bound.site, Site::RenderRegion(id) if plan.region(id).kind == RegionKind::Each)
        {
            report.render_loops += 1;
            if let Bound::AtMost(n) = bound.instances {
                report.max_render_rows = report.max_render_rows.max(n);
            }
        }
    }
    report.declared_maxima = plan
        .list_maxima
        .iter()
        .filter(|row| row.maximum > 0)
        .count();
    report
}

fn warnings(check: Check<'_>, (sites, sources): (&Sites, &Sources)) -> Vec<CompileError> {
    let mut warnings = Vec::new();
    check.warnings(sites, |_, warning| {
        warnings.push(sources.resolve(CompileError::warning(warning)));
    });
    warnings
}

fn source_map(path: &Path, plan: &Plan) -> Result<SourceMap, String> {
    let (mapped, map) = crate::compile_path_mapped(path).map_err(|error| error.to_string())?;
    if mapped.encode() != plan.encode() {
        return Err(
            "the app changed while locating termination warnings. Run exact verify again.".into(),
        );
    }
    Ok(map)
}

/// Preserve the ordinary compile and pay for source mapping only if an
/// unmapped list-step diagnostic fell back to the component declaration.
pub(super) fn compile_file_warned(
    file: &contract_syntax::File,
    asset_root: Option<&Path>,
    strings: Option<std::sync::Arc<contract_types::strings::Strings>>,
    capture: CaptureSites,
    profile: contract_lower::Profile,
    mut warned: Option<&mut Vec<CompileError>>,
) -> Result<(Plan, Option<Sites>), Vec<CompileError>> {
    let first = warned.as_ref().map_or(0, |out| out.len());
    let result = crate::compile_file_once(
        file,
        asset_root,
        strings.clone(),
        capture,
        profile,
        warned.as_deref_mut(),
    );
    if let Some(out) = warned.filter(|_| !capture.is_mapped() && result.is_ok()) {
        let root = file.components.first().map(|root| root.span);
        let termination = |warning: &CompileError| warning.id == "lower-termination-bound";
        let needs_map = out[first..]
            .iter()
            .any(|warning| termination(warning) && Some(warning.span) == root);
        if needs_map {
            let mut mapped = Vec::new();
            if crate::compile_file_once(
                file,
                asset_root,
                strings,
                CaptureSites::Mapped,
                profile,
                Some(&mut mapped),
            )
            .is_ok()
            {
                let mut index = 0;
                out.retain(|warning| {
                    let keep = index < first || !termination(warning);
                    index += 1;
                    keep
                });
                out.extend(mapped.into_iter().filter(termination));
            }
        }
    }
    result
}
