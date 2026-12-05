//! Cold scalar regions and route templates share the existing emitted session.
use crate::{active, census::Census, plan::Plan, projection, resource};
use exact_plan::{Code, Opcode, RegionKind, Stdlib, Value};
use exact_runner::{vm, Runner};
use std::collections::{BTreeMap, BTreeSet};
#[path = "region_cold.rs"]
mod cold;
#[path = "region_drafts.rs"]
mod drafts;
#[path = "literal_regions.rs"]
pub(crate) mod literal;
#[path = "local_delivery.rs"]
mod local_delivery;
#[path = "press_rows.rs"]
mod press;
#[path = "scalar_region.rs"]
mod scalar;
use press::PressRows;

type Files = BTreeMap<String, Vec<u8>>;
pub(crate) struct Document {
    pub activation: std::ops::Range<usize>,
    pub shape_bytes: usize,
    pub cold: crate::control::ColdControls,
    pub rebind_controls: bool,
    pub view: std::ops::Range<usize>,
    pub edits: Vec<Edit>,
    pub sites: BTreeMap<exact_plan::NodesId, bool>,
    pub covered: bool,
    pub pattern_shell: bool,
    pub deferred_href: bool,
    pub draft: Option<Draft>,
    /// The document was projected under its own route's arms only, so the split must
    /// replace its activation.
    pub own_selection: bool,
    /// The page links early control activation. The kernel adopting the live
    /// document leaves early mode as a cold session does: each queued control
    /// records its model, and nothing is delivered.
    pub early_controls: bool,
}

pub(crate) struct Draft {
    name: String,
    arms: BTreeMap<u32, usize>,
    timers: Vec<usize>,
}

impl Draft {
    pub(crate) fn settled(plan: &Plan, runner: &Runner<()>) -> Result<Self, String> {
        let name = route_name(runner)?;
        let arms = selection(plan, runner);
        let mut selected = plan.selection();
        selected.facts.route_arms = Some(arms.clone());
        let timers = cold_timers(&selected, runner, true);
        Ok(Self { name, arms, timers })
    }
}

pub(crate) struct Edit {
    range: std::ops::Range<usize>,
    source: String,
    body: Option<String>,
    covering: bool,
    route_url: bool,
}

impl Edit {
    pub(crate) fn at(start: usize, source: &str, body: Option<String>) -> Self {
        Self {
            range: start..start + source.len(),
            source: source.into(),
            body,
            covering: false,
            route_url: false,
        }
    }

    pub(crate) fn covering(start: usize, source: &str) -> Self {
        let mut edit = Self::at(start, source, Some(String::new()));
        edit.covering = true;
        edit
    }

    pub(crate) fn route_url(start: usize) -> Self {
        let mut edit = Self::at(start, "", None);
        edit.route_url = true;
        edit
    }

    pub(crate) fn template(
        start: usize,
        template: &str,
        source: &str,
        body: &str,
    ) -> Result<Self, String> {
        let mut matches = template.match_indices(source);
        let (offset, _) = matches
            .next()
            .filter(|_| matches.next().is_none())
            .ok_or_else(|| format!("Continuation template needs one {source:?} point"))?;
        Ok(Self::at(start + offset, source, Some(body.into())))
    }

    pub(crate) fn shift(&mut self, start: usize, bytes: usize) {
        if self.range.start >= start {
            self.range.start += bytes;
            self.range.end += bytes;
        }
    }
}

#[derive(Default)]
struct Handoff<'a> {
    literal_build: bool,
    redirects: bool,
    timers: bool,
    covering: bool,
    keep_covering: bool,
    route_url: &'a str,
    /// The route-to-template manifest, the module's first statement: the host reads it
    /// there and the continuation opens each later route's template by it.
    paths: &'a str,
}

