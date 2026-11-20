//! Pattern documents and their URL projection (LLP 1172.011).
use crate::{
    active::events::replace_once,
    census::Census,
    diagnostic::{refusal, STATIC},
    plan::Plan,
    projection::Page,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
#[path = "route_requests.rs"]
pub(crate) mod requests;

pub(crate) fn input(plan: &Plan) -> bool {
    plan.router.is_some()
        && (plan
            .handlers
            .iter()
            .any(|h| h.event == exact_plan::EventKind::Navigate)
            || plan.bindings.iter().any(|b| {
                b.kind == exact_plan::BindingKind::Prop && b.id == exact_kernel::PropId::Href as u16
            }))
}
pub(crate) fn address(plan: &Plan, raw: &str) -> Result<String, String> {
    use exact_location::{Kind, Param, Place, Presentation, Route, Routes};
    let params: Vec<Vec<_>> = plan
        .routes
        .iter()
        .map(|r| {
            plan.str(r.pattern)
                .split('/')
                .filter_map(|s| s.strip_prefix(':').map(|n| (n, true)))
                .chain(plan.query_params.iter().map(|q| (plan.str(q.name), false)))
                .map(|(name, required)| Param {
                    name,
                    kind: Kind::Text,
                    required,
                })
                .collect()
        })
        .collect();
    let rows: Vec<_> = plan
        .routes
        .iter()
        .zip(&params)
        .filter(|(r, _)| !r.notfound)
        .map(|(r, params)| Route {
            name: plan.str(r.name),
            pattern: plan.str(r.pattern),
            params,
            places: &[Place::Main],
            contexts: &[],
            default_context: None,
            outlets: &[],
            parent: r.parent.map(|p| plan.str(plan.routes[p.0 as usize].name)),
            presentation: Presentation::Column,
        })
        .collect();
    let table = Routes::new(&rows).map_err(|e| e.to_string())?;
    match table.open(raw) {
        Ok(value) => table.url(&value).map_err(|e| e.to_string()),
        Err(error)
            if error.reason == exact_location::Reason::UnknownRoute
                && plan.routes.iter().any(|r| r.notfound) =>
        {
            table.unmatched_url(raw).map_err(|e| e.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}
pub(crate) fn href(plan: &Plan, raw: &str) -> Result<String, String> {
    let (base, fragment) = raw
        .split_once('#')
        .map_or((raw, None), |(b, f)| (b, Some(f)));
    let base = if base.is_empty() {
        String::new()
    } else if plan.router.is_some() && base.starts_with('/') && !base.starts_with("//") {
        address(plan, base)?
    } else {
        exact_route::canonical(base)
    };
    Ok(base + &fragment.map_or(String::new(), |f| format!("#{f}")))
}
pub(crate) fn fragment_link(plan: &Plan, code: exact_plan::Code) -> bool {
    use exact_plan::{Opcode, SlotsId};
    let mut pending = vec![(None, code)];
    let mut seen = BTreeSet::new();
    let mut slots = BTreeSet::new();
    while let Some((destination, code)) = pending.pop() {
        if !seen.insert((destination, code.offset, code.len)) {
            continue;
        }
        let Some(sources) = fragment_sources(plan, code, destination) else {
            return true;
        };
        if sources.raw {
            return true;
        }
        for id in sources.derives {
            pending.push((None, plan.derives[id as usize].body));
        }
        for id in sources.slots {
            if !slots.insert(id) {
                continue;
            }
            let slot = &plan.slots[id as usize];
            if plan.router == Some(SlotsId(id))
                || slot.persist
                || plan.mutations.iter().any(|m| m.slot == SlotsId(id))
            {
                return true;
            }
            pending.push((None, slot.init));
            let writes = plan.facts.href_writes.get_or_init(|| {
                let mut writes = BTreeMap::<_, Vec<_>>::new();
                for action in &plan.actions {
                    for slot in crate::active::access(plan, action.body, Opcode::StoreSlot) {
                        writes.entry(slot).or_default().push(action.body);
                    }
                }
                writes
            });
            if let Some(bodies) = writes.get(&id) {
                pending.extend(bodies.iter().map(|&body| (Some(id), body)));
            }
        }
    }
    false
}

#[derive(Clone, Default)]
struct FragmentSources {
    raw: bool,
    slots: BTreeSet<u32>,
    derives: BTreeSet<u32>,
}

impl FragmentSources {
    fn raw(raw: bool) -> Self {
        Self {
            raw,
            ..Self::default()
        }
    }

    fn extend(&mut self, other: Self) {
        self.raw |= other.raw;
        self.slots.extend(other.slots);
        self.derives.extend(other.derives);
    }
}

#[derive(Clone, Default)]
struct FragmentStack {
    values: Vec<FragmentSources>,
    locals: Vec<FragmentSources>,
}

impl FragmentStack {
    fn join(&mut self, incoming: Self) -> Option<()> {
        if self.values.len() != incoming.values.len() || self.locals.len() != incoming.locals.len()
        {
            return None;
        }
        for (value, other) in self
            .values
            .iter_mut()
            .chain(&mut self.locals)
            .zip(incoming.values.into_iter().chain(incoming.locals))
        {
            value.extend(other);
        }
        Some(())
    }
}

// Follow the value returned by an expression or written to the requested slot.
// A branch test selects a value without contributing any characters to it.
fn fragment_sources(
    plan: &Plan,
    code: exact_plan::Code,
    destination: Option<u32>,
) -> Option<FragmentSources> {
    use exact_plan::{Opcode as O, Stdlib as F, StrId};
    let mut output = FragmentSources::default();
    let mut stack = Some(FragmentStack::default());
    let mut joins = BTreeMap::<usize, FragmentStack>::new();
    for op in exact_runner::vm::instructions(plan.code(code)) {
        let op = op.ok()?;
        if let Some(incoming) = joins.remove(&op.pc) {
            if let Some(stack) = &mut stack {
                stack.join(incoming)?;
            } else {
                stack = Some(incoming);
            }
        }
        let Some(current) = &mut stack else { continue };
        let id = op.args[0] as u32;
        let values = &mut current.values;
        let (arity, result) = match op.op {
            O::Str => (
                0,
                Some(FragmentSources::raw(plan.str(StrId(id)).contains('#'))),
            ),
            O::LoadSlot => (
                0,
                Some(FragmentSources {
                    slots: BTreeSet::from([id]),
                    ..Default::default()
                }),
            ),
            O::LoadDerive => (
                0,
                Some(FragmentSources {
                    derives: BTreeSet::from([id]),
                    ..Default::default()
                }),
            ),
            O::LoadResource
            | O::LoadParam
            | O::LoadItem
            | O::LoadBound
            | O::FailureResource
            | O::FailureMutation => (0, Some(FragmentSources::raw(true))),
            O::Number
            | O::Bool
            | O::None
            | O::Unit
            | O::LoadIndex
            | O::PendingResource
            | O::FailedResource
            | O::CurrentResource
            | O::PendingMutation
            | O::FailedMutation => (0, Some(FragmentSources::default())),
            O::BindLocal => {
                current.locals.push(values.pop()?);
                continue;
            }
            O::DropLocal => {
                current.locals.pop()?;
                continue;
            }
            O::LoadLocal => (0, Some(current.locals.get(id as usize)?.clone())),
            O::StoreSlot => {
                let value = values.pop()?;
                if destination == Some(id) {
                    output.extend(value);
                }
                continue;
            }
            O::Return => {
                if destination.is_none() {
                    output.extend(values.pop()?);
                }
                stack = None;
                continue;
            }
            O::Call => {
                let function = F::from_wire(id as u8)?;
                (
                    function.arity(),
                    match function {
                        F::EncodeURIComponent | F::EncodeRouteSegment => {
                            Some(FragmentSources::default())
                        }
                        F::SearchParam | F::Fragment | F::T => Some(FragmentSources::raw(true)),
                        _ => None,
                    },
                )
            }
            O::Map => (1, Some(FragmentSources::raw(true))),
            O::Field | O::Some | O::Unwrap | O::Filter => (1, None),
            O::Neg | O::Not => (1, Some(FragmentSources::default())),
            O::Concat => (2, None),
            O::Add
            | O::Sub
            | O::Mul
            | O::Div
            | O::Rem
            | O::Eq
            | O::Ne
            | O::Lt
            | O::Le
            | O::Gt
            | O::Ge => (2, Some(FragmentSources::default())),
            O::Record => (
                plan.type_(exact_plan::TypesId(id)).fields.len as usize,
                None,
            ),
            O::List => (id as usize, None),
            O::NativeProps => (id as usize * 2, None),
            O::JumpIfFalse | O::Pop | O::Send | O::Command => {
                let arity = match op.op {
                    O::Send => op.args[2],
                    O::Command => op.args[1],
                    _ => 1,
                };
                values.truncate(values.len().checked_sub(arity as usize)?);
                (0, None)
            }
            O::Jump | O::JumpIfNone | O::Refresh => (0, None),
        };
        let first = values.len().checked_sub(arity)?;
        if let Some(result) = result {
            values.truncate(first);
            values.push(result);
        } else if matches!(
            op.op,
            O::Call | O::Concat | O::Record | O::List | O::NativeProps
        ) {
            let mut result = FragmentSources::default();
            for value in values.drain(first..) {
                result.extend(value);
            }
            values.push(result);
        }
        if matches!(
            op.op,
            O::Jump | O::JumpIfFalse | O::JumpIfNone | O::Map | O::Filter
        ) {
            let target = id as usize;
            if target <= op.pc {
                return None;
            }
            if let Some(incoming) = joins.get_mut(&target) {
                incoming.join(current.clone())?;
            } else {
                joins.insert(target, current.clone());
            }
        }
        if matches!(op.op, O::Jump | O::Map | O::Filter) {
            stack = None;
        }
    }
    if !joins.is_empty() {
        return None;
    }
    Some(output)
}

fn fragment_href(source: &str) -> Result<String, String> {
    let base = replace_once(source, "function routeHref(", "function routeHrefBase(")?;
    Ok(base+"function routeHref(raw){const at=raw.indexOf('#');if(at<0)return routeHrefBase(raw);const path=raw.slice(0,at);return(path?routeHrefBase(path):'')+raw.slice(at);}")
}
pub(crate) fn href_helper(plan: &Plan) -> Result<String, String> {
    let source = include_str!("route-href.js");
    if plan.facts.fragment_href.get() {
        fragment_href(source)
    } else {
        Ok(source.into())
    }
}
fn navigation_helpers(plan: &Plan, scroll: bool) -> Result<String, String> {
    let authored = plan
        .handlers
        .iter()
        .any(|h| h.event == exact_plan::EventKind::Navigate);
    let (mode, reset) = if scroll {
        ("scroll:'manual',", "routeScrollRestore(false);")
    } else {
        ("", "")
    };
    let mut js = checked_route_hooks(
        include_str!("route-links.js").into(),
        &[
            (
                "/*action*/",
                if authored && crate::active::events::hover(plan) {
                    "if(owner){if(!owner._retired)owner._navigateRun({location:raw,stopPropagation(){}});return;}"
                } else if authored {
                    "if(owner){owner._navigateRun({location:raw,stopPropagation(){}});return;}"
                } else {
                    ""
                },
            ),
            (
                "/*owner*/",
                if authored {
                    "let owner=anchor;while(owner&&!owner._navigateRun)owner=owner.parentElement;owner??=r.querySelector('[data-route-navigate]');"
                } else {
                    "const owner=null;"
                },
            ),
        ],
    )?;
    js.push_str(
        &[
            "  event.intercept({focusReset:'manual',",
            mode,
            "handler(){traversing='link';try{routeInput(destination,owner);}finally{traversing=false;",
            reset,
            "}}});\n});\n",
        ]
        .concat(),
    );
    if plan.facts.route_href.get() {
        js = href_helper(plan)? + &js;
    }
    Ok(js)
}
#[test]
fn seeded_navigation_hooks_refuse_missing_and_duplicate_anchors() {
    let original = include_str!("route-links.js");
    for anchor in ["/*action*/", "/*owner*/"] {
        for replacement in [String::new(), anchor.repeat(2)] {
            let source = original.replacen(anchor, &replacement, 1);
            assert!(checked_route_hooks(source, &[(anchor, "")]).is_err());
        }
    }
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.router.is_some()
        && (plan
            .handlers
            .iter()
            .any(|h| h.event == exact_plan::EventKind::Navigate)
            || expanded(plan) && client(plan)
            || crate::admission::clock::enabled(plan)
            || crate::window_mode::enabled(plan)
            || plan
                .routes
                .iter()
                .any(|r| plan.str(r.pattern).contains(':'))
            || !plan.query_params.is_empty()
            || crate::url_inputs::needed(plan)
            || visit_state(plan))
}
type DocumentResult =
    Result<(Vec<(String, String)>, Vec<u8>, Vec<String>), Box<exact_diag::Diagnostic>>;

pub(crate) fn documents(plan: &Plan, exact_paths: bool) -> DocumentResult {
    let mut documents = vec![];
    let mut rows = vec![];
    let mut shells = vec![];
    for (i, r) in plan.routes.iter().enumerate() {
        let pattern = plan.str(r.pattern);
        if !plan.str(r.pages).is_empty() {
            return Err(refusal(
                STATIC,
                format!("Route {pattern} needs page enumeration"),
                "Use one shell document per route pattern",
            )
            .into());
        }
        if r.notfound {
            if r.render != exact_plan::RenderPolicy::Build && !joined(plan) {
                return Err(refusal(
                    STATIC,
                    "Authored notfound route needs build-time rendering",
                    "Declare notfound with render=build and a static view",
                )
                .into());
            }
            documents.push((
                format!(
                    "/{}",
                    vec![
                        "__exact_notfound";
                        plan.routes
                            .iter()
                            .map(|r| plan.str(r.pattern).split('/').count())
                            .max()
                            .unwrap()
                            + 1
                    ]
                    .join("/")
                ),
                "404.html".into(),
            ));
            continue;
        }
        let parameter = pattern.split('/').any(|s| s.starts_with(':'));
        if exact_paths && parameter {
            return Err(refusal(
                STATIC,
                format!("Route {pattern} needs a pattern-capable host"),
                "Deploy this publication to a host that reads routes.json",
            )
            .into());
        }
        let document = if parameter {
            let file = format!("routes/{i}.html");
            shells.push(file.clone());
            file
        } else if pattern == "/" {
            "index.html".into()
        } else {
            format!("{}/index.html", pattern.trim_matches('/'))
        };
        let sample = pattern
            .split('/')
            .map(|s| {
                if s.starts_with(':') {
                    "__exact_param"
                } else {
                    s
                }
            })
            .collect::<Vec<_>>()
            .join("/");
        if !parameter && pattern != "/" {
            let escaped = pattern
                .bytes()
                .map(|b| {
                    if b == b'/' {
                        "/".into()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect::<String>();
            rows.push(
                json!({"pattern":escaped,"document":document,"status":308,"redirect":pattern}),
            );
        }
        documents.push((sample, document.clone()));
        rows.push(json!({"pattern":pattern,"document":document}));
    }
    Ok((documents, serde_json::to_vec(&rows).unwrap(), shells))
}
pub(crate) fn prelude(plan: &Plan, covered_in_head: bool) -> String {
    crate::output::covering_script_if(joined(plan) && !covered_in_head) + &url_prelude(plan)
}

fn url_prelude(plan: &Plan) -> String {
    let mut names = vec![];
    for r in &plan.routes {
        for name in plan
            .str(r.pattern)
            .split('/')
            .filter_map(|p| p.strip_prefix(':'))
        {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    let rows=plan.routes.iter().map(|r|{
        let parts:Vec<&str>=if r.notfound || plan.str(r.pattern)=="/"{vec![]}else{plan.str(r.pattern).trim_start_matches('/').split('/').collect()};
        // A literal is printed in the engine's spelling, written only where it differs from the pattern.
        let spell:Vec<String>=parts.iter().map(|p|if p.starts_with(':'){(*p).into()}else{exact_route::canonical(&format!("/{p}"))[1..].into()}).collect();
        let mut row=json!({"name":plan.str(r.name),"parts":parts,"parent":r.parent.map(|p|p.0),"notfound":r.notfound});
        if spell.iter().zip(&parts).any(|(a,b)|a!=b){row["spell"]=json!(spell);}
        row}).collect::<Vec<_>>();
    let spelling = rows.iter().any(|row| row.get("spell").is_some());
    let data = json!({"routeRows":rows,"paramNames":names,"queryNames":plan.query_params.iter().map(|q|plan.str(q.name)).collect::<Vec<_>>()});
    let url = select_template(include_str!("route-url.js"), "spelling", spelling);
    let url = select_template(&url, "path-params", !names.is_empty());
    let url = select_template(&url, "query-params", !plan.query_params.is_empty());
    let url = select_template(&url, "fallback", plan.routes.iter().any(|r| r.notfound));
    format!(
        "const {{routeRows,paramNames,queryNames}}={};{}{}{}",
        data.to_string().replace('<', "\\u003c"),
        include_str!("route-url-input.js")
            .lines()
            .map(str::trim)
            .collect::<String>(),
        if prelude_encodes(plan) {
            ROUTE_ENCODER.trim_end()
        } else {
            ""
        },
        url.lines().map(str::trim).collect::<String>()
    )
}

const ROUTE_ENCODER: &str = include_str!("route-url-encode.js");

fn prelude_encodes(plan: &Plan) -> bool {
    !plan.query_params.is_empty()
        || plan.routes.iter().any(|route| {
            route.notfound
                || plan
                    .str(route.pattern)
                    .split('/')
                    .any(|p| p.starts_with(':'))
        })
}

pub(crate) fn encoder(plan: &Plan, has_url_prelude: bool) -> &'static str {
    if plan.facts.route_encode.get() && !(has_url_prelude && prelude_encodes(plan)) {
        ROUTE_ENCODER.trim_end()
    } else {
        ""
    }
}

/// Whether a document's URL can differ from the one the build settled: a pattern with a parameter,
/// the not-found page, a declared query or a location read. Any other stateless document ships no script.
pub(crate) fn varies(plan: &Plan, sample: &str) -> bool {
    stateful(plan)
        || sample.contains("__exact_")
        || !plan.query_params.is_empty()
        || crate::url_inputs::needed(plan)
}
pub(crate) fn stateful(plan: &Plan) -> bool {
    (input(plan) && enabled(plan) || crate::resource::sources::platforms(plan))
        || visit_state(plan)
        || crate::admission::clock::enabled(plan)
        || joined(plan)
        || crate::window_mode::enabled(plan)
        || (!plan.handlers.is_empty()
            && plan.resources.len() == 1
            && plan.mutations.len() == 1
            && plan.type_(plan.resources[0].ty).kind == exact_plan::TypeKind::Record)
}
pub(crate) fn admit(plan: &Plan) -> Result<(), Box<exact_diag::Diagnostic>> {
    if visit_state(plan)
        && plan.handlers.iter().any(|h| {
            exact_runner::vm::instructions(plan.code(plan.action(h.action).body))
                .any(|i| i.is_ok_and(|i| i.op == exact_plan::Opcode::Refresh))
        })
    {
        return Err(refusal(
            STATIC,
            "Unsupported pair: resource refresh + scalar routes. Scalar routed refresh needs transactional action lowering",
            "Use a mutation refresh or add transactional scalar route actions",
        )
        .into());
    }
    if expanded(plan)
        && !plan.mutations.is_empty()
        && plan
            .handlers
            .iter()
            .any(|h| h.event == exact_plan::EventKind::Input && h.args.len > 0)
    {
        return Err(refusal(
            STATIC,
            "Routed inputs with captured arguments and mutations need parameter-frame lowering",
            "Move the mutation or the captured input argument outside the child component",
        )
        .into());
    }
    if !stateful(plan)
        && (!plan.resources.is_empty()
            || !plan.mutations.is_empty()
            || !plan.handlers.is_empty()
            || plan.slots.len() != 1)
    {
        return Err(refusal(
            STATIC,
            "Routed state needs visit-owned history and retirement lowering",
            "Keep this route awaited until the emitted movement and cancellation comparison passes",
        )
        .into());
    }
    if plan
        .routes
        .iter()
        .filter(|r| !r.notfound && r.parent.is_none())
        .count()
        == 0
    {
        return Err(refusal(
            STATIC,
            "URL shells need a route root",
            "Declare a literal tab root",
        )
        .into());
    }
    Ok(())
}
pub(crate) fn script(plan: &Plan, page: &mut Page, census: &mut Census) -> Result<(), String> {
    if !census.development {
        admit(plan).map_err(|d| d.message.clone())?;
    }
    if census.development || stateful(plan) {
        let mut lowered = exact_plan::Plan::clone(plan);
        // Input is installed by the DOM node; the event wrapper below supplies its scalar.
        let mut route_inputs = BTreeSet::new();
        if !census.development && expanded(plan) && plan.mutations.is_empty() {
            let cold_handlers = plan.facts.cold_region.as_ref().map(|_| {
                plan.nodes
                    .iter()
                    .filter(|node| crate::regions::included(plan, node.parent, node.arm))
                    .flat_map(|node| node.handlers.iter().map(|id| id.0 as usize))
                    .collect::<BTreeSet<_>>()
            });
            for (i, h) in lowered.handlers.iter_mut().enumerate() {
                if h.event == exact_plan::EventKind::Input
                    && cold_handlers.as_ref().is_none_or(|ids| ids.contains(&i))
                    && !plan
                        .nodes
                        .iter()
                        .any(|n| n.handlers.len > 1 && n.handlers.iter().any(|h| h.0 as usize == i))
                {
                    h.event = exact_plan::EventKind::Press;
                    route_inputs.insert(i);
                }
            }
        }
        let mut selected = Plan::new(&lowered);
        selected.facts.development = census.development;
        selected.facts.route_inputs = route_inputs;
        selected.facts.live_shadow = plan.facts.live_shadow;
        selected.facts.viewport_bake = plan.facts.viewport_bake.clone();
        selected.facts.route_arms = plan.facts.route_arms.clone();
        selected.facts.authored_tab_keys = plan.facts.authored_tab_keys.clone();
        selected.facts.cold_region = plan.facts.cold_region.clone();
        crate::mutation::script(&selected, page, census, census.development, Some(plan))?;
        let mut script = std::mem::take(&mut page.activation);
        if !census.refusals.is_empty() {
            page.shape_data.clear();
            return Ok(());
        }
        if input(plan) && plan.facts.cold_region.is_none() {
            let end = "})();</script>";
            let body = script.strip_suffix(end).ok_or("route script wrapper")?;
            let helpers = navigation_helpers(&selected, !scroll_kinds(plan).is_empty())?;
            if census.split_regions {
                page.region_edits
                    .push(crate::regions::Edit::navigation(body.len(), &helpers)?);
            }
            script = format!("{body}{helpers}{end}");
        }
        page.activation = script;
        return Ok(());
    }
    let mut js = format!(
        "{}const r=document.currentScript.parentElement;{}",
        crate::expr::SCRIPT_START,
        prelude(plan, page.covered)
    );
    js.push_str("let nav;const routeTop=()=>nav;try{const d=routeURL(location.pathname+location.search,true);let depth=0,row=d.row;while(row.parent!==null){depth++;row=routeRows[row.parent];}nav=[d.row.notfound?1:depth,d.row.name,d.url,routeRows.find(r=>!r.notfound&&r.parent===null).name,paramNames.map(n=>d.params[n]),location.hash.slice(1)];if(location.pathname+location.search!==d.url)history.replaceState(history.state,'',d.url+location.hash);}catch(refusal){r.textContent=JSON.stringify(refusal);return;}const k='';");
    if expanded(plan) {
        js=js.replace("let nav;", "const roots=routeRows.filter(r=>!r.notfound&&r.parent===null);let nav;")
            .replace("d.row.notfound?1:depth", "d.row.notfound?roots.length:depth?roots.length+depth-1:roots.findIndex(r=>r.name===row.name)")
            .replace("routeRows.find(r=>!r.notfound&&r.parent===null).name", "(row.notfound?roots[0]:row).name");
    }
    let helper = if plan
        .regions
        .iter()
        .any(|r| r.kind == exact_plan::RegionKind::Each)
    {
        "function each("
    } else {
        "function patch("
    };
    let runtime = crate::resource::RUNTIME
        .split_once(helper)
        .unwrap()
        .1
        .split_once("r.exact=")
        .unwrap()
        .0;
    let runtime = format!("{helper}{runtime}").replace("node.onclick=row.press||null;", "");
    let runtime = crate::head::simple_patch(plan, &runtime, census)?;
    js.push_str(&crate::resource::each_runtime(plan, &runtime, false)?);
    let view = crate::resource::children(plan, None, None, census)?;
    js.push_str(crate::expr::finite_helper(plan));
    if plan.facts.route_href.get() {
        js.push_str(&href_helper(plan)?);
    }
    js.push_str("const view=()=>");
    js.push_str(&view);
    js.push_str(";patch(r,view());addEventListener('hashchange',()=>{nav[5]=location.hash.slice(1);patch(r,view());});})();</script>");
    page.activation = crate::expr::script(plan, js, false, true, census)?;
    Ok(())
}
pub(crate) fn call(
    plan: &Plan,
    f: exact_plan::Stdlib,
    stack: &mut Vec<String>,
) -> Result<String, String> {
    use exact_plan::Stdlib::*;
    let pop = |s: &mut Vec<String>| s.pop().ok_or("route argument".to_string());
    Ok(match f {
        EncodeRouteSegment => {
            plan.facts.route_encode.set(true);
            format!("((v)=>{{if(!v||v==='.'||v==='..'||/[\\/\\\\]/.test(v))throw Error('Use a non-empty path segment without separators');return urlEncode(v)}})({})",pop(stack)?)
        }
        Select => {
            let name = pop(stack)?; let nav = pop(stack)?;
            format!("routeMove('select',{nav},{name})")
        }
        Back => format!("routeMove('back',{},'')", pop(stack)?),
        Stack => format!("{}.stack", pop(stack)?),
        Top => {
            let router = pop(stack)?;
            if router == "nav" { "routeTop()".into() } else { format!("{router}.stack.at(-1)") }
        }
        SearchParam => {
            let name = pop(stack)?;
            let entry = pop(stack)?;
            format!("(new Map({entry}[2].split('?')[1]?.split('&').map(p=>p.split('=').map(decodeURIComponent))||[]).get({name})||'')")
        }
        Push | Replace | Go | Open => {
            let url = pop(stack)?;let nav = pop(stack)?;
            format!("routeMove({}, {nav}, {url})", crate::resource::quote(match f {Push=>"push",Replace=>"replace",Go=>"go",_=>"open"}))
        }
        Fragment => format!("{}[5]", pop(stack)?),
        _ => {
            return Err(format!("route {f:?} standard function"));
        }
    })
}

pub(crate) fn joined(plan: &Plan) -> bool {
    *plan.facts.joined.get_or_init(|| joined_fact(plan))
}
fn joined_fact(plan: &Plan) -> bool {
    let retained = plan.slots.len() > 1 || !plan.mutations.is_empty() || back_or_select(plan);
    (expanded(plan) && client(plan) && retained && !plan.handlers.is_empty())
        || !plan.handlers.is_empty()
            && plan.resources.len() == 2
            && plan.mutations.len() == 1
            && [exact_plan::TypeKind::List, exact_plan::TypeKind::Record]
                .into_iter()
                .all(|kind| {
                    plan.resources
                        .iter()
                        .filter(|r| plan.type_(r.ty).kind == kind)
                        .count()
                        == 1
                })
}

/// A visit frame and several roots are linked only by plans that use them.
pub(crate) fn expanded(plan: &Plan) -> bool {
    plan.slots.iter().any(|s| s.owner.is_some())
        || plan
            .routes
            .iter()
            .filter(|r| !r.notfound && r.parent.is_none())
            .count()
            > 1
        || back_or_select(plan)
}
pub(crate) fn select_template(source: &str, choice: &str, selected: bool) -> String {
    let start = format!("/*{choice}{{*/");
    let end = format!("/*}}{choice}*/");
    let mut out = String::new();
    let mut rest = source;
    while let Some((head, tail)) = rest.split_once(&start) {
        out.push_str(head);
        let (yes, tail) = tail.split_once("/*}else{*/").expect("route alternative");
        let (no, tail) = tail.split_once(&end).expect("route alternative end");
        out.push_str(if selected { yes } else { no });
        rest = tail;
    }
    out.push_str(rest);
    out
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum RouterOperand {
    Other,
    Live,
    PushOrReplace,
}

fn merge_router_operands(values: &mut [RouterOperand], other: &[RouterOperand]) -> Option<()> {
    if values.len() != other.len() {
        return None;
    }
    for (value, other) in values.iter_mut().zip(other) {
        if value != other {
            *value = RouterOperand::Other;
        }
    }
    Some(())
}

// Track only the origin of the router argument and statically join alternatives.
#[rustfmt::skip]
fn stores_move_live_router(
    plan: &Plan,
    code: &[exact_runner::vm::Instruction],
    router: u64,
) -> Option<()> {
    use RouterOperand::*;
    use exact_plan::{Opcode as O, Stdlib};
    let mut stack: Option<Vec<RouterOperand>> = Some(Vec::new());
    let mut destinations = std::collections::BTreeMap::<usize, Vec<RouterOperand>>::new();
    for inst in code {
        if let Some(branch) = destinations.remove(&inst.pc) {
            if let Some(values) = &mut stack {
                merge_router_operands(values, &branch)?;
            } else {
                stack = Some(branch);
            }
        }
        let Some(values) = &mut stack else { continue };
        let id = inst.args[0];
        let (pop, push) = match inst.op {
            O::Jump | O::JumpIfNone | O::DropLocal | O::Refresh | O::Return => (0, None),
            O::JumpIfFalse | O::Pop | O::BindLocal | O::StoreSlot => (1, None),
            O::Command => (inst.args[1], None),
            O::Send => (inst.args[2], None),
            O::Call => {
                let f = Stdlib::from_wire(id as u8)?;
                let first = values.len().checked_sub(f.arity())?;
                let direct =
                    matches!(f, Stdlib::Push | Stdlib::Replace) && values.get(first) == Some(&Live);
                (
                    f.arity() as u64,
                    Some(if direct { PushOrReplace } else { Other }),
                )
            }
            O::LoadSlot => (0, Some(if id == router { Live } else { Other })),
            O::Number | O::Bool | O::Str | O::None | O::Unit | O::LoadDerive | O::LoadResource
            | O::LoadParam | O::LoadItem | O::LoadIndex | O::LoadBound | O::LoadLocal
            | O::PendingResource | O::FailedResource | O::CurrentResource | O::FailureResource
            | O::PendingMutation | O::FailedMutation | O::FailureMutation => (0, Some(Other)),
            O::Field | O::Neg | O::Not | O::Some | O::Unwrap | O::Map | O::Filter => (1, Some(Other)),
            O::Add | O::Sub | O::Mul | O::Div | O::Rem | O::Eq | O::Ne | O::Lt | O::Le | O::Gt
            | O::Ge | O::Concat => (2, Some(Other)),
            O::List => (id, Some(Other)),
            O::NativeProps => (id * 2, Some(Other)),
            O::Record => (
                u64::from(plan.type_(exact_plan::TypesId(id as u32)).fields.len),
                Some(Other),
            ),
        };
        if inst.op == O::StoreSlot && id == router && values.last() != Some(&PushOrReplace) {
            return None;
        }
        values.truncate(values.len().checked_sub(pop as usize)?);
        values.extend(push);
        if matches!(inst.op, O::StoreSlot | O::Command | O::Send | O::Refresh) {
            values.fill(Other);
        }
        if matches!(
            inst.op,
            O::Jump | O::JumpIfFalse | O::JumpIfNone | O::Map | O::Filter
        ) {
            let target = id as usize;
            if target <= inst.pc {
                return None;
            }
            match destinations.entry(target) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(values.clone());
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    merge_router_operands(entry.get_mut(), values)?;
                }
            }
        }
        if matches!(inst.op, O::Jump | O::Map | O::Filter | O::Return) {
            stack = None;
        }
    }
    Some(())
}

pub(crate) fn session(plan: &Plan, dev: bool, excluded: &[usize]) -> Result<String, String> {
    use crate::projection::{nodes, props};
    use exact_kernel::PropId;
    use exact_plan::{BindingKind, EventKind, Opcode, Stdlib};
    let (root, _) = plan
        .nodes_at(None, None)
        .next()
        .ok_or("route landing needs a root node")?;
    let root = format!("r.querySelector('[data-k=n{root}]')");
    let frames =
        plan.nodes
            .iter()
            .enumerate()
            .filter_map(|(id, node)| {
                let binding = node.bindings.iter().map(|b| plan.binding(b)).find(|b| {
                    b.kind == BindingKind::Prop && b.id == PropId::NavigationKey as u16
                })?;
                let item = !crate::active::access(plan, binding.expr, Opcode::LoadItem).is_empty();
                item.then(|| format!("[data-k^='n{id}[']"))
            })
            .collect::<Vec<_>>();
    let pane = match frames.as_slice() {
        [] => root,
        [frame] => format!(r#"r.querySelector(`[data-k$=',"${{visit[0]}}:0"]]']{frame}`)||{root}"#),
        _ => format!(
            r#"r.querySelector(`[data-k$=',"${{visit[0]}}:0"]]']:is({})`)||{root}"#,
            frames.join(",")
        ),
    };
    let overlay = plan.nodes.iter().enumerate().any(|(id, node)| {
        nodes::plan_element(plan, &node).is_ok_and(|(tag, _)| tag == "dialog")
            || props::has_prop(plan, id, PropId::Popover)
            || props::literal(plan, id, PropId::AccessibilityRole).as_deref() == Some("menu")
    });
    let blur = plan.handlers.iter().any(|h| h.event == EventKind::Blur);
    let parameters =
        |r: &exact_plan::RoutesRow| plan.str(r.pattern).split('/').any(|p| p.starts_with(':'));
    let path_params = plan.routes.iter().any(parameters);
    let captured_parent = plan.routes.iter().any(|row| {
        row.parent
            .is_some_and(|id| parameters(&plan.routes[id.0 as usize]))
    });
    let captured_root = plan
        .routes
        .iter()
        .find(|row| !row.notfound && row.parent.is_none())
        .is_some_and(parameters);
    let source = scroll_session(
        &scroll_kinds(plan),
        crate::route_scroll::enabled(plan),
        include_str!("route-focus.js"),
    )?;
    let viewport = crate::resource::sources::platforms(plan);
    let source = select_template(&source, "platform-gates", viewport);
    let source = select_template(&source, "tab-focus", plan.routes.iter().any(|r| r.tab));
    let source = select_template(&source, "path-params", path_params);
    let source = select_template(&source, "ancestor", captured_parent || captured_root);
    let source = select_template(&source, "fallback", plan.routes.iter().any(|r| r.notfound));
    // The development route door can invoke these operations without an authored call.
    let (mut back, mut replace, mut native, mut select) = (dev, dev, dev, dev);
    let shrinking = [Stdlib::Back, Stdlib::Go, Stdlib::Open, Stdlib::Select].map(|op| op as u64);
    let router = plan.router.map(|id| u64::from(id.0));
    plan.each_code(&mut |code| {
        if back && replace && select && native {
            return;
        }
        let instructions = exact_runner::vm::instructions(plan.code(code))
            .flatten()
            .collect::<Vec<_>>();
        for op in &instructions {
            if op.op == Opcode::Call {
                back |= op.args[0] == Stdlib::Back as u64;
                replace |= op.args[0] == Stdlib::Replace as u64;
                select |= op.args[0] == Stdlib::Select as u64;
                native |= shrinking.contains(&op.args[0]);
            }
        }
        if !native {
            native = router.is_some_and(|router| {
                let writes_router = instructions
                    .iter()
                    .any(|op| op.op == Opcode::StoreSlot && op.args[0] == router);
                writes_router && stores_move_live_router(plan, &instructions, router).is_none()
            });
        }
    });
    let source = select_template(&source, "back", back);
    let source = select_template(&source, "replace", replace);
    let source = select_template(&source, "select", select);
    let source = select_template(&source, "tabs", expanded(plan));
    let slots = crate::resource::slots(plan).len();
    let visit = visit_state(plan);
    let kept = visit && excluded.len() < slots;
    let source = select_template(&source, "private-visit", !excluded.is_empty());
    let source = select_template(&source, "visit-pop", native && kept);
    let source = select_template(&source, "kept", kept);
    let source = select_template(&source, "visit", visit);
    let source = select_template(&source, "stamp-skip", slots != 0);
    let source = select_template(&source, "native-pop", native);
    let source = select_template(&source, "retire", dev);
    let source = select_template(&source, "visit-frame", !frames.is_empty());
    // The templates use explicit statement boundaries. Authored strings enter after this step.
    let compact = || source.lines().map(str::trim).collect::<String>();
    let source = if dev { source } else { compact() };
    const OVERLAY: &str = "||Array.from(r.querySelectorAll('dialog[open],:popover-open,[role=menu]:not([popover])')).some(routeVisible)";
    const BLUR: &str = "||document.activeElement?._row?.event?.[0]==='blur'";
    checked_route_hooks(
        source,
        &[
            ("/*arrival.pane*/", &pane),
            ("/*arrival.overlay*/", if overlay { OVERLAY } else { "" }),
            ("/*route.blur*/", if blur { BLUR } else { "" }),
        ],
    )
}
pub(crate) fn development(plan: &Plan) -> String {
    select_template(include_str!("route-dev.js"), "tabs", expanded(plan))
}
pub(crate) fn wrap_direct_handlers(plan: &Plan, development: bool) -> bool {
    plan.router.is_some()
        && !development
        && !crate::resource::transactional(plan)
        && plan.mutations.is_empty()
        && plan.timers.is_empty()
        && !crate::active::events::multiple(plan)
        && !crate::resource::guarded(plan, None)
}

pub(crate) fn entry_frame(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    node.bindings.iter().map(|b| plan.binding(b)).any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == exact_kernel::PropId::NavigationKey as u16
            && exact_runner::vm::instructions(plan.code(b.expr))
                .any(|i| i.is_ok_and(|i| i.op == exact_plan::Opcode::LoadItem && i.args[0] == 0))
    })
}

pub(crate) fn instances(
    plan: &Plan,
    authored: &Plan,
    head: &mut String,
    mut view: String,
    tail: &mut String,
    census: &Census,
) -> Result<String, String> {
    let reached = crate::resource::slots(plan);
    let mut depths = vec![0; reached.len()];
    for (i, id) in reached.iter().enumerate() {
        let mut arm = plan.slots[*id as usize].owner;
        while let Some(a) = arm {
            let region = plan.region(plan.arm(a).region);
            depths[i] += usize::from(region.kind == exact_plan::RegionKind::Each);
            arm = region.arm;
        }
    }
    if !plan.facts.flat_view.get() {
        let mut instrument = Census::default();
        instrument.development = census.development;
        instrument.sites = census.sites.clone();
        for (i, id) in reached.iter().enumerate() {
            if let Some(owner) = plan.slots[*id as usize].owner {
                if !plan
                    .slots
                    .iter()
                    .any(|s| s.owner == Some(owner) && crate::resource::sources::delayed(plan, s))
                {
                    let body = crate::resource::children(plan, None, Some(owner), &mut instrument)?;
                    view = code_replace(&view, &body, &format!("(routeLocal({i},k),{body})"));
                }
            }
        }
        if wrap_direct_handlers(plan, census.development) {
            view = view
                .replace(
                    "e=>{e.stopPropagation();",
                    "e=>{e.stopPropagation();turn(()=>{",
                )
                .replace("gates();render()}", "})}");
        }
        if !census.development && plan.mutations.is_empty() {
            for (_i, h) in authored.handlers.iter().enumerate().filter(|(i, h)| {
                h.event == exact_plan::EventKind::Input
                    && plan.handlers[*i].event != exact_plan::EventKind::Input
            }) {
                let body = crate::resource::expr(plan, plan.action(h.action).body)?;
                view = code_replace(
                    &view,
                    &body,
                    &crate::control_emission::routed_payload(h.args.len, &body),
                );
            }
        }
        for (i, id) in reached.iter().enumerate().rev() {
            if plan.slots[*id as usize].owner.is_none() {
                continue;
            }
            view = code_replace(&view, &format!("s{i}"), &format!("routeLocal({i},k).value"));
            view = code_replace(&view, &format!("write({i},"), &format!("routeWrite({i},k,"));
        }
        // Each nested key carries the parent identity, including a retained tab's name.
        for (id, region) in plan.regions.iter().enumerate() {
            if region.kind == exact_plan::RegionKind::Each {
                view=view.replace(&format!("(items)=>{{const k='r{id}:'+key;"),&format!("(items,parentKey)=>{{const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]]);"));
            }
        }
        view = view.replace("})([v,...items]))", "})([v,...items],k))");
    }
    if plan.facts.cold_region.is_some() {
        return Ok(view);
    }
    if plan.router.is_some() && !plan.facts.flat_view.get() {
        for (id, node) in plan.nodes.iter().enumerate() {
            if entry_frame(plan, &node) {
                view = route_frame(view, id)?;
            }
        }
    }
    let runtime = include_str!("route-instances.js");
    let runtime = if plan.facts.binding_graph.get() {
        crate::bindings::scope_runtime(plan, runtime, reached.len(), plan.router.is_some())?
    } else {
        runtime.into()
    };
    let runtime = if plan
        .slots
        .iter()
        .any(|s| s.owner.is_some() && crate::resource::sources::delayed(plan, s))
    {
        checked_route_hooks(
            runtime,
            &[
                (
                    "function routeLocal(slot,key){",
                    "function routeLocal(slot,key,init){",
                ),
                ("{value:read()[slot]}", "{value:init?init():read()[slot]}"),
            ],
        )?
    } else {
        runtime
    };
    head.push_str(&format!("const routeDepth={};{runtime}", json!(depths)));
    let routed = plan.router.is_some() && (census.development || enabled(plan));
    let commit = format!(
        "patch(r,prepared);{}",
        commit_call(routed, visit_state(plan))
    );
    *tail = checked_route_hooks(std::mem::take(tail), &[
        ("waiting:[...m.waiting]})),sequence};", "waiting:[...m.waiting]})),sequence,instances:structuredClone(routeLocals)};"),
        ("sequence=saved.sequence;", "sequence=saved.sequence;routeLocals=saved.instances;"),
        (&commit, &format!("{commit}for(const key of routeLocals.keys())if(!routeSeen.has(key))routeLocals.delete(key);")),
    ])?;
    let scope = if plan.facts.binding_graph.get() {
        *tail = crate::bindings::scope_wire(tail)?;
        "scopeNew()"
    } else {
        "new Set()"
    };
    Ok(format!("{{routeSeen={scope};return {view}}}"))
}
// Specialisation sees JavaScript tokens, never the contents of authored strings.
fn code_replace(source: &str, from: &str, to: &str) -> String {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut out = String::new();
    let mut at = 0;
    while at < source.len() {
        let rest = &source[at..];
        let c = rest.chars().next().unwrap();
        if ['\'', '"', '`'].contains(&c) {
            let mut escaped = false;
            let mut end = at + c.len_utf8();
            for ch in source[end..].chars() {
                end += ch.len_utf8();
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == c {
                    break;
                }
            }
            out.push_str(&source[at..end]);
            at = end;
            continue;
        }
        let end = at + from.len();
        let boundary = (!from.chars().next().is_some_and(ident)
            || !source[..at].chars().next_back().is_some_and(ident))
            && (!from.chars().next_back().is_some_and(ident)
                || !source
                    .get(end..)
                    .and_then(|s| s.chars().next())
                    .is_some_and(ident));
        if rest.starts_with(from) && boundary {
            out.push_str(to);
            at = end;
        } else {
            out.push(c);
            at += c.len_utf8();
        }
    }
    out
}

fn back_or_select(plan: &Plan) -> bool {
    use exact_plan::{Opcode, Stdlib};
    let calls = [Stdlib::Back as u64, Stdlib::Select as u64];
    plan.actions.iter().any(|action| {
        exact_runner::vm::instructions(plan.code(action.body))
            .flatten()
            .any(|i| i.op == Opcode::Call && calls.contains(&i.args[0]))
    })
}

// Document-only links and settled child counters retain their static projection.
fn client(plan: &Plan) -> bool {
    plan.routes.iter().any(|r| r.tab)
        || plan
            .resources
            .iter()
            .any(|r| plan.type_(r.ty).kind == exact_plan::TypeKind::Record)
}

// Scalar state without a mutation or instance frame is owned by the browser visit.
pub(crate) fn visit_state(plan: &Plan) -> bool {
    plan.router.is_some()
        && !expanded(plan)
        && !plan.handlers.is_empty()
        && plan.mutations.is_empty()
        && !crate::admission::clock::enabled(plan)
        && !crate::resource::slots(plan).is_empty()
}

pub(crate) fn commit_call(routed: bool, visit: bool) -> &'static str {
    match (routed, visit) {
        (true, true) => "routeCommit(arguments[0]);",
        (true, false) => "routeCommit();",
        (false, _) => "",
    }
}
pub(crate) fn visit_runtime(excluded: &[usize], slots: usize, development: bool) -> String {
    let mut js = String::from("const routeInitial=structuredClone(read());");
    if excluded.len() == slots {
        return js + "const restoreVisit=restore;";
    }
    let restore = if excluded.is_empty() {
        "restore"
    } else {
        let writes = development
            .then_some("$work.visitWrites=($work.visitWrites||0)+1;")
            .unwrap_or_default();
        let reads = development
            .then_some("$work.visitReads=($work.visitReads||0)+1;")
            .unwrap_or_default();
        js.push_str(&format!("const visitExcluded={};function visitRecord(){{const v=read();for(const i of visitExcluded){{{writes}v[i]=routeInitial[i];}}return v;}}function restoreVisit(v){{v=Array.isArray(v)&&v.length===routeInitial.length?v.slice():routeInitial.slice();for(const i of visitExcluded){{{reads}v[i]=routeInitial[i];}}restore(v);}}", json!(excluded)));
        "restoreVisit"
    };
    js + &format!("{restore}(structuredClone(current().visitState||routeInitial));")
}
fn checked_route_hooks(script: String, hooks: &[(&str, &str)]) -> Result<String, String> {
    hooks
        .iter()
        .try_fold(script, |body, &(from, to)| replace_once(&body, from, to))
}
#[test]
fn routed_helpers_hold_their_raw_and_brotli_ceilings() {
    use std::io::Write;
    let links = contract::compile(include_str!(
        "../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let navigate = contract::compile(include_str!(
        "../../apps/web-fixture/routes/navigate/app.contract"
    ))
    .unwrap();
    let (links, navigate) = (Plan::new(&links), Plan::new(&navigate));
    let view = crate::resource::children(&links, None, None, &mut Census::default()).unwrap();
    let ink = view
        .split_once("((v)=>{if(v==='inherit')")
        .map(|(_, tail)| {
            [
                "((v)=>{if(v==='inherit')",
                tail.split_once("})(").unwrap().0,
                "})",
            ]
            .concat()
        })
        .unwrap_or_default();
    let helpers = [
        ("routed_link_ink", ink),
        (
            "routed_link_input",
            navigation_helpers(&links, false).unwrap(),
        ),
        (
            "navigate_input",
            navigation_helpers(&navigate, false).unwrap(),
        ),
        (
            "navigate_attachment",
            crate::active::events::runtime(&navigate, false),
        ),
        ("routed_href", include_str!("route-href.js").into()),
        (
            "fragment_href",
            fragment_href(include_str!("route-href.js")).unwrap(),
        ),
    ];
    let limits: toml::Value = crate::recorded::ratchets();
    let mut failures = vec![];
    for (name, source) in helpers {
        let mut compressed = vec![];
        {
            let mut encoder = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
            encoder.write_all(source.as_bytes()).unwrap();
        }
        println!(
            "HELPER_BYTES {name} {}/{} raw/Brotli",
            source.len(),
            compressed.len()
        );
        for (key, size) in [("raw", source.len()), ("brotli", compressed.len())] {
            let limit = limits[name][key].as_integer().unwrap() as usize;
            let accepts = |size| size <= limit;
            if !accepts(size) {
                failures.push(format!("{name}.{key}: {size}/{limit}"));
            }
            assert!(!accepts(limit + 1), "growth seed");
            assert!(accepts(0), "shrinkage");
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn seeded_initializer_hooks_refuse_missing_and_duplicate_anchors() {
    for (from, to) in [
        (
            "function routeLocal(slot,key){",
            "function routeLocal(slot,key,init){",
        ),
        ("{value:read()[slot]}", "{value:init?init():read()[slot]}"),
    ] {
        let runtime = include_str!("route-instances.js");
        assert!(checked_route_hooks(runtime.into(), &[(from, to)]).is_ok());
        for changed in [
            runtime.replace(from, ""),
            runtime.replace(from, &from.repeat(2)),
        ] {
            assert!(checked_route_hooks(changed, &[(from, to)])
                .unwrap_err()
                .contains(from));
        }
    }
}

#[test]
fn seeded_fragment_href_hook_refuses_missing_and_duplicate_names() {
    let source = include_str!("route-href.js");
    let anchor = "function routeHref(";
    assert!(fragment_href(source).is_ok());
    for replacement in [String::new(), anchor.repeat(2)] {
        assert!(fragment_href(&source.replace(anchor, &replacement)).is_err());
    }
}

// Only the active tree is walked; retained rows behind an inert tab are never visited.
const SCROLL_RUNTIME: &str = r#"
let routeScrollEpoch=0,routeScrollWaiting=null;const routeScrollObserver=new MutationObserver(()=>{if(routeScrollWaiting===historyEntry().key)routeScrollRestore(true);});
function routeScrollers(){const rows=[];function visit(node){if(node.inert||node.hidden)return;if(routeScrollKinds.includes(parseInt(node.dataset.k?.slice(1))))rows.push(node);for(const child of node.children)visit(child);}visit(r);return rows;}
function routeScrollRestore(restore){routeScrollObserver.disconnect();if(!restore)routeScrollWaiting=null;const epoch=++routeScrollEpoch,key=historyEntry().key,saved=restore?current().scroll:null;requestAnimationFrame(()=>{if(epoch!==routeScrollEpoch||key!==historyEntry().key||!r.isConnected)return;let waiting=false;for(const node of routeScrollers()){node.scrollLeft=0;node.scrollTop=0;}for(const [path,x,y,frame]of saved?.nodes||[]){const node=routeNode(path,saved.visit,frame);if(routeVisible(node)){node.scrollLeft=x;node.scrollTop=y;if(node.scrollLeft!==x||node.scrollTop!==y)waiting=true;}else waiting=true;}const [left,top]=saved?.window||[0,0];if((saved||!restore)&&(scrollX!==left||scrollY!==top))scrollTo({left,top,behavior:'instant'});if(saved&&(scrollX!==saved.window[0]||scrollY!==saved.window[1]))waiting=true;routeScrollWaiting=waiting?key:null;if(waiting)routeScrollObserver.observe(r,{subtree:true,childList:true,attributes:true,characterData:true});});}
function routeScrollCancel(){routeScrollWaiting=null;routeScrollEpoch++;routeScrollObserver.disconnect();}
addEventListener('wheel',routeScrollCancel,{passive:true});addEventListener('touchmove',routeScrollCancel,{passive:true});
r.addEventListener('load',()=>{if(routeScrollWaiting)routeScrollRestore(true);},true);
"#;
pub(crate) fn scroll_kinds(plan: &Plan) -> Vec<usize> {
    use exact_kernel::{NodeType, StyleId};
    plan.nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            [NodeType::ScrollView as u8, NodeType::List as u8].contains(&n.node_type)
                || n.bindings.iter().any(|b| {
                    let b = plan.binding(b);
                    b.kind == exact_plan::BindingKind::Style
                        && [StyleId::OverflowX as u16, StyleId::OverflowY as u16].contains(&b.id)
                })
        })
        .map(|(i, _)| i)
        .collect()
}

fn scroll_session(kinds: &[usize], retained: bool, landing: &str) -> Result<String, String> {
    const FOCUS: &str = "{focus,focusVisit:routeTop()[0],focusFrame:routeOwner(node)}";
    const SCROLL: &str = "if(routeScrollWaiting!==historyEntry().key)(fields??={}).scroll={visit:routeTop()[0],window:[scrollX,scrollY],nodes:routeScrollers().map(n=>[routePath(n),n.scrollLeft,n.scrollTop,routeOwner(n)])};";
    let (runtime, capture, restore, commit) = if kinds.is_empty() {
        (
            String::new(),
            format!("if(focus.length)writeRecord({FOCUS});"),
            "",
            "if(published&&changed&&!traversing/*native-pop{*/&&!target/*}else{*//*}native-pop*/)scrollTo({left:0,top:0,behavior:'instant'});",
        )
    } else {
        (
            format!("const routeScrollKinds={};{SCROLL_RUNTIME}", json!(kinds)),
            format!("let fields=focus.length?{FOCUS}:null;{SCROLL}if(fields)writeRecord(fields);"),
            "routeScrollRestore(true);",
            "if(changed&&!traversing/*native-pop{*/&&!target/*}else{*//*}native-pop*/)routeScrollRestore(!published);",
        )
    };
    let runtime = if retained {
        crate::route_scroll::runtime(runtime)?
    } else {
        runtime
    };
    Ok([
        include_str!("route-session.js"),
        r#"function routeCapture(){if(!published||traversing||/*native-pop{*/pending||/*}else{*//*}native-pop*/publishing)return;
const node=document.activeElement,focus=routePath(node);"#,
        &capture,
        r#"}
function routeHeading(node=r,within=false){if(node.inert||node.hidden)return;within||=!!node.getAttribute('data-route-frame');if(within&&(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading'))return routeVisible(node)?node:null;for(const child of node.children){const heading=routeHeading(child,within);if(heading)return heading;}}
function routeRestore(record=current()){let node=routeNode(record.focus,record.focusVisit,record.focusFrame);if(!routeVisible(node)){node=routeHeading()||routeHeading(r,true);if(node)node.setAttribute('tabindex','-1');}node?.focus({preventScroll:true});"#,
        restore,
        if retained { "routeScrollConfirm(false,routeTop());" } else { "" },
        "}\n",
        &runtime,
        landing,
        include_str!("route-commit.js"),
        "  ",
        if retained { "/*native-pop{*/if(!target)/*}else{*//*}native-pop*/routeScrollConfirm(tabChanged,top);" } else { "" },
        commit,
        &select_template(include_str!("route-receipt.js"), "route-scroll", !kinds.is_empty()),
    ]
    .concat())
}

// A declared visit frame distinguishes route keys from equal-valued global row keys.
fn route_frame(view: String, id: usize) -> Result<String, String> {
    let anchor = format!("key:'n{id}'+k,attrs:{{");
    let replacement = format!("{anchor}'data-route-frame':k,");
    checked_route_hooks(view, &[(&anchor, &replacement)])
}
#[test]
fn seeded_route_frame_requires_one_node() {
    let source = "key:'n7'+k,attrs:{";
    assert!(route_frame(source.into(), 7).is_ok());
    assert!(route_frame(String::new(), 7).is_err());
    assert!(route_frame(source.repeat(2), 7).is_err());
}
