//! Pattern documents and their URL projection (LLP 1172.011).
use crate::route_scroll::{scroll_kinds, scroll_session};
use crate::{
    active::events::replace_once,
    census::Census,
    diagnostic::{refusal, STATIC},
    plan::Plan,
    projection::{nodes, props, Page},
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
#[path = "route_kept.rs"]
mod kept;
pub(crate) use kept::build_note as kept_values_note;
#[path = "route_moves.rs"]
mod moves;
#[path = "route_requests.rs"]
pub(crate) mod requests;
#[path = "route_split.rs"]
pub(crate) mod split;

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
fn location_table<T>(
    plan: &Plan,
    use_table: impl FnOnce(&exact_location::Routes<'_>) -> Result<T, String>,
) -> Result<T, String> {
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
    use_table(&table)
}

pub(crate) fn address(plan: &Plan, raw: &str) -> Result<String, String> {
    location_table(plan, |table| match table.open(raw) {
        Ok(value) => table.url(&value).map_err(|e| e.to_string()),
        Err(error)
            if error.reason == exact_location::Reason::UnknownRoute
                && plan.routes.iter().any(|r| r.notfound) =>
        {
            table.unmatched_url(raw).map_err(|e| e.to_string())
        }
        Err(error) => Err(error.to_string()),
    })
}

pub(crate) fn hint_routes(
    plan: &Plan,
    addresses: BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    let fallback = plan
        .routes
        .iter()
        .find(|row| row.notfound)
        .map(|row| plan.str(row.name));
    location_table(plan, |table| {
        Ok(addresses
            .iter()
            .filter_map(|address| match table.open(address) {
                Ok(value) => Some(value.destination().route().to_owned()),
                Err(error) if error.reason == exact_location::Reason::UnknownRoute => {
                    fallback.map(str::to_owned)
                }
                Err(_) => None,
            })
            .collect())
    })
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
fn navigation_helpers(plan: &Plan, scroll: bool, deferred: bool) -> Result<String, String> {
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
                "/*listener*/",
                if deferred {
                    "const regionLink=event=>{"
                } else {
                    "navigation.addEventListener('navigate',event=>{"
                },
            ),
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
    if plan.facts.route_href.get() {
        js = href_helper(plan)? + &js;
    }
    let prepare = deferred && crate::regions::redirects(plan);
    if prepare {
        js.push_str("let apply;");
    }
    js.push_str("  event.intercept({focusReset:'manual',");
    js.push_str(mode);
    if deferred {
        if prepare {
            js.push_str("async precommitHandler(controller){await regionLoad(routeURL(destination).row.name);const draft=await regionPrepare(destination,owner,event.signal);event.signal.throwIfAborted();if(draft.url!==destination)controller.redirect(draft.url);apply=draft.apply;routeCapture();},");
        } else {
            js.push_str(concat!(
                "async precommitHandler(){await regionLoad(routeURL(destination).row.name);",
                "event.signal.throwIfAborted();routeCapture();},"
            ));
        }
    }
    js.push_str("handler(){traversing='link';try{");
    js.push_str(if prepare {
        "turn(apply);"
    } else {
        "routeInput(destination,owner);"
    });
    js.push_str("}finally{traversing=false;");
    js.push_str(reset);
    js.push_str("}}});\n");
    if deferred {
        js.push_str("return true;};\nregionListen(navigation,'navigate',event=>{if(!regionLink(event))routeCapture();});\n");
    } else {
        js.push_str("});\n");
    }
    Ok(js)
}
#[test]
fn seeded_navigation_hooks_refuse_missing_and_duplicate_anchors() {
    let original = include_str!("route-links.js");
    for anchor in ["/*action*/", "/*owner*/", "/*listener*/"] {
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
            || split::selected(plan) && !plan.handlers.is_empty()
            || crate::admission::clock::enabled(plan)
            || crate::window_mode::enabled(plan)
            || plan
                .routes
                .iter()
                .any(|r| plan.str(r.pattern).contains(':'))
            || !plan.query_params.is_empty()
            || crate::url_inputs::needed(plan)
            || scalar_session(plan))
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
        || scalar_session(plan)
        || crate::admission::clock::enabled(plan)
        || joined(plan)
        || plan.facts.drawings.enabled()
        || crate::window_mode::enabled(plan)
        || (!plan.handlers.is_empty()
            && plan.resources.len() == 1
            && plan.mutations.len() == 1
            && plan.type_(plan.resources[0].ty).kind == exact_plan::TypeKind::Record)
}
pub(crate) fn admit(plan: &Plan) -> Result<(), Box<exact_diag::Diagnostic>> {
    if scalar_session(plan)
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
        if scalar_session(plan) {
            selected.facts.transactional.get_or_init(|| true);
        }
        selected.facts.development = census.development;
        selected.facts.drawings = plan.facts.drawings.clone();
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
            let scroll = !scroll_kinds(plan).is_empty();
            let helpers = navigation_helpers(&selected, scroll, false)?;
            if census.split_regions {
                let deferred = navigation_helpers(&selected, scroll, true)?;
                page.region_edits.push(crate::regions::Edit::at(
                    body.len(),
                    &helpers,
                    Some(deferred),
                ));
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
    crate::list_maximum::route_helpers(plan, &mut js);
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
            let name = pop(stack)?;
            let nav = pop(stack)?;
            format!("routeMove('select',{nav},{name})")
        }
        Back => format!("routeMove('back',{},'')", pop(stack)?),
        Stack => format!("{}.stack", pop(stack)?),
        Top => {
            let router = pop(stack)?;
            if router == "nav" {
                "routeTop()".into()
            } else {
                format!("{router}.stack.at(-1)")
            }
        }
        SearchParam => {
            let name = pop(stack)?;
            let entry = pop(stack)?;
            format!("(new Map({entry}[2].split('?')[1]?.split('&').map(p=>p.split('=').map(decodeURIComponent))||[]).get({name})||'')")
        }
        Push | Replace | Go | Open => {
            let url = pop(stack)?;
            let nav = pop(stack)?;
            format!(
                "routeMove({}, {nav}, {url})",
                crate::resource::quote(match f {
                    Push => "push",
                    Replace => "replace",
                    Go => "go",
                    _ => "open",
                })
            )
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
        || split::selected(plan) && !plan.handlers.is_empty()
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
    plan.slots.iter().any(|s| s.owner.is_some()) || multiple_roots(plan) || back_or_select(plan)
}
fn multiple_roots(plan: &Plan) -> bool {
    let routes = plan.routes.iter();
    let mut roots = routes.filter(|r| !r.notfound && r.parent.is_none());
    roots.nth(1).is_some()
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

// These hooks apply to the fixed focus template before authored code enters.
const PLAIN_HEADING: &[(&str, &str)] = &[
    ("function routeHeading(node=r,within=false)", "function routeHeading(node)"),
    (
        "node.inert||node.hidden)return;within||=!!node.getAttribute('data-route-frame');if(within&&(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading'))",
        "node.hidden||node.inert)return;if(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading')",
    ),
    ("const heading=routeHeading(child,within);if(heading)return heading;", "const first=routeHeading(child);if(first)return first;"),
    ("routeHeading()||routeHeading(r,true)", "routeHeading(r)"),
];

pub(crate) fn session(plan: &Plan, deferred_local: bool) -> Result<String, String> {
    use exact_kernel::PropId;
    use exact_plan::{BindingKind, EventKind, Opcode, RoutesRow, Stdlib};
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
    let parameters = |r: &RoutesRow| plan.str(r.pattern).split('/').any(|p| p.starts_with(':'));
    let captured_parent = plan.routes.iter().any(|row| {
        row.parent
            .is_some_and(|id| parameters(&plan.routes[id.0 as usize]))
    });
    let captured_root = plan
        .routes
        .iter()
        .find(|row| !row.notfound && row.parent.is_none())
        .is_some_and(parameters);
    let parameterized = plan.routes.iter().any(parameters);
    let fallback = plan.routes.iter().any(|r| r.notfound);
    let redo = plan.routes.len() > 1 || fallback || parameterized || !plan.query_params.is_empty();
    // The development route door can invoke these operations without an authored call.
    let [mut back, mut replace, mut native, mut select] = [plan.facts.development; 4];
    let shrinking = [Stdlib::Back, Stdlib::Go, Stdlib::Open, Stdlib::Select].map(|op| op as u64);
    let router = plan.router.map(|id| u64::from(id.0));
    let (mut saved_router, mut router_store) = (false, false);
    plan.each_code(&mut |code| {
        if back && replace && select && native && saved_router && router_store {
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
        if let Some(router) = router.filter(|router| {
            instructions
                .iter()
                .any(|op| op.op == Opcode::StoreSlot && op.args[0] == *router)
        }) {
            router_store = true;
            native |= !native && moves::stores_live(plan, &instructions, router, false).is_none();
            saved_router |=
                !saved_router && moves::stores_live(plan, &instructions, router, true).is_none();
        }
    });
    let mut source = scroll_session(
        plan,
        &scroll_kinds(plan),
        crate::route_scroll::enabled(plan),
        redo || input(plan) || router_store,
        include_str!("route-focus.js"),
    )?;
    if frames.is_empty() && !plan.nodes.iter().any(|node| entry_frame(plan, &node)) {
        source = checked_route_hooks(source, PLAIN_HEADING)?;
    }
    let continuation = crate::regions::eligible(plan);
    let source = select_template(&source, "cold-continuation", continuation);
    let viewport = crate::resource::sources::platforms(plan);
    let source = select_template(&source, "platform-gates", viewport);
    let source = select_template(
        &source,
        "route-gates",
        viewport || !plan.resources.is_empty(),
    );
    let source = select_template(&source, "route-delivery", !deferred_local);
    let source = select_template(&source, "tab-focus", plan.routes.iter().any(|r| r.tab));
    // Cold documents carry the continuation address, which affects their compression.
    let visit_params = parameterized || continuation && crate::regions::can_defer(plan);
    let source = select_template(&source, "path-params", parameterized);
    let source = select_template(&source, "visit-params", visit_params);
    let source = select_template(&source, "ancestor", captured_parent || captured_root);
    let source = select_template(&source, "fallback", fallback);
    let source = select_template(&source, "back", back);
    let source = select_template(&source, "replace", replace);
    let source = select_template(&source, "select", select);
    let expanded = expanded(plan);
    let source = select_template(&source, "tabs", expanded);
    let other_tabs = multiple_roots(plan);
    let source = select_template(&source, "other-tabs", other_tabs);
    let root = plan
        .routes
        .iter()
        .position(|row| !row.notfound && row.parent.is_none());
    let fixed_root = fallback && !other_tabs && !parameterized;
    let source = select_template(&source, "fixed-root", fixed_root && root.is_some());
    let source = if fallback || !expanded {
        let root = match root {
            Some(root) if !expanded || fixed_root || !visit_params => format!("routeRows[{root}]"),
            _ => "routeRows.find(r=>!r.notfound&&r.parent===null)".into(),
        };
        checked_route_hooks(source, &[("/*fallback.root*/", &root)])?
    } else {
        source
    };
    let slots = crate::resource::slots(plan);
    let text = |id| plan.str(id);
    let parent = |r: &RoutesRow| r.parent.map(|p| p.0);
    let row = |r: &RoutesRow| (text(r.name), text(r.pattern), parent(r), r.tab, r.notfound);
    let routes: Vec<_> = plan.routes.iter().map(row).collect();
    let query: Vec<_> = plan.query_params.iter().map(|q| text(q.name)).collect();
    let key = json!([routes, query, expanded, null]);
    let source = kept::session(plan, &source, key, plan.facts.development)?;
    let source = select_template(&source, "redo", redo);
    let source = select_template(&source, "saved-router", redo && saved_router);
    let source = select_template(&source, "stamp-skip", !slots.is_empty());
    let source = select_template(&source, "native-pop", native);
    let source = select_template(&source, "development", plan.facts.development);
    let source = select_template(
        &source,
        "frame-record",
        plan.facts.development || !frames.is_empty(),
    );
    let source = select_template(&source, "visit-frame", !frames.is_empty());
    // The templates use explicit statement boundaries. Authored strings enter after this step.
    let source: String = source.lines().map(str::trim).collect();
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
    let source = select_template(include_str!("route-dev.js"), "tabs", expanded(plan));
    source.lines().map(str::trim).collect()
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
                    let body =
                        crate::resource::view(plan, None, Some(owner), &mut instrument, true)?;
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
    let delayed = plan
        .slots
        .iter()
        .any(|s| s.owner.is_some() && crate::resource::sources::delayed(plan, s));
    let (runtime, own, ordinary) = kept::instances(plan, census.development, delayed)?;
    let runtime = if plan.facts.binding_graph.get() {
        crate::bindings::scope_runtime(plan, &runtime, reached.len(), plan.router.is_some())?
    } else {
        runtime
    };
    let runtime = if delayed {
        let runtime = if own {
            checked_route_hooks(
                runtime,
                &[("keptValue(slot,key)", "keptValue(slot,key,init)")],
            )?
        } else {
            runtime
        };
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
    let route_enabled = enabled(plan);
    let routed = plan.router.is_some() && (census.development || route_enabled);
    let locals = !route_enabled
        || reached
            .iter()
            .any(|&id| plan.slots[id as usize].owner.is_some());
    if locals {
        head.push_str(&format!("const routeDepth={};", json!(depths)));
    }
    let runtime = select_template(&runtime, "ordinary-local", ordinary);
    head.push_str(&select_template(&runtime, "route-locals", locals));
    let commit = format!(
        "patch(r,prepared);{}",
        commit_call(routed, visit_state(plan))
    );
    *tail = kept::wire(std::mem::take(tail), &commit, own)?;
    let scope = if plan.facts.binding_graph.get() {
        *tail = crate::bindings::scope_wire(plan, tail)?;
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

// A scalar routed document still needs a session to handle authored navigation.
fn scalar_session(plan: &Plan) -> bool {
    plan.router.is_some()
        && !expanded(plan)
        && !plan.handlers.is_empty()
        && plan.mutations.is_empty()
        && !crate::admission::clock::enabled(plan)
        && !crate::resource::slots(plan).is_empty()
}

// The shared publisher's scalar history hooks select no work under visit ownership.
pub(crate) fn visit_state(_plan: &Plan) -> bool {
    false
}
pub(crate) fn commit_call(routed: bool, _visit: bool) -> &'static str {
    if routed {
        "routeCommit();"
    } else {
        ""
    }
}
pub(crate) fn visit_runtime(_: &[usize], _: usize, _: bool, _: &str) -> String {
    String::new()
}
fn checked_route_hooks(script: String, hooks: &[(&str, &str)]) -> Result<String, String> {
    hooks
        .iter()
        .try_fold(script, |body, &(from, to)| replace_once(&body, from, to))
}
#[cfg(test)]
fn assert_route_hook_seeds(source: &str, anchor: &str, hooks: &[(&str, &str)]) {
    assert!(checked_route_hooks(source.into(), hooks).is_ok());
    for replacement in [String::new(), anchor.repeat(2)] {
        let changed = source.replace(anchor, &replacement);
        let refusal = checked_route_hooks(changed, hooks).unwrap_err();
        assert!(refusal.contains(anchor), "{refusal}");
        eprintln!("{refusal}");
    }
}
#[test]
fn seeded_plain_heading_hooks_refuse_missing_and_duplicate_anchors() {
    let plan =
        contract::compile(include_str!("../../apps/web-fixture/routes/app.contract")).unwrap();
    let plan = Plan::new(&plan);
    let retained = crate::route_scroll::enabled(&plan);
    let focus = include_str!("route-focus.js");
    let source = scroll_session(&plan, &scroll_kinds(&plan), retained, true, focus).unwrap();
    let emitted = session(&plan, false).unwrap();
    assert!(emitted.contains("function routeHeading(node)"));
    for &(anchor, _) in PLAIN_HEADING {
        assert_route_hook_seeds(&source, anchor, PLAIN_HEADING);
    }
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
            navigation_helpers(&links, false, false).unwrap(),
        ),
        (
            "navigate_input",
            navigation_helpers(&navigate, false, false).unwrap(),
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
    for own in [false, true] {
        let runtime = select_template(include_str!("route-instances.js"), "mixed-kept", own);
        let runtime = select_template(&runtime, "owner-kept", own);
        for (from, to) in [
            (
                "function routeLocal(slot,key){",
                "function routeLocal(slot,key,init){",
            ),
            ("{value:read()[slot]}", "{value:init?init():read()[slot]}"),
        ] {
            assert_route_hook_seeds(&runtime, from, &[(from, to)]);
        }
    }
}

#[test]
fn seeded_fallback_root_hook_refuses_missing_and_duplicate_anchors() {
    let anchor = "/*fallback.root*/";
    for expanded in [false, true] {
        let source = select_template(include_str!("route-session.js"), "fallback", true);
        let source = select_template(&source, "tabs", expanded);
        assert_route_hook_seeds(&source, anchor, &[(anchor, "routeRows[0]")]);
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