fn continuation(
    script: &str,
    document: &Document,
    view: &str,
    live: &str,
    handoff: Handoff<'_>,
    local: bool,
) -> Result<String, String> {
    let end = script
        .strip_suffix("})();</script>")
        .ok_or("Continuation activation end")?
        .len();
    let mut at = crate::expr::SCRIPT_START.len();
    if !script.starts_with(crate::expr::SCRIPT_START) {
        return Err("Continuation activation opening".into());
    }
    let mut edits = document
        .edits
        .iter()
        .filter(|edit| !edit.covering || !handoff.keep_covering)
        .collect::<Vec<_>>();
    let start = document
        .view
        .start
        .checked_sub("const view=".len())
        .ok_or("Continuation view start")?;
    let definition = script
        .get(start..document.view.end)
        .filter(|text| text.starts_with("const view="))
        .ok_or("Continuation view definition")?;
    let view = Edit::at(start, definition, Some(view.into()));
    edits.push(&view);
    edits.sort_by_key(|edit| edit.range.start);
    let Handoff {
        literal_build,
        redirects,
        timers,
        covering,
        keep_covering: _,
        route_url,
        paths,
    } = handoff;
    let mut js = String::new();
    if !paths.is_empty() {
        js.push_str(&format!("const regionPaths={paths};"));
    }
    js.push_str("export default function({r,regionState,destination,regionInitial");
    js.push_str(if redirects { ",regionHints" } else { ",signal" });
    js.push_str(if literal_build { ",regionFallback" } else { "" });
    js.push_str(concat!(
        "}){",
        "let regionSetup=[];const regionListen=(target,...args)=>regionSetup?regionSetup.push(()=>target.addEventListener(...args)):target.addEventListener(...args),",
        "addEventListener=(...args)=>regionListen(window,...args);"
    ));
    for edit in edits {
        if script.get(edit.range.clone()) != Some(edit.source.as_str())
            || edit.range.start < at
            || edit.range.end > end
        {
            let point: String = edit.source.chars().take(64).collect();
            return Err(format!(
                "Continuation edit {point:?} is outside its emitted part at {}",
                edit.range.start
            ));
        }
        js.push_str(&script[at..edit.range.start]);
        if edit.route_url {
            js.push_str(route_url);
        } else {
            js.push_str(edit.body.as_deref().unwrap_or(live));
        }
        at = edit.range.end;
    }
    js.push_str(&script[at..end]);
    if redirects {
        js.push_str(include_str!("region-navigation.js"));
    }
    js.push_str(concat!(
        "regionViews.set(routeTop()[1],regionFactory(regionInitial[1]));",
        "regionViews.set(routeURL(destination).row.name,regionFactory(regionInitial[0]));",
    ));
    js.push_str(if document.rebind_controls {
        "let source=view();"
    } else {
        "const source=view();"
    });
    if literal_build {
        js.push_str(literal::PREPARE_CONTINUATION);
        js.push_str("signal.throwIfAborted();");
    } else if redirects {
        js.push_str(concat!(
            "return async (signal,fetchCode)=>{const {apply,url}=await regionPrepare(destination,regionOwner(source),signal,fetchCode);",
            "return controller=>{signal.throwIfAborted();if(url!==destination)controller.redirect(url);"
        ));
    } else {
        js.push_str("signal.throwIfAborted();");
    }
    js.push_str("regionState.retire?.();");
    if timers {
        js.push_str(
            "if(regionState.clock){regionState.clock(T,clockKeys(),c.now());tick(T.map(t=>t.k));}",
        );
    }
    js.push_str(concat!(
        "const setup=regionSetup;regionSetup=null;for(const start of setup)start();",
        "published=nav;routeCapture();patch(r,source);",
    ));
    if document.early_controls {
        js.push_str(crate::control::COLD_MODELS);
    }
    if document.rebind_controls {
        js.push_str("source=null;");
    }
    if literal_build {
        // The full literal session scopes its record at the first stamp.
        // Carry the focus and scroll just captured in that same write.
        js.push_str("writeRecord({...record,scope:routeScope,router:nav});");
    } else {
        js.push_str("stamp();");
    }
    js.push_str("return ()=>{traversing='link';try{");
    js.push_str(if literal_build {
        "paint();"
    } else if redirects {
        "turn(apply);"
    } else {
        "routeInput(destination,r.querySelector('[data-route-navigate]'));"
    });
    if covering {
        js.push_str("if(verdict==='Accepted'&&regionState.needsCover)");
        js.push_str(&crate::output::covering_script_if(true));
    }
    js.push_str(if redirects {
        "}finally{traversing=false;}};};};}"
    } else {
        "}finally{traversing=false;}};}"
    });
    if local {
        local_delivery::check(&js)?;
    }
    Ok(js)
}

/// Stores a chunk and returns its bare specifier, which only the document's import map
/// resolves: with no map, a held map or a refused one, its import fails before any fetch.
fn chunk(files: &mut Files, source: &str) -> String {
    let path = format!("regions/{}.js", crate::chunk_api::digest(source.as_bytes()));
    files.insert(path.clone(), source.as_bytes().to_vec());
    path
}

pub(crate) fn can_defer(plan: &Plan) -> bool {
    // A local route move or stack expression can use earlier entries.
    crate::routes::input(plan)
        && !active::walk(plan, codes_for(plan, true, &stack_views(plan)))
            .iter()
            .any(|op| router_operation(plan, op))
}

/// The arms a later document of a shared publication is projected under: its own route's,
/// when the split is certain to replace its activation with a cold script. The split keeps
/// whole a document with a keyed stack view or one that needs the router, and every
/// document when a route-frame marker is guarded; those need every route's arms. Every
/// timer stands in for the cold ones, so no timer guard is evaluated twice.
pub(crate) fn own_selection(plan: &Plan, runner: &Runner<()>) -> Option<BTreeMap<u32, usize>> {
    #[cfg(test)]
    if plan.facts.publication_work.restrict_kept_documents {
        return Some(selection(plan, runner));
    }
    if guarded_frames(plan) {
        return None;
    }
    let arms = selection(plan, runner);
    let mut selected = plan.selection();
    selected.facts.route_arms = Some(arms.clone());
    let views = stack_views(&selected);
    let timers: Vec<_> = (0..plan.timers.iter().count()).collect();
    (views.is_empty() && !needs_router(&selected, &timers, &views)).then_some(arms)
}

/// Whether a route-frame marker sits under a route-name guard or an unbaked arm, so that
/// some route's template can lack it.
fn guarded_frames(plan: &Plan) -> bool {
    let guards = name_guards(plan);
    plan.nodes.iter().any(|node| {
        if !crate::routes::entry_frame(plan, &node) {
            return false;
        }
        let (mut parent, mut arm) = (node.parent, node.arm);
        loop {
            if let Some(id) = arm {
                let region = plan.arm(id).region;
                if !plan.baked_arm(id)
                    || guards.indexed.contains(&region.0)
                    || guards.other.contains(&region.0)
                {
                    return true;
                }
                arm = plan.region(region).arm;
                continue;
            }
            let Some(id) = parent else {
                return false;
            };
            let node = plan.node(id);
            (parent, arm) = (node.parent, node.arm);
        }
    })
}

/// Repeated template manifest entries a publication may carry before it shares one.
pub(crate) const REPEATED_MANIFEST: usize = 8_192;

