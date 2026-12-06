use crate::{plan::Plan, projection::props};
use exact_kernel::{NodeRef, PropId};
use exact_plan::{Opcode, StrId};
use exact_runner::{Runner, Value};

const SPLIT_MINIMUM_PX: u16 = 900;

pub(crate) fn pane(plan: &Plan, site: usize) -> bool {
    props::has_prop(plan, site, PropId::NavigationKey)
        && !props::has_prop(plan, site, PropId::NavigationBack)
}

fn literal<'a>(plan: &'a Plan, site: usize, property: PropId) -> Option<&'a str> {
    let binding = props::binding(plan, site, property)?;
    literal_value(plan, binding.expr)
}

pub(crate) fn literal_value(plan: &exact_plan::Plan, value: exact_plan::Code) -> Option<&str> {
    let mut code = exact_runner::vm::instructions(plan.code(value));
    let value = code.next()?.ok()?;
    let end = code.next()?.ok()?;
    (value.op == Opcode::Str && end.op == Opcode::Return && code.next().is_none())
        .then(|| plan.str(StrId(value.args[0] as u32)))
}

pub(crate) fn width(plan: &Plan, site: usize) -> Option<f64> {
    if !pane(plan, site) {
        return None;
    }
    let width = literal(plan, site, PropId::NavigationSplit)?
        .trim()
        .parse::<f64>()
        .ok()?;
    (width > 0.0 && width.is_finite()).then_some(width)
}

pub(crate) fn is_placeholder(plan: &Plan, site: usize) -> bool {
    literal(plan, site, PropId::NavigationSplit) == Some("placeholder")
}

pub(crate) fn push_placeholder_attr(
    split: bool,
    plan: &Plan,
    site: usize,
    prop: PropId,
    attrs: &mut Vec<String>,
) {
    if split && prop == PropId::NavigationSplit && is_placeholder(plan, site) {
        attrs.push("'data-route-split-empty':''".into());
    }
}

pub(crate) fn selected(plan: &Plan) -> bool {
    plan.router.is_some()
        && (!plan.route_splits.is_empty()
            || has_declaration(plan)
                && (0..plan.nodes.len()).any(|site| width(plan, site).is_some()))
}

fn has_declaration(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .any(|b| b.kind == exact_plan::BindingKind::Prop && b.id == PropId::NavigationSplit as u16)
}

pub(crate) fn unwitnessed(
    plan: &Plan,
    documents: &[(String, String)],
) -> Result<Option<usize>, Box<exact_diag::Diagnostic>> {
    if plan.router.is_none() || !has_declaration(plan) {
        return Ok(None);
    }
    let mut missing: std::collections::BTreeSet<_> = (0..plan.nodes.len())
        .filter(|&site| width(plan, site).is_some())
        .collect();
    for (url, _) in documents {
        if missing.is_empty() {
            break;
        }
        let runner = crate::projection::boot(exact_plan::Plan::clone(plan), url)?;
        let mut nodes = runner.kernel().roots().to_vec();
        while let Some(id) = nodes.pop() {
            let node = runner.kernel().node(id).expect("a mounted node");
            nodes.extend(node.child_nodes().map(|child| child.id));
            if let Some((site, _)) = runner.site_of(id) {
                let site = site.0 as usize;
                if missing.contains(&site) {
                    if !stack_root(&node, &runner) {
                        return Ok(Some(site));
                    }
                    missing.remove(&site);
                }
            }
        }
    }
    Ok(missing.first().copied())
}

pub(crate) fn owns_property(plan: &Plan, site: usize, property: PropId) -> bool {
    match property {
        PropId::NavigationSplit => {
            width(plan, site).is_some()
                || is_placeholder(plan, site)
                || pane(plan, site) && literal(plan, site, property) == Some("none")
        }
        PropId::NavigationPresentation => pane(plan, site) && modal(plan, site),
        _ => false,
    }
}

pub(crate) fn modal(plan: &Plan, site: usize) -> bool {
    literal(plan, site, PropId::NavigationPresentation) == Some("modal")
}