pub(crate) fn share_url(shells: usize, documents: usize, routes: usize) -> bool {
    // At eight parameter shells the shared request replaces at least seven
    // copies of the URL code. Without it, each scripted document repeats the
    // whole template manifest, an entry per route plus the continuation and
    // press loader, so the copies are capped at a fixed count (about 600 KB).
    shells >= 8 || documents * (routes + 2) > REPEATED_MANIFEST
}

// The continuation uses the existing route session unchanged. Owned visits,
// stored values and asynchronous sources retain their existing lowering.
pub(crate) fn eligible(plan: &Plan) -> bool {
    supports_deferred_regions(plan)
        && plan
            .routes
            .iter()
            .any(|r| r.render == exact_plan::RenderPolicy::Request)
}

fn supports_deferred_regions(plan: &Plan) -> bool {
    plan.router.is_some()
        && plan.resources.is_empty()
        && plan.mutations.is_empty()
        && !crate::commands::browser(plan)
        && !crate::window_mode::enabled(plan)
        && plan.slots.iter().all(|s| s.owner.is_none() && !s.persist)
        && plan.slots.iter().enumerate().all(|(i, s)| {
            plan.router == Some(exact_plan::SlotsId(i as u32))
                || matches!(
                    plan.type_(s.ty).kind,
                    exact_plan::TypeKind::Number
                        | exact_plan::TypeKind::String
                        | exact_plan::TypeKind::Bool
                ) && exact_runner::vm::is_literal(plan, plan.code(s.init))
        })
}

// The cold scalar view uses the baked markup for keyed stack views.
pub(crate) fn stack_views(plan: &Plan) -> BTreeSet<usize> {
    (0..plan.regions.len())
        .filter_map(|id| {
            let id = exact_plan::RegionsId(id as u32);
            let subject = crate::route_scroll::entry_tabs(plan, id)?.unwrap_or(id);
            let region = plan.region(subject);
            included(plan, region.parent, region.arm).then_some(subject.0 as usize)
        })
        .collect()
}

pub(crate) fn admit_stack_entry(plan: &Plan) -> Result<(), Box<exact_diag::Diagnostic>> {
    let views = stack_views(plan);
    if views.is_empty() {
        return Ok(());
    }
    let codes = node_codes(plan, true, &views);
    let (why, fix) = if reads_entry_fragment(plan, codes.clone()) {
        (
            "A keyed stack view needs fragment-aware route sessions",
            "Remove the fragment read or use a literal fragment link",
        )
    } else if !crate::routes::stateful(plan)
        && codes
            .iter()
            .any(|&code| crate::url_inputs::reads(plan, code, false).is_some())
    {
        (
            "A keyed stack view that reads the opening URL needs a route session",
            "Add a navigate handler that forwards the URL to the router",
        )
    } else {
        return Ok(());
    };
    Err(crate::diagnostic::refusal(crate::diagnostic::STATIC, why, fix).into())
}

fn reads_entry_fragment(plan: &Plan, codes: Vec<Code>) -> bool {
    let Some((entry, ty)) = plan
        .types
        .iter()
        .enumerate()
        .find(|(_, ty)| plan.str(ty.name) == "Entry")
    else {
        return false;
    };
    let Some(fragment) = ty
        .fields
        .iter()
        .position(|id| plan.str(plan.fields[id.0 as usize].name) == "fragment")
    else {
        return false;
    };
    // An unrelated record can use the same field position.
    let unique = plan
        .types
        .iter()
        .enumerate()
        .all(|(id, ty)| id == entry || ty.fields.len as usize <= fragment);
    let ops = active::walk(plan, codes);
    std::iter::once(None)
        .chain(ops.iter().map(Some))
        .zip(&ops)
        .any(|(from, op)| {
            op.op == Opcode::Call && op.args[0] == Stdlib::Fragment as u64
                || op.op == Opcode::Field
                    && op.args[0] as usize == fragment
                    && (unique
                        || from.is_some_and(|from| {
                            from.pc < op.pc
                                && (from.op == Opcode::Call && from.args[0] == Stdlib::Top as u64
                                    || from.op == Opcode::LoadDerive
                                        && plan.derives[from.args[0] as usize].ty.0 as usize
                                            == entry)
                        }))
        })
}

// A cold entry has the current route projection only.
fn needs_router(plan: &Plan, timers: &[usize], stack_views: &BTreeSet<usize>) -> bool {
    let mut codes = node_codes(plan, true, stack_views);
    codes.extend(
        timers
            .iter()
            .flat_map(|&i| timer_codes(plan, &plan.timers[i])),
    );
    if !stack_views.is_empty()
        && codes
            .iter()
            .any(|&code| crate::url_inputs::reads(plan, code, false).is_some())
    {
        return true;
    }
    let ops = active::walk(plan, codes);
    if uses_router_value(plan, &ops) {
        return true;
    }
    let writes = written_slots(&ops);
    plan.derives
        .iter()
        .filter(|d| d.owner.is_none() && !d.unsettled)
        .any(|d| {
            crate::derive::validation_candidate(plan, d.body)
                && !active::access(plan, d.body, Opcode::LoadSlot).is_disjoint(&writes)
                && uses_router_value(plan, &active::walk(plan, vec![d.body]))
        })
}

fn uses_router_value(plan: &Plan, ops: &[vm::Instruction]) -> bool {
    ops.iter().enumerate().any(|(index, op)| {
        router_operation(plan, op)
            || op.op == Opcode::LoadSlot
                && plan.router.is_some_and(|id| u64::from(id.0) == op.args[0])
                // The emitter lowers a direct top(nav) to the cold projection.
                // The walk starts each new body at offset zero.
                && !ops.get(index + 1).is_some_and(|next| {
                    next.pc > op.pc
                        && next.op == Opcode::Call
                        && next.args[0] == Stdlib::Top as u64
                })
    })
}

fn router_operation(plan: &Plan, op: &vm::Instruction) -> bool {
    writes_router(plan, op)
        || op.op == Opcode::Call
            && matches!(
                Stdlib::from_wire(op.args[0] as u8),
                Some(
                    Stdlib::Stack
                        | Stdlib::Push
                        | Stdlib::Replace
                        | Stdlib::Go
                        | Stdlib::Open
                        | Stdlib::Select
                        | Stdlib::Back
                )
            )
}

fn writes_router(plan: &Plan, op: &vm::Instruction) -> bool {
    op.op == Opcode::StoreSlot && plan.router.is_some_and(|id| u64::from(id.0) == op.args[0])
}

fn scalar_cold_script(
    plan: &Plan,
    timers: &[usize],
    document: &Document,
    press: bool,
    js: &str,
) -> cold::ColdScript {
    let entry = cold::cold_entry(press);
    let origin = crate::admission::clock::cold_origin(plan, timers);
    let recorder = document.cold.activation();
    let finish = if document.cold.actions() {
        "drain();"
    } else {
        ""
    };
    cold::ColdScript::inline(format!(
        "<script>(()=>{{const r=document.currentScript.parentElement,regionState={{slots:[]{entry}}};{origin}{recorder}{js}{finish}"
    ))
}

/// One cold document owns a region; the continuation owns navigation thereafter.
pub(crate) fn split(
    plan: &Plan,
    literal_build: bool,
    documents: &[(String, String)],
    links: &BTreeMap<String, Vec<String>>,
    scripts: &BTreeMap<String, Document>,
    files: &mut Files,
    census: &mut Census,
    import_map: &mut crate::chunk_api::ImportMap,
) -> Result<crate::native_route::SplitOutcome, String> {
    let url = census
        .shared_region_url
        .then(|| crate::routes::url_prelude(plan));
    let outcome = drafts::split_drafts(
        plan,
        literal_build,
        documents,
        links,
        scripts,
        files,
        census,
        import_map,
        url.as_deref(),
    )?;
    if let Some(url) = url {
        let replaced: BTreeSet<_> = outcome.scripted.iter().chain(&outcome.stripped).collect();
        for (file, document) in scripts.iter().filter(|(file, _)| !replaced.contains(file)) {
            if let Some(edit) = document.edits.iter().find(|edit| edit.route_url) {
                let at = document.activation.start + edit.range.start;
                files
                    .get_mut(file)
                    .ok_or("Missing full document")?
                    .splice(at..at, url.bytes());
            }
        }
    }
    Ok(outcome)
}

pub(crate) fn record_policies(
    _plan: &Plan,
    census: &mut Census,
    split: &crate::native_route::SplitOutcome,
    files: &Files,
    import_map: &crate::chunk_api::ImportMap,
) -> Result<(), String> {
    if let Some(regions) = &mut census.regions {
        regions["policies"] = crate::chunk_api::policies(
            &split.scripted,
            files,
            import_map,
            split.verified_template_modules,
        )?;
        #[cfg(test)]
        {
            regions["publication_work"]["index_visits"] = _plan.facts.route_index_work.get().into();
        }
    }
    Ok(())
}

fn navigate_handlers<'a>(
    plan: &'a Plan<'_>,
) -> impl Iterator<Item = &'a exact_plan::HandlersRow> + 'a {
    plan.handlers
        .iter()
        .filter(|h| h.event == exact_plan::EventKind::Navigate)
}

pub(super) fn forwards_link(plan: &Plan, handler: &exact_plan::HandlersRow) -> bool {
    crate::expr::navigation_hints(
        &Plan::new(plan),
        plan.action(handler.action).body,
        handler.args.len,
        &mut BTreeSet::new(),
    )
}

fn navigation(plan: &Plan, hints: &mut BTreeSet<String>) -> bool {
    let scope = Plan::new(plan);
    let mut redirects = false;
    for handler in navigate_handlers(plan) {
        let body = plan.action(handler.action).body;
        if vm::instructions(plan.code(body))
            .flatten()
            .any(|op| writes_router(plan, &op))
        {
            redirects |= !crate::expr::navigation_hints(&scope, body, handler.args.len, hints);
        }
    }
    redirects
}

pub(crate) fn redirects(plan: &Plan) -> bool {
    navigation(plan, &mut BTreeSet::new())
}

pub(crate) fn continues(plan: &Plan, runner: &Runner<()>) -> Result<bool, String> {
    let mut selected = plan.selection();
    selected.facts.route_arms = Some(selection(plan, runner));
    let timers = cold_timers(&selected, runner, false);
    let stack_views = stack_views(&selected);
    Ok(!stack_views.is_empty()
        || needs_router(&selected, &timers, &stack_views)
        || !scalar::script(&selected, runner, !timers.is_empty(), None, false, false)?
            .is_some_and(|js| js.is_empty()))
}

pub(crate) fn top(runner: &Runner<()>) -> Result<Value, String> {
    runner.route_top_value().ok_or_else(|| "region top".into())
}

fn route_name(runner: &Runner<()>) -> Result<String, String> {
    let Value::Record(fields) = top(runner)? else {
        return Err("region entry".into());
    };
    fields
        .get(1)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "region name".into())
}