fn min_query(plan: &Plan) -> String {
    let min_px = plan
        .route_splits
        .iter()
        .map(|s| s.min_width)
        .min()
        .unwrap_or(u32::from(SPLIT_MINIMUM_PX));
    format!("(min-width:{min_px}px)")
}

pub(crate) fn style(plan: &Plan) -> String {
    if !selected(plan) {
        return String::new();
    }
    let mut style = String::from("[data-route-top=false]{visibility:hidden}");
    if !plan.route_splits.is_empty() {
        style.push_str("[data-route-split-empty]{display:none}");
        let mut by_min: std::collections::BTreeMap<u32, Vec<u32>> =
            std::collections::BTreeMap::new();
        for s in &plan.route_splits {
            let widths = by_min.entry(s.min_width).or_default();
            if !widths.contains(&s.width) {
                widths.push(s.width);
            }
        }
        for (min_w, widths) in by_min {
            style.push_str(&format!("@media (min-width:{min_w}px){{"));
            for w in widths {
                let list = format!(
                    "[data-route-list=\"{w}\"][data-route-min=\"{min_w}\"][data-route-top=false]"
                );
                let detail = format!("{list}~[data-route-top=true]:not([data-route-modal])");
                let empty = format!("[data-route-list=\"{w}\"][data-route-min=\"{min_w}\"][data-route-top=true]~[data-route-split-empty]");
                style.push_str(&format!(
                    "{list},{detail},{empty}{{position:absolute!important;box-sizing:border-box!important;min-inline-size:0!important;max-inline-size:none!important}}\
{list}{{visibility:visible;inset-inline-start:var(--exact-col-offset,0px)!important;inset-inline-end:auto!important;inline-size:var(--exact-col-width,{w}px)!important}}\
{detail}{{inset-inline-start:var(--exact-detail-offset,{w}px)!important;inset-inline-end:0!important;inline-size:auto!important}}\
{empty}{{display:block!important;inset-inline-start:{w}px!important;inset-inline-end:0!important;inline-size:auto!important}}"
                ));
            }
            style.push('}');
        }
        style.push_str(
            "@media (horizontal-viewport-segments:2){\
[data-route-list][data-route-top=false]{position:absolute!important;box-sizing:border-box!important;visibility:visible;inset-inline:auto!important;left:env(viewport-segment-left 0 0)!important;width:env(viewport-segment-width 0 0)!important}\
[data-route-list][data-route-top=false]~[data-route-top=true]:not([data-route-modal]),[data-route-list][data-route-top=true]~[data-route-split-empty]{display:block!important;position:absolute!important;box-sizing:border-box!important;inset-inline:auto!important;left:env(viewport-segment-left 1 0)!important;width:env(viewport-segment-width 1 0)!important}\
:dir(rtl) [data-route-list][data-route-top=false]{left:env(viewport-segment-left 1 0)!important;width:env(viewport-segment-width 1 0)!important}\
:dir(rtl) [data-route-list][data-route-top=false]~[data-route-top=true]:not([data-route-modal]),:dir(rtl) [data-route-list][data-route-top=true]~[data-route-split-empty]{left:env(viewport-segment-left 0 0)!important;width:env(viewport-segment-width 0 0)!important}\
[data-route-col=\"0\"][data-route-split-fold-hide]{visibility:hidden!important}}",
        );
        return style;
    }
    let mut widths: Vec<_> = (0..plan.nodes.len())
        .filter_map(|site| width(plan, site))
        .collect();
    widths.sort_unstable_by(f64::total_cmp);
    widths.dedup();
    style.push_str(&format!("@media {}{{", min_query(plan)));
    for width in widths {
        let list = format!("[data-route-list=\"{width}\"][data-route-top=false]");
        let detail = format!("{list}~[data-route-top=true]:not([data-route-modal])");
        style.push_str(&format!(
            concat!(
                "{list},{detail}{{position:absolute!important;box-sizing:border-box!important;",
                "min-inline-size:0!important;max-inline-size:none!important}}",
                "{list}{{visibility:visible;inset-inline-start:0!important;",
                "inset-inline-end:auto!important;inline-size:{width}px!important}}",
                "{detail}{{inset-inline-start:{width}px!important;",
                "inset-inline-end:0!important;inline-size:auto!important}}"
            ),
            list = list,
            detail = detail,
            width = width,
        ));
    }
    style.push('}');
    style
}