#[derive(Default)]
pub(crate) struct NameGuards {
    by_name: BTreeMap<String, Vec<u32>>,
    indexed: BTreeSet<u32>,
    other: Vec<u32>,
    short_circuit: BTreeSet<u32>,
    /// Each site's regions, without the indexed guards whose false arm is empty.
    kept: BTreeMap<Site, Vec<usize>>,
    /// Those guards, by route name and site: only their own route's selection emits them.
    quiet: BTreeMap<(String, Site), Vec<usize>>,
    names: BTreeMap<u32, String>,
}

type Site = (Option<u32>, Option<u32>);

/// The regions at a site that a sparse route selection can emit, in plan order, or None
/// when the plan has no sparse selection and every region is a candidate.
pub(crate) fn route_candidates(
    plan: &Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
) -> Option<Vec<usize>> {
    let arms = plan.facts.route_arms.as_ref()?;
    if !arms.contains_key(&SPARSE_NAME_GUARDS) {
        return None;
    }
    #[cfg(test)]
    if plan.facts.publication_work.scan_route_siblings {
        return None;
    }
    let guards = name_guards(plan);
    let site = (parent.map(|p| p.0), arm.map(|a| a.0));
    let kept = guards.kept.get(&site).map_or(&[][..], Vec::as_slice);
    // Each indexed guard a selection names explicitly reads this route's name.
    let name = arms.keys().find_map(|id| guards.names.get(id));
    let quiet = name
        .and_then(|name| guards.quiet.get(&(name.clone(), site)))
        .map_or(&[][..], Vec::as_slice);
    let mut candidates = Vec::with_capacity(kept.len() + quiet.len());
    let (mut a, mut b) = (kept.iter().peekable(), quiet.iter().peekable());
    while let Some(&id) = match (a.peek(), b.peek()) {
        (Some(x), Some(y)) if y < x => b.next(),
        (Some(_), _) => a.next(),
        (None, _) => b.next(),
    } {
        candidates.push(id);
    }
    Some(candidates)
}

// A settled sparse selection implicitly takes the false arm of indexed
// guards absent from its rows. Explicit arm maps keep their ordinary meaning.
const SPARSE_NAME_GUARDS: u32 = u32::MAX;

fn name_guards<'a>(plan: &'a Plan<'_>) -> &'a NameGuards {
    plan.facts.name_guards.get_or_init(|| {
        let mut guards = NameGuards::default();
        for (id, region) in plan.regions.iter().enumerate() {
            if region.kind != RegionKind::When {
                continue;
            }
            let id = id as u32;
            if let Some(name) = direct_name_guard(plan, region.subject) {
                guards.indexed.insert(id);
                guards.by_name.entry(name.into()).or_default().push(id);
                guards.names.insert(id, name.into());
            } else if let Some(short_circuit) = route_name_guard(plan, region.subject) {
                guards.other.push(id);
                if short_circuit {
                    guards.short_circuit.insert(id);
                }
            }
        }
        for (id, region) in plan.regions.iter().enumerate() {
            let site = (region.parent.map(|p| p.0), region.arm.map(|a| a.0));
            let quiet = guards.names.get(&(id as u32)).filter(|_| {
                region
                    .arms
                    .iter()
                    .nth(1)
                    .is_none_or(|arm| plan.children(None, Some(arm)) == (&[][..], &[][..]))
            });
            match quiet {
                Some(name) => guards
                    .quiet
                    .entry((name.clone(), site))
                    .or_default()
                    .push(id),
                None => guards.kept.entry(site).or_default().push(id),
            }
        }
        guards
    })
}

fn direct_name_guard<'a>(plan: &'a Plan<'_>, code: Code) -> Option<&'a str> {
    use Opcode::{Call, Eq, Field, LoadSlot, Return, Str};
    let ops = vm::instructions(plan.code(code))
        .map(|op| op.map(|op| (op.op, op.args[0])))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let name = match ops.as_slice() {
        [(LoadSlot, slot), (Call, top), (Field, 1), (Str, name), (Eq, _), (Return, _)]
        | [(Str, name), (LoadSlot, slot), (Call, top), (Field, 1), (Eq, _), (Return, _)]
            if *top == Stdlib::Top as u64
                && plan.router.is_some_and(|id| u64::from(id.0) == *slot) =>
        {
            *name as usize
        }
        _ => return None,
    };
    plan.strings.get(name)
}

pub(crate) fn unmatched_name_guard(plan: &Plan, id: u32) -> bool {
    plan.facts.route_arms.as_ref().is_some_and(|arms| {
        arms.contains_key(&SPARSE_NAME_GUARDS)
            && !arms.contains_key(&id)
            && name_guards(plan).indexed.contains(&id)
    })
}

fn template_selection(plan: &Plan, mut arms: BTreeMap<u32, usize>) -> BTreeMap<u32, usize> {
    let guards = name_guards(plan);
    arms.retain(|id, _| !guards.short_circuit.contains(id));
    arms
}

pub(crate) fn route_name_guard(plan: &Plan, code: Code) -> Option<bool> {
    // Route-name comparisons, booleans and their branches are invariant until
    // the cold session retires. Short-circuit and/or save an operand in a local.
    // Transitive derive reads must prove the same property.
    let ops = active::walk(plan, vec![code]);
    ops.iter()
        .all(|i| match i.op {
            Opcode::LoadSlot => plan.router.is_some_and(|r| r.0 == i.args[0] as u32),
            Opcode::Field => i.args[0] == 1,
            Opcode::Call => i.args[0] == Stdlib::Top as u64,
            Opcode::Str
            | Opcode::Bool
            | Opcode::LoadDerive
            | Opcode::Eq
            | Opcode::Ne
            | Opcode::Not
            | Opcode::BindLocal
            | Opcode::LoadLocal
            | Opcode::DropLocal
            | Opcode::Jump
            | Opcode::JumpIfFalse
            | Opcode::Return => true,
            _ => false,
        })
        .then(|| ops.iter().any(|i| i.op == Opcode::BindLocal))
}