fn selected_stack<'a>(plan: &Plan, runner: &'a Runner<()>) -> Option<&'a [Value]> {
    let slot = plan.slot(plan.router?);
    let Value::Record(router) = runner.slot(plan.str(slot.name))? else {
        return None;
    };
    let [tab, Value::List(tabs), ..] = &router[..] else {
        return None;
    };
    tabs.iter().find_map(|value| {
        let Value::Record(row) = value else {
            return None;
        };
        let [name, Value::List(stack)] = &row[..] else {
            return None;
        };
        (name == tab).then_some(&stack[..])
    })
}

fn visit_key(value: &Value) -> Option<String> {
    let Value::Record(visit) = value else {
        return None;
    };
    let Value::Number(id) = visit.first()? else {
        return None;
    };
    Some(id.to_string())
}

pub(crate) fn cold_root(plan: &Plan, runner: &Runner<()>) -> Option<String> {
    visit_key(selected_stack(plan, runner)?.first()?)
}

pub(crate) fn cold_modal(plan: &Plan, node: &NodeRef<'_>, runner: &Runner<()>) -> bool {
    let Some(stack) = selected_stack(plan, runner) else {
        return false;
    };
    let above: std::collections::HashSet<_> = stack.iter().skip(1).filter_map(visit_key).collect();
    node.parent
        .and_then(|id| runner.kernel().node(id))
        .is_some_and(|parent| {
            parent.child_nodes().any(|pane| {
                pane.props.str(PropId::NavigationPresentation) == Some("modal")
                    && pane
                        .props
                        .str(PropId::NavigationKey)
                        .is_some_and(|key| above.contains(key))
            })
        })
}

pub(crate) fn stack_root(node: &NodeRef<'_>, runner: &Runner<()>) -> bool {
    node.props
        .str(PropId::NavigationKey)
        .and_then(|key| key.parse().ok())
        .is_some_and(|id| {
            runner.visit_location(id).is_some() && runner.location_beneath(id).is_none()
        })
}

pub(crate) fn runtime(plan: &Plan, development: bool, controls: bool) -> String {
    if !selected(plan) {
        return String::new();
    }
    let decl_split = !plan.route_splits.is_empty();
    let mut js = format!("const routeSplitMedia=matchMedia('{}');", min_query(plan));
    if decl_split {
        let mut splits = serde_json::Map::new();
        for s in &plan.route_splits {
            if let Some(row) = plan.routes.get(s.route.0 as usize) {
                splits.insert(
                    plan.str(row.name).to_owned(),
                    serde_json::json!([s.width, s.min_width]),
                );
            }
        }
        js.push_str(&format!(
            "const routeSplits={},routeFoldMedia=matchMedia('(horizontal-viewport-segments:2)');",
            serde_json::Value::Object(splits)
        ));
    }
    let has_modal = (0..plan.nodes.len()).any(|site| modal(plan, site))
        || plan
            .routes
            .iter()
            .any(|r| r.presentation != exact_plan::RoutePresentation::Push);
    let mut source = include_str!("route-split.js").to_owned();
    for (choice, selected) in [
        ("split-decl", decl_split),
        ("split-modal", has_modal),
        ("split-scopes", crate::bindings::scoped(plan)),
        ("split-control", controls),
        (
            "split-position",
            !crate::route_scroll::scroll_kinds(plan).is_empty(),
        ),
        ("split-reading", development),
    ] {
        source = super::select_template(&source, choice, selected);
    }
    js.extend(source.lines().map(str::trim));
    js
}