pub(crate) fn selection(plan: &Plan, runner: &Runner<()>) -> BTreeMap<u32, usize> {
    let guards = name_guards(plan);
    if guards.indexed.is_empty() && guards.other.is_empty() {
        return BTreeMap::new();
    }
    let name = route_name(runner).ok();
    #[cfg(test)]
    let name = name.filter(|_| !plan.facts.publication_work.scan_name_guards);
    let indexed = name.as_deref().and_then(|name| guards.by_name.get(name));
    let select = |env: &vm::Env<'_>| {
        let mut selected: BTreeMap<_, _> = guards
            .other
            .iter()
            .chain(indexed.into_iter().flatten())
            .chain(
                name.is_none()
                    .then_some(&guards.indexed)
                    .into_iter()
                    .flatten(),
            )
            .filter_map(|&id| {
                // These guards only read the root router's current route name.
                #[cfg(test)]
                {
                    let count = &plan.facts.publication_work.name_guard_evaluations;
                    count.set(count.get() + 1);
                }
                let value = vm::eval(plan.code(plan.regions[id as usize].subject), env, &[])
                    .ok()?
                    .value;
                let Value::Bool(value) = value else {
                    return None;
                };
                Some((id, usize::from(!value)))
            })
            .collect();
        if name.is_some() && !guards.indexed.is_empty() {
            selected.insert(SPARSE_NAME_GUARDS, 0);
        }
        #[cfg(test)]
        {
            let count = &plan.facts.publication_work.name_guard_selections;
            count.set(count.get() + selected.len());
        }
        selected
    };
    runner
        .kernel()
        .roots()
        .first()
        .and_then(|&view| runner.read_at(view, select))
        .or_else(|| with_evaluation(plan, runner, None, select).ok())
        .unwrap_or_default()
}

pub(crate) fn evaluate(plan: &Plan, runner: &Runner<()>, code: Code) -> Result<Value, String> {
    evaluate_with(plan, runner, code, None).map(|v| v.value)
}

fn evaluate_with(
    plan: &Plan,
    runner: &Runner<()>,
    code: Code,
    demand: Option<&dyn vm::Demand>,
) -> Result<vm::Outcome, String> {
    with_evaluation(plan, runner, demand, |env| {
        vm::eval(plan.code(code), env, &[]).map_err(|e| format!("Region evaluation: {e:?}"))
    })?
}

fn with_evaluation<T>(
    plan: &Plan,
    runner: &Runner<()>,
    demand: Option<&dyn vm::Demand>,
    read: impl FnOnce(&vm::Env<'_>) -> T,
) -> Result<T, String> {
    let slots = plan
        .slots
        .iter()
        .map(|s| {
            runner
                .slot(plan.str(s.name))
                .cloned()
                .ok_or("Region root state is absent")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let strings = vm::intern(plan);
    let derives = plan
        .derives
        .iter()
        .map(|d| runner.derive(plan.str(d.name)).cloned())
        .collect::<Vec<_>>();
    let routing = plan.evaluation_router()?;
    let env = vm::Env {
        demand,
        plan,
        strings: &strings,
        router: routing.as_deref(),
        lists: None,
        format: None,
        geometry: None,
        slots: &slots,
        derives: &derives,
        resources: (&[][..]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.,
        pending_resources: (&[][..]).into(),
        current_resources: (&[][..]).into(),
        failed_resources: (&[][..]).into(),
        failed_why: (&[][..]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[][..]).into(),
    };
    Ok(read(&env))
}

struct TimerReads;

impl vm::Demand for TimerReads {
    fn read(&self, _: vm::Read, _: &vm::Env<'_>) {}

    fn derive(&self, id: u32, env: &vm::Env<'_>, pc: usize) -> Result<vm::Outcome, vm::Trap> {
        let value = env.derives[id as usize]
            .clone()
            .ok_or(vm::Trap::Malformed { pc })?;
        Ok(vm::Outcome {
            value,
            ..Default::default()
        })
    }
}

// A pattern document knows its route name even when its parameters and query
// are supplied by the URL that opens it.
fn only_route_names(plan: &Plan, gate: Code, router: u64) -> bool {
    let is_top = |op: vm::Instruction| op.op == Opcode::Call && op.args[0] == Stdlib::Top as u64;
    let is_router = |op: vm::Instruction| op.op == Opcode::LoadSlot && op.args[0] == router;
    let is_name = |op: vm::Instruction| op.op == Opcode::Field && op.args[0] == 1;
    let instructions = |code| vm::instructions(plan.code(code)).map(Result::unwrap);
    let mut pending = vec![gate];
    let mut seen = BTreeSet::new();
    while let Some(body) = pending.pop() {
        if !seen.insert((body.offset, body.len)) {
            continue;
        }
        let mut ops = instructions(body).peekable();
        while let Some(op) = ops.next() {
            if is_router(op) && !(ops.next().is_some_and(is_top) && ops.next().is_some_and(is_name))
            {
                return false;
            }
            if op.op == Opcode::LoadDerive {
                let body = plan.derives[op.args[0] as usize].body;
                let mut derive = instructions(body);
                let projects_name = ops.peek().copied().is_some_and(is_name)
                    && derive.next().is_some_and(is_router)
                    && derive.next().is_some_and(is_top)
                    && derive.next().is_some_and(|op| op.op == Opcode::Return);
                if !projects_name {
                    pending.push(body);
                }
            }
        }
    }
    true
}

fn cold_timers(plan: &Plan, runner: &Runner<()>, dynamic_url: bool) -> Vec<usize> {
    if plan.timers.is_empty() {
        return Vec::new();
    }
    let varying_url = dynamic_url || !plan.query_params.is_empty();
    #[cfg(test)]
    let entry = match top(runner).expect("A cold timer belongs to a route") {
        Value::Record(fields) => fields[2].as_str().expect("A route has a URL").to_owned(),
        _ => panic!("A cold timer belongs to a route entry"),
    };
    let mut waiting = plan
        .timers
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let reads = false_gate_slots(
                plan,
                runner,
                t.gate,
                varying_url,
                #[cfg(test)]
                &entry,
            );
            (i, reads)
        })
        .collect::<Vec<_>>();
    let mut writers = written_slots(&active::walk(
        plan,
        node_codes(plan, true, &BTreeSet::new()),
    ));
    let mut live = vec![false; waiting.len()];
    // Only a timer reached from a true or unknown gate can write a slot.
    loop {
        let before = waiting.len();
        waiting.retain(|(i, reads)| {
            if reads
                .as_ref()
                .is_some_and(|reads| reads.is_disjoint(&writers))
            {
                return true;
            }
            let action = plan.action(plan.timers[*i].action);
            writers.extend(active::access(plan, action.body, Opcode::StoreSlot));
            live[*i] = true;
            false
        });
        if waiting.len() == before {
            break;
        }
    }
    live.into_iter()
        .enumerate()
        .filter_map(|(i, enabled)| enabled.then_some(i))
        .collect()
}

fn written_slots(ops: &[vm::Instruction]) -> BTreeSet<u32> {
    ops.iter()
        .filter(|op| op.op == Opcode::StoreSlot)
        .map(|op| op.args[0] as u32)
        .collect()
}

fn false_gate_slots(
    plan: &Plan,
    runner: &Runner<()>,
    gate: Code,
    varying_url: bool,
    #[cfg(test)] entry: &str,
) -> Option<BTreeSet<u32>> {
    #[cfg(test)]
    plan.facts.publication_work.record_timer_guard(entry);
    let result = evaluate_with(plan, runner, gate, Some(&TimerReads)).ok()?;
    if result.value != Value::Bool(false) {
        return None;
    }
    let router = plan.router.map(|id| u64::from(id.0));
    let stable_route = !varying_url || router.is_some_and(|id| only_route_names(plan, gate, id));
    let mut reads = BTreeSet::new();
    let mut track = |id| {
        if Some(id) == router {
            return stable_route;
        }
        reads.insert(id as u32);
        true
    };
    // Follow the loads the VM actually took through the guard. Settled derives
    // supply their values as usual and contribute their transitive dependencies.
    let known = result.reads.iter().all(|&(op, id)| match op {
        Opcode::LoadSlot => track(id),
        Opcode::LoadDerive => active::walk(plan, vec![plan.derives[id as usize].body])
            .iter()
            .all(|op| match op.op {
                Opcode::LoadSlot => track(op.args[0]),
                Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound | Opcode::LoadParam => {
                    false
                }
                Opcode::Call => op.args[0] != Stdlib::PerformanceNow as u64,
                _ => true,
            }),
        _ => false,
    });
    known.then_some(reads)
}

const LOADER: &str = include_str!("region-loader.js");
const PRESS_LOADER: &str = include_str!("region-press.js");
fn quote_rows(rows: &[[serde_json::Value; 3]]) -> String {
    crate::sanitize::escape_inline_script(&serde_json::to_string(rows).unwrap())
}

/// The binding a shared region module declares as its first statement: the continuation its
/// loader opens. The host reads it there and refuses a record that names another.
const CONTINUATION: &str = "regionContinuation";

fn continuation_declaration(kernel: &str) -> String {
    format!("const {CONTINUATION}={};", resource::quote(kernel))
}

/// `kernel` is the expression the loader opens the continuation by.
fn loader_from(
    source: &str,
    kernel: &str,
    data: &str,
    hints: &str,
    source_row: Option<&str>,
    redirects: bool,
) -> Result<String, String> {
    let mut js = String::new();
    let mut rest = source;
    let entry = source_row.map(|i| ("/*region.source*/", i));
    let redirect_slots = [
        ("/*region.redirects*/", hints),
        (
            "/*region.hints*/",
            if hints.is_empty() {
                ""
            } else {
                ",regionHints:hints"
            },
        ),
    ];
    for (slot, value) in std::iter::once(("/*region.data*/", data))
        .chain(entry.filter(|_| redirects))
        .chain(std::iter::once(("/*region.kernel*/", kernel)))
        .chain(entry.filter(|_| !redirects))
        .chain(redirects.then_some(redirect_slots).into_iter().flatten())
    {
        let (head, tail) = rest
            .split_once(slot)
            .filter(|_| source.matches(slot).count() == 1)
            .ok_or_else(|| format!("Region loader needs one {slot} slot in order"))?;
        js.push_str(head);
        js.push_str(value);
        rest = tail;
    }
    js.push_str(rest);
    Ok(js)
}

fn loader(
    kernel: &str,
    full_manifest: &str,
    hints: &str,
    press: Option<&PressRows>,
    fallback: bool,
    redirects: bool,
    literal_build: bool,
    integrity: bool,
) -> Result<String, String> {
    let single = !redirects && press.is_some_and(|rows| rows.single);
    let (template, manifest, source_row, aliases) = match press {
        Some(rows) => (
            PRESS_LOADER,
            rows.manifest.as_str(),
            (!single).then_some("source"),
            rows.aliases,
        ),
        None => (LOADER, full_manifest, None, false),
    };
    let source = loader_template(template, fallback, aliases, single, redirects, integrity);
    let source = crate::routes::select_template(&source, "literal", literal_build);
    let source: String = source.lines().map(str::trim).collect();
    // The press loader is one module an app's documents share: each passes its root, its state
    // and its route's row. It, and the shared URL module that holds the verifying loader, open
    // the continuation they declare first; an inline loader names it in place.
    let mut js = match press {
        Some(_) => continuation_declaration(kernel) + "export default(r,regionState,source)=>{",
        None => GUARD[usize::from(literal_build)].to_owned(),
    };
    let kernel = match press.is_some() || integrity {
        true => CONTINUATION.to_owned(),
        false => resource::quote(kernel),
    };
    if integrity {
        js.push_str("if(!document.createElement('link').relList.supports('modulepreload'))return;const loadRegion=regionState.loadTemplate;");
    }
    if literal_build {
        js.extend(include_str!("literal-door.js").lines().map(str::trim));
    }
    js.push_str(&loader_from(
        &source, &kernel, manifest, hints, source_row, redirects,
    )?);
    js.truncate(js.trim_end().len());
    if press.is_some() {
        js.push('}');
    } else if literal_build {
        js.push_str(literal::DOOR_HANDLER);
    } else {
        js.push_str("},handler(){if(!activate)throw Error('Region navigation needs precommit handlers');activate();}});};\nnavigation.addEventListener('navigate',regionDoor);");
    }
    js.push('\n');
    Ok(js)
}

fn loader_template(
    template: &str,
    fallback: bool,
    aliases: bool,
    single: bool,
    redirects: bool,
    integrity: bool,
) -> String {
    let source = crate::routes::select_template(template, "integrity", integrity);
    let source = crate::routes::select_template(&source, "fallback", fallback);
    let source = crate::routes::select_template(&source, "aliases", aliases);
    let source = crate::routes::select_template(&source, "single", single);
    crate::routes::select_template(&source, "redirect", redirects)
}

/// The navigation guard of a boot, as it returns before any door is attached.
const GUARD: [&str; 2] = ["if(!window.navigation)return;", literal::DOOR_GUARD];

pub(crate) fn included(
    plan: &Plan,
    mut parent: Option<exact_plan::NodesId>,
    mut arm: Option<exact_plan::ArmsId>,
) -> bool {
    loop {
        while let Some(id) = arm {
            let region = plan.region(plan.arm(id).region);
            if !plan.baked_arm(id)
                || plan
                    .route_arm(plan.arm(id).region.0)
                    .is_some_and(|n| region.arms.iter().nth(n) != Some(id))
            {
                return false;
            }
            arm = region.arm;
        }
        let Some(id) = parent else {
            return true;
        };
        let node = plan.node(id);
        parent = node.parent;
        arm = node.arm;
    }
}
pub(crate) fn handlers(plan: &Plan) -> Vec<exact_plan::EventKind> {
    plan.nodes
        .iter()
        .filter(|n| included(plan, n.parent, n.arm))
        .flat_map(|n| n.handlers.iter())
        .map(|h| plan.handler(h).event)
        .filter(|e| plan.facts.cold_region.is_none() || *e != exact_plan::EventKind::Navigate)
        .collect()
}
pub(crate) fn handler_count(plan: &Plan) -> usize {
    let count = &plan.facts.route_handlers;
    *count.get_or_init(|| handlers(plan).len())
}
pub(crate) fn codes(plan: &Plan) -> Vec<Code> {
    codes_for(plan, plan.facts.cold_region.is_some(), &BTreeSet::new())
}

fn codes_for(plan: &Plan, cold: bool, stack_views: &BTreeSet<usize>) -> Vec<Code> {
    let mut codes = node_codes(plan, cold, stack_views);
    if cold {
        codes.extend(
            plan.timers
                .iter()
                .flat_map(|timer| timer_codes(plan, timer)),
        );
    }
    codes
}

fn timer_codes(plan: &Plan, timer: &exact_plan::TimersRow) -> [Code; 3] {
    [timer.gate, timer.key, plan.action(timer.action).body]
}

fn node_codes(plan: &Plan, cold: bool, stack_views: &BTreeSet<usize>) -> Vec<Code> {
    let mut codes = Vec::new();
    for n in plan
        .nodes
        .iter()
        .filter(|n| included(plan, n.parent, n.arm))
    {
        codes.extend(n.bindings.iter().map(|b| plan.binding(b).expr));
        for h in n
            .handlers
            .iter()
            .map(|h| plan.handler(h))
            .filter(|h| !cold || h.event != exact_plan::EventKind::Navigate)
        {
            codes.push(plan.action(h.action).body);
            codes.extend(h.args.iter().map(|a| plan.arg(a).expr));
        }
    }
    for (id, region) in plan.regions.iter().enumerate() {
        if included(plan, region.parent, region.arm) {
            if !stack_views.contains(&id)
                && !plan
                    .baked_arms()
                    .contains_key(&exact_plan::RegionsId(id as u32))
            {
                codes.push(region.subject);
            }
            codes.push(region.key);
        }
    }
    codes
}

#[cfg(test)]
#[path = "regions_continuation_tests.rs"]
mod continuation_tests;

#[cfg(test)]
#[path = "shared_document_tests.rs"]
mod shared_document_tests;
#[cfg(test)]
#[path = "regions_tests.rs"]
mod tests;
