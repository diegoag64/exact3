//! The asynchronous slice is held to Engine::deliver until LLP 1172.011 step 3a.
pub(crate) use crate::expr::expr;
use crate::expr::{lower, Scope};
use crate::mode;
use crate::projection::props;
use crate::{active, census::Census, plan::Plan, projection::Page};
use exact_kernel::{NodeType, PropId, StyleId};
use exact_plan::{ArmsId, BindingKind, Code, NodesId, Opcode, RegionKind};
type Checked<T> = Result<T, String>;
#[path = "view-arms.rs"]
mod view_arms;
pub(crate) fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap().replace('<', "\\u003c")
}
pub(crate) fn link_color(plan: &Plan, b: &exact_plan::BindingsRow, tag: &str) -> bool {
    b.id == exact_kernel::StyleId::TextColor as u16
        && tag == "a"
        && !matches!(
            crate::lowering::lower(plan, b.expr).map(|e| e.value),
            Ok(crate::lowering::Expr::Text(_))
        )
}
pub(crate) fn live(plan: &Plan, snapshot: bool) -> bool {
    !snapshot && (crate::window_mode::enabled(plan) || ordinary_live(plan))
}
fn turns(plan: &Plan) -> bool {
    crate::list_window::enabled(plan)
        || crate::mode::changing(plan)
        || props::live(plan)
        || crate::projection::nodes::controlled(plan)
        || crate::commands::enabled(plan)
        || plan.facts.drawings.enabled()
        || crate::active::events::multiple(plan)
        || crate::active::events::hover(plan)
        || crate::admission::clock::enabled(plan)
        || !plan.mutations.is_empty()
        || !plan.list_maxima.is_empty()
            && crate::active::writable(plan)
                .iter()
                .any(|&id| crate::list_maximum::contains(plan, plan.slots[id as usize].ty))
        || plan
            .handlers
            .iter()
            .any(|h| h.event == exact_plan::EventKind::Submit)
}
pub(crate) fn ordinary_live(plan: &Plan) -> bool {
    turns(plan)
        || !plan.resources.is_empty()
        || crate::routes::enabled(plan)
        || crate::active::events::reach::enabled(plan)
}
/// Whether the page runs each action as a transactional turn (several writes, forced
/// refreshes): mutations, deadlines, list edges and GraphQL reads, whose failures
/// carry a message and a reason, select that turn.
pub(crate) fn transactional(plan: &Plan) -> bool {
    *plan
        .facts
        .transactional
        .get_or_init(|| transactional_fact(plan))
}
pub(crate) fn shadow_binding(b: &exact_plan::BindingsRow) -> bool {
    b.kind == BindingKind::Style && b.id == exact_kernel::StyleId::BoxShadow as u16
}
pub(crate) fn live_shadow_binding(plan: &Plan, b: &exact_plan::BindingsRow) -> bool {
    shadow_binding(b) && crate::active::reads_state(plan, b.expr)
}
pub(crate) fn has_live_style(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .any(|b| live_shadow_binding(plan, &b) || crate::bindings::live_length(plan, &b))
}
fn transactional_fact(plan: &Plan) -> bool {
    plan.facts.local_style_turn()
        || crate::window_mode::enabled(plan)
        || turns(plan)
        || sources::platforms(plan)
        || sources::keyed(plan)
        || plan
            .resources
            .iter()
            .any(|r| sources::graphql(plan).any(|name| name == plan.str(r.source)))
        || plan
            .slots
            .iter()
            .any(|s| s.owner.is_some() && sources::delayed(plan, s))
        || plan.handlers.iter().any(|h| {
            matches!(
                h.event,
                exact_plan::EventKind::Reachend | exact_plan::EventKind::Navigate
            )
        })
}
// Only reachable arithmetic can make a finite input non-finite.
pub(crate) fn guarded(plan: &Plan, root: Option<Code>) -> bool {
    match root {
        Some(_) => arithmetic(plan, root),
        None => *plan.facts.guarded.get_or_init(|| arithmetic(plan, None)),
    }
}
fn arithmetic(plan: &Plan, root: Option<Code>) -> bool {
    let codes: Vec<_> = root.map_or_else(
        || {
            if plan.facts.route_arms.is_some() {
                crate::regions::codes(plan)
            } else {
                plan.bindings
                    .iter()
                    .map(|b| b.expr)
                    .chain(plan.regions.iter().flat_map(|r| [r.subject, r.key]))
                    .chain(plan.handlers.iter().flat_map(|h| {
                        std::iter::once(plan.action(h.action).body)
                            .chain(h.args.iter().map(|a| plan.arg(a).expr))
                    }))
                    .chain(
                        plan.mutations
                            .iter()
                            .filter_map(|m| m.then.map(|a| plan.action(a).body)),
                    )
                    .chain(
                        plan.timers
                            .iter()
                            .flat_map(|t| [t.gate, t.key, plan.action(t.action).body]),
                    )
                    .chain(
                        plan.resources
                            .iter()
                            .flat_map(|r| active::resource_inputs(plan, r)),
                    )
                    .collect()
            }
        },
        |code| vec![code],
    );
    let mut codes = codes;
    if root.is_none() {
        codes.extend(
            plan.derives
                .iter()
                .filter(|d| d.owner.is_none())
                .map(|d| d.body),
        );
    }
    active::walk(plan, codes).iter().any(|i| {
        matches!(
            i.op,
            Opcode::Add | Opcode::Sub | Opcode::Mul | Opcode::Div | Opcode::Rem
        )
    })
}
#[path = "sources.rs"]
pub(crate) mod sources;
pub(crate) use sources::decode;
pub(crate) fn key_expr(plan: &Plan, code: Code, scope: &Scope) -> Checked<String> {
    let value = lower(plan, code, scope)?;
    Ok(if guarded(plan, Some(code)) {
        plan.facts.expr_finite.set(true);
        format!("finite({value},'key')")
    } else {
        value
    })
}
pub(crate) fn children(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<ArmsId>,
    census: &mut Census,
) -> Checked<String> {
    view(plan, parent, arm, census, false)
}

pub(crate) fn view(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<ArmsId>,
    census: &mut Census,
    instances: bool,
) -> Checked<String> {
    let mut scope = arm.map(|a| Scope::at_arm(plan, a)).unwrap_or_default();
    scope.turns = census.development || transactional(plan);
    scope.flat = plan.facts.flat_view.get();
    scope.instances = scope.flat && instances;
    scope.parent_keys = instances;
    let split = census.fragment.is_none() && crate::routes::split::selected(plan);
    nested(plan, parent, arm, census, &scope, split)
}
// A container made solely of visit rows shares their collective inertness.
pub(crate) fn navigation_shell(plan: &Plan, id: NodesId) -> bool {
    fn visits(plan: &Plan, parent: Option<NodesId>, arm: Option<ArmsId>) -> Option<bool> {
        let mut found = false;
        for node in plan
            .nodes
            .iter()
            .filter(|n| n.parent == parent && n.arm == arm)
        {
            if !node.bindings.iter().any(|b| {
                plan.binding(b).kind == BindingKind::Prop
                    && plan.binding(b).id == PropId::NavigationKey as u16
            }) {
                return None;
            }
            found = true;
        }
        for region in plan
            .regions
            .iter()
            .filter(|r| r.parent == parent && r.arm == arm)
        {
            for arm in region.arms.iter() {
                found |= visits(plan, None, Some(arm))?;
            }
        }
        Some(found)
    }
    plan.node(id).handlers.len == 0
        && !plan.node(id).bindings.iter().any(|b| {
            plan.binding(b).kind == BindingKind::Prop
                && plan.binding(b).id == PropId::NavigationKey as u16
        })
        && visits(plan, Some(id), plan.node(id).arm) == Some(true)
}
pub(crate) fn outlet_key(plan: &Plan) -> Option<Code> {
    // A covered entry is inert, as the scene reads it: its navigation key is not its outlet's.
    let key = |n: &exact_plan::NodesRow, id: PropId| {
        n.bindings
            .iter()
            .map(|b| plan.binding(b))
            .find(|b| b.kind == BindingKind::Prop && b.id == id as u16)
    };
    plan.nodes
        .iter()
        .find(|n| key(n, PropId::NavigationBack).is_some())
        .and_then(|n| key(&n, PropId::NavigationKey))
        .map(|binding| binding.expr)
}

// Pane properties can read expressions declared outside the pane. Their
// resource inputs belong to the pane even when none of its arms read them.
pub(crate) fn pane_inputs(plan: &Plan, site: usize) -> Option<Code> {
    if plan.resources.is_empty() || !crate::routes::split::pane(plan, site) {
        return None;
    }
    outlet_key(plan).filter(|&code| {
        active::walk(plan, vec![code]).iter().any(|i| {
            i.op.operands()
                .contains(&exact_plan::Operand::Idx("resources"))
        })
    })
}

fn nested(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<ArmsId>,
    census: &mut Census,
    scope: &Scope,
    split: bool,
) -> Checked<String> {
    let mut rows = vec![];
    let ink_reach = plan
        .facts
        .ink_boundaries
        .get_or_init(|| mode::ink_reach(plan))
        .as_ref()
        .map_err(Clone::clone)?;
    let prefix = census.fragment_mode.as_deref().unwrap_or("--exact-mode-");
    let ink = &format!("{prefix}c");
    let outlet_code = outlet_key(plan);
    let outlet_literal =
        outlet_code.and_then(|code| crate::routes::split::literal_value(plan, code));
    let outlet = outlet_code.map_or(Ok(String::new()), |code| expr(plan, code))?;
    for (id, node) in plan.nodes_at(parent, arm) {
        let shape = plan
            .facts
            .shapes
            .get()
            .and_then(|shapes| shapes.site(id).map(|site| (shapes, site)));
        let node_site = id;
        let node_id = NodesId(id as u32);
        let retained_modes = mode::retained(plan);
        let folded = crate::mode::folded(plan, node_id);
        let boundary = folded.is_none() && mode::has_pin(plan, node_id);
        let (mode, tuples) = match folded {
            Some(tuple) => (String::new(), [tuple].into()),
            None => crate::mode::compose(plan, node_id, scope)?,
        };
        census.take(
            format!("node:{id}"),
            crate::active::events::reach::admit(plan, id),
            (),
        );
        let mut tokens = std::collections::BTreeMap::new();
        let element_result = crate::projection::nodes::plan_element(plan, &node);
        let invalid_element = element_result.is_err();
        let (element, namespace) = census.take(
            format!("node:{id}"),
            element_result,
            ("div".into(), crate::projection::nodes::HTML),
        );
        let heading = census.take(format!("node:{id}"), heading_tag(plan, &node, scope), None);
        let tag = heading.as_deref().unwrap_or(&element);
        census.input |= (tag == "input" && node.node_type != NodeType::Control as u8
            || matches!(tag, "select" | "input")
                && node
                    .handlers
                    .iter()
                    .any(|id| plan.handler(id).event == exact_plan::EventKind::Input))
            && node.handlers.len <= 1;
        census.events_multiple |= node.handlers.len > 1;
        let pressable = node.node_type == NodeType::Pressable as u8 && tag == "button";
        let editable_button = census.edit_scripts.is_some()
            && census.fragment.is_none()
            && tag == "button"
            && mode::style(plan, &node, StyleId::Appearance).is_some();
        census.editable_button_layout |= editable_button;
        let (mut attrs, mut styles, mut text, mut press, mut inert) =
            (vec![], vec![], None, "null".to_string(), String::new());
        let mut split_key = None;
        let mut always_shown = false;
        let split_modal = split && crate::routes::split::modal(plan, id);
        if census.pointer.marks(id as u32) {
            let marker =
                shape.map_or_else(|| id.to_string(), |(_, site)| format!("s[{}]", site.level));
            attrs.push(format!("'data-exact-pointer':{marker}"));
        }
        let mut pin = String::new();
        if boundary && !mode::attached(plan, node_id) {
            if crate::window_mode::managed_pins(plan) {
                census.mode_children = true;
                let mode =
                    if crate::window_mode::floating_pins(plan) && mode::fixed_pin(plan, node_id) {
                        census.view_functions.constant(&mode, None)
                    } else {
                        mode
                    };
                pin = format!(",mode:{mode}");
            } else {
                attrs.push(format!("'data-exact-mode':{mode}"));
            }
        }
        let pins = crate::mode::attached_children(plan, node_id)
            .into_iter()
            .map(|child| {
                let (tuple, _) = crate::mode::compose(plan, child, scope)?;
                Ok(format!("['n{}'+k,{tuple}]", child.0))
            })
            .collect::<Checked<Vec<_>>>()?;
        let pins = if pins.is_empty() {
            String::new()
        } else {
            census.mode_children = true;
            let inputs = crate::bindings::inputs(plan, crate::mode::inputs(plan, node_id), scope)?;
            let body = format!("[{}]", pins.join(","));
            let value =
                crate::bindings::keep(plan, scope, &format!("'p{id}'"), inputs, &body, census);
            format!(",pins:{value}")
        };
        if plan.facts.authored_tab_keys.contains(&(id as u32)) {
            attrs.push("'data-exact-key':''".into());
        }
        if scope.instances && plan.router.is_some() && crate::routes::entry_frame(plan, &node) {
            attrs.push("'data-route-frame':k".into());
        }
        let mut scroll_frame = String::new();
        let mut link_ink = None;
        let mut live_styles = Vec::new();
        let default_css = crate::projection::nodes::default_css(
            NodeType::from_wire(node.node_type).ok_or("node kind beyond the schema")?,
            mode::style(plan, &node, StyleId::OverflowY).is_some(),
        );
        if !default_css.is_empty() {
            styles.push(quote(default_css));
        }
        if node.node_type == NodeType::Head as u8 {
            attrs.push("'data-head':true".into());
        }
        let demand = &ink_reach[id];
        let has_color = mode::style(plan, &node, StyleId::TextColor)
            .is_some_and(|b| crate::projection::nodes::keep_style(tag, b.id, b.written));
        let implied = demand.reads && !has_color;
        let fallback = if pressable { "unset" } else { "revert-layer" };
        let mut base = String::new();
        if pressable {
            attrs.push("type:\"button\"".into());
            let reset = crate::projection::RESET;
            base.push_str(if implied {
                reset.strip_suffix("color:inherit;").unwrap()
            } else {
                reset
            });
        }
        if demand.pin {
            attrs.push(format!("'data-exact-ink':{}", quote(fallback)));
            base.push_str(&mode::boundary_ink(plan, &tuples, ink, fallback, census));
        } else if implied {
            base.push_str(&format!("color:var({ink},{fallback});"));
        }
        if !base.is_empty() {
            styles.push(quote(&base));
        }
        let omitted_color = census.paint.is_some()
            && census
                .sites
                .get(id)
                .is_some_and(|site| crate::paint_edit::direct_omitted_color(site).is_some());
        let mut paint_parts = Vec::new();
        let mut declared = exact_kernel::StyleMask::EMPTY;
        for id in node.bindings.iter() {
            let b = plan.binding(id);
            if props::native_focus_hint(&b) {
                census.record(format!("binding {}", id.0), "script");
                continue;
            }
            let site = format!("binding:{}", id.0);
            let emitted = (|| -> Checked<()> {
                if invalid_element && b.id == PropId::ImageSource as u16 {
                    return Ok(());
                }
                // Only the projection that uses the value registers its retained factory.
                let read = |census: &mut Census| census.expression(plan, b.expr, scope, &site);
                let keep = |census: &mut Census, value: String| {
                    if shape.is_some() {
                        Ok(value)
                    } else {
                        crate::bindings::value(plan, b.expr, scope, &site, value, census)
                    }
                };
                if b.kind == BindingKind::Style {
                    if crate::mode::pin(&b) {
                        return Ok(());
                    }
                    if !crate::projection::nodes::keep_style(tag, b.id, b.written) {
                        return Ok(());
                    }
                    if !crate::projection::STYLES
                        .iter()
                        .any(|(s, ..)| *s as u16 == b.id)
                    {
                        if let Some(name) = StyleId::from_bit(b.id.into())
                            .and_then(crate::projection::styles::local_inset_name)
                        {
                            return Err(format!("style {name} projection"));
                        }
                        return Err(format!("resource style {} projection", b.id));
                    }
                    if census.pointer.binding(id.0) {
                        declared.set(StyleId::from_bit(b.id as u32).expect("validated style"));
                        return Ok(());
                    }
                    if link_color(plan, &b, tag) {
                        let native = exact_plan::Value::str("LinkText");
                        let (color, _) = mode::leaf(plan, &b, &native, &[0].into(), census)?;
                        let color = demand.color(plan, ink, color.text, None)?;
                        let inherit = demand.color(plan, ink, "color:inherit;".into(), None)?;
                        let value = read(census);
                        let value = keep(census, value)?;
                        let ink = format!(
                            "((v)=>{{if(v==='inherit')return '{inherit}';if(v==='LinkText')return {};throw Error('A live routed link tint needs LinkText or inherit')}})({value})",
                            quote(&color)
                        );
                        link_ink = Some(ink.clone());
                        styles.push(ink);
                        census.record(format!("binding {}", id.0), "script");
                        return Ok(());
                    }
                    let mut color_scope = scope.clone();
                    color_scope.dimension_strings = crate::bindings::length(&b);
                    color_scope.root_background =
                        parent.is_none() && b.id == StyleId::BackgroundColor as u16;
                    let (css, _) = crate::expr::finite(plan, b.expr, &color_scope, &mut |value| {
                        let (css, themed) = crate::mode::leaf(plan, &b, value, &tuples, census)?;
                        census.root_height |= parent.is_none() && css.root_height;
                        census.paired_paint |= css.paired
                            && (!shadow_binding(&b) || census.mounted_shadows.contains(&node_site));
                        if themed {
                            let name = exact_kernel::StyleId::from_bit(b.id as u32).unwrap().name();
                            tokens.insert(name, value.text().to_string());
                        }
                        let css = if b.id == StyleId::TextColor as u16 {
                            demand.color(plan, ink, css.text, themed.then_some((&b, value)))?
                        } else {
                            css.text
                        };
                        Ok(quote(&css))
                    })?;
                    if heading.is_some() || pressable {
                        declared.set(
                            exact_kernel::StyleId::from_bit(b.id as u32).expect("validated style"),
                        );
                    }
                    let literal = serde_json::from_str::<String>(&css).is_ok();
                    if let Some(edit) = &mut census.shadow_edit {
                        if shadow_binding(&b) {
                            edit.used = true;
                            if !literal {
                                edit.alternatives.insert(id.0, css.clone());
                            }
                        }
                    }
                    if literal {
                        if census.paint.is_some()
                            && (omitted_color || crate::paint_edit::eligible(&b))
                        {
                            paint_parts.push((id.0 as usize, styles.len()));
                        }
                        styles.push(css);
                    } else {
                        live_styles.push(crate::bindings::value(
                            plan, b.expr, scope, &site, css, census,
                        )?);
                    }
                } else if b.kind == BindingKind::Prop {
                    let prop = PropId::from_wire(b.id).ok_or("unknown property")?;
                    if split && crate::routes::split::owns_property(plan, node_site, prop) {
                        return Ok(());
                    }
                    let head = (node.node_type == NodeType::Head as u8)
                        .then(|| crate::head::field(prop))
                        .flatten();
                    let nav = matches!(prop, PropId::NavigationKey | PropId::NavigationBack);
                    let inert_key = prop == PropId::NavigationKey
                        && !outlet.is_empty()
                        && crate::routes::split::pane(plan, node_site);
                    let controlled =
                        || crate::projection::nodes::needs_control(plan, node_site, &node);
                    if head.is_none()
                        && !inert_key
                        && (nav
                            && (crate::routes::joined(plan)
                                || census.development && plan.router.is_some()
                                || plan
                                    .handlers
                                    .iter()
                                    .any(|h| h.event == exact_plan::EventKind::Navigate))
                            || prop == PropId::Value && tag == "select" && !controlled()
                            || prop == PropId::SemanticTag
                            || prop == PropId::ListRows && node.node_type == NodeType::List as u8
                            || prop == PropId::Type && matches!(tag, "progress" | "select")
                            || heading.is_some()
                                && matches!(
                                    prop,
                                    PropId::AccessibilityRole
                                        | PropId::AccessibilityHeadingLevel
                                        | PropId::FontShorthand
                                ))
                    {
                        return Ok(());
                    }
                    let inert_prop =
                        matches!(props::disposition(prop), props::Disposition::Inert(_));
                    let value = match (shape, prop) {
                        (Some(_), PropId::TestId) => "s[4]".into(),
                        (Some((shapes, site)), PropId::Text) => {
                            shapes.text(site, census.development)
                        }
                        _ if inert_prop => String::new(),
                        _ => read(census),
                    };
                    if census.refusals.keys().any(|(owner, _)| owner == &site) {
                        return Ok(());
                    }
                    if let Some(field) = head {
                        attrs.push(format!("'data-head-{field}':{}", keep(census, value)?));
                    } else if inert_key {
                        if let Some(index) = crate::route_scroll::frame(plan, b.expr, scope) {
                            scroll_frame = format!(",scrollFrame:items[{index}][0]");
                        }
                        let value = keep(census, value)?;
                        inert = format!(",inert:{value}!=={outlet}");
                        always_shown = outlet_literal.is_some_and(|key| {
                            crate::routes::split::literal_value(plan, b.expr) == Some(key)
                        });
                        if split {
                            attrs.push(format!("'data-route-top':{value}==={outlet}"));
                            if split_modal {
                                attrs.push(format!("'data-route-modal':{value}"));
                            }
                            if let Some(width) = crate::routes::split::width(plan, node_site) {
                                attrs.push(format!("'data-route-list':splitActive?'{width}':''"));
                                split_key = Some(value);
                            }
                        }
                    } else if prop == PropId::Text {
                        text = Some(keep(census, value)?);
                    } else if !(prop == PropId::AccessibilityRole
                        && ((pressable || editable_button && !b.written) && value == r#""button""#
                            || node.node_type == NodeType::Control as u8
                                && value == r#""progressbar""#)
                        || props::omitted(prop, &value)
                            && !(prop == PropId::Checked && controlled()))
                    {
                        attrs.push(props::expression_scoped(
                            plan,
                            node_site,
                            prop,
                            b.expr,
                            &value,
                            tag,
                            namespace,
                            scope,
                            || keep(census, value.clone()),
                        )?);
                    }
                } else {
                    return Err("resource binding projection".into());
                }
                Ok(())
            })();
            census.take(&site, emitted, ());
            if census.refusals.keys().any(|(owner, _)| owner == &site) {
                continue;
            }
            let key = format!("binding {}", id.0);
            if !census.drops(&key) {
                census.record(key, "script");
            }
        }
        let control = crate::control::row_kind(plan, id, &node);
        if crate::control::readonly(plan, id, &node) {
            attrs.push("readonly:''".into());
        }
        let layout = census
            .layout_defaults
            .mark(heading.is_some(), pressable, declared);
        if let Some(marker) = layout.filter(|_| !editable_button) {
            attrs.push(format!("'data-exact-layout':'{marker}'"));
        }
        let kind = props::literal(plan, id, PropId::Type);
        if control == 1
            && kind.as_deref() == Some("checkbox")
            && !props::has_prop(plan, id, PropId::Checked)
        {
            attrs.push("checked:null".into());
        }
        if props::stepped_range(plan, id) {
            attrs.retain(|a| !a.starts_with("min:"));
            attrs.insert(0, format!("min:{}", props::range_min(plan, id, scope)?));
        }
        if kind.as_deref() == Some("range") {
            attrs.sort_by_key(|a| usize::from(a.starts_with("value:")));
        }
        let mut choice = String::new();
        if let Some(site) = census.sites.get_mut(id) {
            if editable_button {
                site["button_layout"] = serde_json::json!(layout);
            }
            if let Some(selection) =
                crate::provenance::selection_expression(&census.selections, id, scope)?
            {
                if retained_modes {
                    choice = format!(",selection:()=>{selection}");
                } else {
                    attrs.push(format!("'data-selection':{selection}"));
                }
            }
            if let Some(tuple) = folded.filter(|_| !tokens.is_empty() && retained_modes) {
                site["tuple"] = crate::mode::words(plan, tuple).join(" ").into();
            }
            site["site"]["tokens"] = serde_json::json!(tokens.into_iter().collect::<Vec<_>>());
            let id_expr =
                shape.map_or_else(|| id.to_string(), |(_, site)| format!("s[{}]", site.level));
            attrs.push(format!("'data-site':{id_expr}"));
            let mut css = String::new();
            let mut parts = Vec::new();
            let mut paint_parts = paint_parts.into_iter().peekable();
            for (index, part) in styles.iter().enumerate() {
                if let Ok(part) = serde_json::from_str::<String>(part) {
                    let start = css.len();
                    css.push_str(&part);
                    if let Some((binding, _)) = paint_parts.next_if(|(_, part)| *part == index) {
                        parts.push((binding, start..css.len()));
                    }
                }
            }
            if let Some(paint) = &mut census.paint {
                paint.record(
                    id,
                    crate::paint_edit::Record {
                        css: css.clone(),
                        parts,
                    },
                    omitted_color,
                );
            }
            census.styles.insert(id, css);
            let suffix = link_ink.into_iter().chain(live_styles).collect::<Vec<_>>();
            attrs.push(format!(
                "style:{}",
                if suffix.is_empty() {
                    "''".into()
                } else {
                    suffix.join("+")
                }
            ));
        } else {
            styles.extend(live_styles);
            if !styles.is_empty() {
                attrs.push(format!("style:{}", styles.join("+")));
            }
        }
        let mut handlers = Vec::new();
        let mut mounted_action = None;
        let node_site = exact_plan::NodesId(id as u32);
        for id in node.handlers.iter() {
            let h = plan.handler(id);
            if plan.facts.cold_region.is_some() && h.event == exact_plan::EventKind::Navigate {
                continue;
            }
            if crate::routes::input(plan)
                && tag == "a"
                && crate::snapshot::navigation(plan, node_site, true)
            {
                let key = format!("handler {}", id.0);
                if !census.drops(&key) {
                    census.record(key, "markup");
                }
                census.emitted_handlers += 1;
                continue;
            }
            let site = format!("handler:{}", id.0);
            let mut body = census.expression(plan, plan.action(h.action).body, scope, &site);
            use exact_plan::EventKind::{Intersect, Reachstart};
            let in_window = match h.event {
                Reachstart => crate::list_window::pitch(plan, node_site).is_some(),
                Intersect => crate::list_window::owns_intersection(plan, &node),
                _ => false,
            };
            let event = match crate::active::events::admit_for(h.event, in_window) {
                Ok(event) => {
                    if node.node_type == NodeType::Control as u8 {
                        crate::active::events::on_control(
                            event,
                            &props::literal(plan, node_site.0 as usize, PropId::Type)
                                .unwrap_or_default(),
                        )
                    } else {
                        event
                    }
                }
                Err(why) => {
                    census.refuse(&site, why);
                    continue;
                }
            };
            if census.development && plan.router.is_some() && tag == "a" {
                body = "e.preventDefault();".to_owned() + &body;
            }
            let extra = crate::active::events::extended(h.event);
            if extra
                || (h.event == exact_plan::EventKind::Input
                    && !(census.development || transactional(plan)))
            {
                let authored = h.args.len as usize;
                let count = (plan.action(h.action).params.len as usize)
                    .checked_sub(authored)
                    .ok_or("event arguments exceed action parameters")?;
                let values = crate::active::events::arguments(
                    event,
                    count,
                    event.carried == crate::active::events::Carried::Scroll
                        && crate::list_window::pitch(plan, node_site).is_some(),
                )?;
                let prefix = values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| format!("const p{}={v};", authored + i))
                    .collect::<String>();
                body = prefix + &body;
            }
            if scope.instances && plan.facts.route_inputs.contains(&(id.0 as usize)) {
                body = crate::control_emission::routed_payload(h.args.len, &body);
            }
            let mode_arg = crate::window_mode::argument(plan);
            press = if let Some((shapes, _)) = shape {
                mounted_action = Some(shapes.action(h, &body, mode_arg));
                "shapeDoor".into()
            } else {
                let args: Vec<_> = h.args.iter().collect();
                for (index, arg) in args.iter().enumerate().rev() {
                    body = format!(
                        "((p{index})=>{{{body}}})({});",
                        census.expression(plan, plan.arg(*arg).expr, scope, &site)
                    );
                }
                if !(census.development || transactional(plan)) {
                    if guarded(plan, None)
                        || crate::routes::visit_state(plan)
                        || scope.instances
                            && crate::routes::wrap_direct_handlers(plan, census.development)
                    {
                        format!("e=>{{e.stopPropagation();turn(({mode_arg})=>{{{body}}})}}")
                    } else {
                        format!("e=>{{e.stopPropagation();{}gates();render()}}", body)
                    }
                } else {
                    let body = if h.event == exact_plan::EventKind::Input {
                        format!(
                            "const p{}={};{body}",
                            h.args.len,
                            crate::active::events::arguments(event, 1, false)?[0]
                        )
                    } else {
                        body
                    };
                    format!(
                        "e=>{{e.stopPropagation();{}turn(({mode_arg})=>{{{body}}})}}",
                        if matches!(
                            h.event,
                            exact_plan::EventKind::Reachstart
                                | exact_plan::EventKind::Reachend
                                | exact_plan::EventKind::Hover
                        ) {
                            "return "
                        } else {
                            ""
                        }
                    )
                }
            };
            if node.handlers.len > 1 {
                handlers.push(format!(
                    "{{press:{press}{}}}",
                    crate::active::events::event_field(h.event)
                ));
            }
            let key = format!("handler {}", id.0);
            if !census.drops(&key) {
                census.record(key, "script");
            }
        }
        let shell = !outlet.is_empty() && navigation_shell(plan, NodesId(id as u32));
        let window = (!shell && split_key.is_none())
            .then(|| crate::list_window::pitch(plan, node_id))
            .flatten();
        if let Some(window) = window {
            census.list_windows.include(window);
            if !props::has_prop(plan, id, PropId::AccessibilityRole) {
                attrs.push("role:'list'".into());
            }
        }
        let mut shell_children = None;
        let content = if let Some(markup) = crate::markup::content(plan, id)? {
            format!("children:{}", markup.rows(id))
        } else if let Some(t) = text {
            format!("text:{t}")
        } else {
            let children = {
                let children = nested(
                    plan,
                    Some(NodesId(id as u32)),
                    node.arm,
                    census,
                    scope,
                    split,
                )?;
                let children = crate::drawing::children(plan, &node, id, scope, census, children);
                let children = if tag == "select" {
                    format!(
                        "[{{tag:'option',key:'b{id}'+k,attrs:{{'data-control-blank':'',role:'none',hidden:'',disabled:''}},text:''}},...{children}]"
                    )
                } else {
                    children
                };
                let children = if tag == "select" || boundary {
                    crate::bindings::options(plan, id, scope, children, census)?
                } else {
                    children
                };
                let children = if shell {
                    shell_children = Some(children);
                    inert = ",inert:children.every(row=>row.inert===true)".into();
                    if split {
                        let top = if crate::viewport_list::enabled(plan) {
                            crate::viewport_list::TOP
                        } else {
                            "row.attrs['data-route-top']===true"
                        };
                        attrs.push(format!("'data-route-top':children.some(row=>{top})"));
                    }
                    "children".into()
                } else {
                    children
                };
                let property = |prop: PropId| {
                    node.bindings
                        .iter()
                        .map(|b| plan.binding(b))
                        .find(|b| b.kind == BindingKind::Prop && b.id == prop as u16)
                        .map(|b| lower(plan, b.expr, scope))
                        .transpose()
                };
                match property(PropId::Virtualized)? {
                    Some(_) if window.is_some() => children,
                    Some(enabled) => {
                        let estimate =
                            property(PropId::EstimatedItemHeight)?.unwrap_or("32".into());
                        if crate::viewport_list::enabled(plan) {
                            format!(
                                "viewportStyleRows({children},({enabled})?'content-visibility:auto;contain-intrinsic-size:auto '+({estimate})+'px;flex-shrink:0;':'')"
                            )
                        } else {
                            format!(
                                "{children}.map(row=>({{...row,attrs:{{...row.attrs,style:(row.attrs.style||'')+(({enabled})?'content-visibility:auto;contain-intrinsic-size:auto '+({estimate})+'px;flex-shrink:0;':'')}}}}))"
                            )
                        }
                    }
                    None => {
                        if shell {
                            children
                        } else {
                            crate::bindings::hidden(
                                plan,
                                id,
                                scope,
                                if always_shown { "" } else { &inert },
                                split_key.is_some(),
                                children,
                                census,
                            )?
                        }
                    }
                }
            };
            if let Some(key) = &split_key {
                format!(
                    "...routeSplitView('s{id}'+k,{key}==={outlet}||splitActive&&routeSplitMedia.matches,shown=>{children})"
                )
            } else {
                format!("children:{children}")
            }
        };
        census.emitted_handlers += if node.handlers.len > 1 {
            handlers.len()
        } else {
            usize::from(press != "null")
        };
        let interaction = if let Some(action) = mounted_action {
            format!(",press:{press},action:{action},site:s,instance:k")
        } else if node.handlers.len > 1 {
            format!(",events:[{}]", handlers.join(","))
        } else if crate::routes::enabled(plan) && plan.handlers.is_empty() {
            String::new()
        } else {
            format!(",press:{press}")
        };
        let event = node
            .handlers
            .iter()
            .next()
            .map(|id| plan.handler(id).event)
            .filter(|kind| {
                node.handlers.len == 1
                    && (crate::active::events::extended(*kind)
                        || (*kind == exact_plan::EventKind::Press
                            && node.node_type == NodeType::Control as u8
                            && matches!(tag, "input" | "select"))
                        || (*kind == exact_plan::EventKind::Input
                            && !(census.development || transactional(plan))))
            })
            .map(crate::active::events::event_field)
            .unwrap_or_default();
        let key = shape.map_or_else(
            || format!("'n{id}'+k"),
            |(_, site)| format!("'n'+s[{}]+k", site.level),
        );
        let split_row = if split_key.is_some() {
            ",split:splitActive"
        } else {
            ""
        };
        let window = window
            .map(|window| window.row_fields(plan))
            .unwrap_or_default();
        let draft = crate::control::window_draft(plan, id, &node);
        census.window_drafts |= draft;
        let draft = if draft { ",windowDraft:true" } else { "" };
        let row = format!(
            "{{tag:'{tag}'{}{},key:{key},attrs:{{{}}},{content}{interaction}{event}{inert}{split_row}{scroll_frame}{choice}{pins}{pin}{window}{draft}}}",
            if namespace == crate::projection::nodes::SVG {
                format!(",ns:{}", quote(namespace))
            } else {
                String::new()
            },
            ["", ",control:1", ",control:2"][control as usize],
            attrs.join(",")
        );
        let row = if let Some(key) = split_key {
            format!("((splitActive)=>({row}))(routeSplitRoot({key}))")
        } else {
            row
        };
        let row = match shell_children {
            Some(children) if scope.flat => {
                let env = crate::shapes::environment(plan, scope);
                let mut params = vec!["children".to_owned(), "k".to_owned()];
                params.extend(env);
                let factory = census
                    .view_functions
                    .declare(&params.join(","), &format!("return {row}"));
                format!("{factory}({children},{})", params[1..].join(","))
            }
            Some(children) => format!("((children)=>({row}))({children})"),
            None => row,
        };
        let row = if crate::active::events::form(plan, &node) {
            format!("{{tag:'form',key:'f{id}'+k,attrs:{{novalidate:''}},children:[{row}]}}")
        } else {
            row
        };
        if let Some((shapes, site)) = shape {
            if let Some(row) = shapes.row(site, row) {
                rows.push((node.order, row));
            }
            continue;
        }
        let row = crate::bindings::row(plan, id, scope, row, census)?;
        rows.push((node.order, row));
    }
    for (id, region) in plan.regions_at(parent, arm) {
        let subject = census.expression(plan, region.subject, scope, &format!("region:{id}"));
        // Each arm is one frame; a row binds its item (and its index, where the plan reads one), a match's first arm its value.
        let joined = crate::routes::joined(plan);
        let v = scope.next(joined);
        let indexed = joined && crate::expr::indexed(plan);
        let index = crate::expr::indexed(plan);
        let index = index.then(|| format!("x{}", v.trim_start_matches('v')));
        let (subject, row) = match &index {
            Some(x) if region.kind == RegionKind::Each => {
                (format!("{subject}.map((v,i)=>[v,i])"), format!("[{v},{x}]"))
            }
            _ => (subject, v.clone()),
        };
        let arms = region
            .arms
            .iter()
            .enumerate()
            .map(|(n, a)| {
                if crate::bindings::dead_length_arms(plan).contains(&a)
                    || plan
                        .facts
                        .route_arms
                        .as_ref()
                        .and_then(|arms| arms.get(&(id as u32)))
                        .is_some_and(|selected| *selected != n)
                {
                    return Ok(("[]".into(), scope.clone()));
                }
                let inner = match region.kind {
                    RegionKind::Each => scope.with(Some(v.clone()), index.clone(), false),
                    RegionKind::Match if n == 0 => {
                        scope.with(Some(v.clone()), None, subject.ends_with(".failure"))
                    }
                    _ => scope.with(None, None, false),
                }
                .in_region(id as u32);
                let body = nested(plan, None, Some(a), census, &inner, split)?;
                Ok((body, inner))
            })
            .collect::<Checked<Vec<_>>>()?;
        let value = if scope.flat {
            view_arms::emit(
                plan,
                census,
                scope,
                id,
                region.kind,
                &subject,
                region.key,
                &v,
                index.as_deref(),
                &arms,
            )?
        } else {
            let arms = arms.into_iter().map(|(body, _)| body).collect::<Vec<_>>();
            let key = || {
                key_expr(
                    plan,
                    region.key,
                    &scope.with(Some(v.clone()), index.clone(), false),
                )
            };
            match (region.kind, arms.as_slice()) {
                (RegionKind::When, [a]) if indexed => format!(
                    "...({subject}?((items,indices)=>{a})([undefined,...items],[undefined,...indices]):[])"
                ),
                (RegionKind::When, [a]) if joined => {
                    format!("...({subject}?((items)=>{a})([undefined,...items]):[])")
                }
                (RegionKind::When, [a]) => format!("...({subject}?{a}:[])"),
                (RegionKind::When, [a, b]) if indexed => format!(
                    "...({subject}?((items,indices)=>{a})([undefined,...items],[undefined,...indices]):((items,indices)=>{b})([undefined,...items],[undefined,...indices]))"
                ),
                (RegionKind::When, [a, b]) if joined => format!(
                    "...({subject}?((items)=>{a})([undefined,...items]):((items)=>{b})([undefined,...items]))"
                ),
                (RegionKind::When, [a, b]) => format!("...({subject}?{a}:{b})"),
                (RegionKind::Each, [a])
                    if indexed
                        && (crate::bindings::scoped(plan)
                            || plan.slots.iter().any(|s| s.owner.is_some())) =>
                {
                    format!(
                        "...each({subject},([v,x])=>((items,indices)=>{})([v,...items],[x,...indices]),([v,x],key)=>((items,indices,parentKey)=>{{const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]]);return {a}}})([v,...items],[x,...indices],k))",
                        key()?
                    )
                }
                (RegionKind::Each, [a]) if indexed => format!(
                    "...each({subject},([v,x])=>((items,indices)=>{})([v,...items],[x,...indices]),([v,x],key)=>((items,indices)=>{{const k='r{id}:'+key;return {a}}})([v,...items],[x,...indices]))",
                    key()?
                ),
                (RegionKind::Each, [a]) if joined && scope.parent_keys => format!(
                    "...each({subject},v=>((items)=>{})([v,...items]),(v,key)=>((items,parentKey)=>{{const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]]);return {a}}})([v,...items],k))",
                    key()?
                ),
                (RegionKind::Each, [a]) if joined => format!(
                    "...each({subject},v=>((items)=>{})([v,...items]),(v,key)=>((items)=>{{const k='r{id}:'+key;return {a}}})([v,...items]))",
                    key()?
                ),
                (RegionKind::Each, [a])
                    if crate::bindings::scoped(plan)
                        || plan
                            .slots
                            .iter()
                            .any(|s| s.owner.is_some() && sources::delayed(plan, s)) =>
                {
                    format!(
                        "...each({subject},{}=>{},({row},key)=>((parentKey)=>{{const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]]);return {a}}})(k))",
                        if index.is_some() {
                            format!("({row})")
                        } else {
                            row.clone()
                        },
                        key()?
                    )
                }
                (RegionKind::Each, [a]) => format!(
                    "...each({subject},{}=>{},({row},key)=>{{const k='r{id}:'+key;return {a}}})",
                    if index.is_some() {
                        format!("({row})")
                    } else {
                        row.clone()
                    },
                    key()?
                ),
                (RegionKind::Match, [a, b]) if indexed => format!(
                    "...(({v})=>((items,indices)=>{v}===null?{b}:{a})([{v},...items],[undefined,...indices]))({subject})"
                ),
                (RegionKind::Match, [a, b]) => format!("...(({v})=>{v}===null?{b}:{a})({subject})"),
                _ => return Err("resource region beyond keyed each and option match".into()),
            }
        };
        if region.kind == RegionKind::Each && !crate::viewport_list::retained(plan, id) {
            plan.facts.view_each.set(true);
        }
        rows.push((
            region.order,
            crate::viewport_list::region(plan, id, scope, value, census)?,
        ));
    }
    rows.sort_by_key(|r| r.0);
    let root = parent.is_none() && arm.is_none();
    let rows = rows.into_iter().map(|r| r.1).collect::<Vec<_>>().join(",");
    let mut initializers = Vec::new();
    if let Some(owner) = arm.filter(|_| parent.is_none()) {
        let dynamic = plan
            .slots
            .iter()
            .any(|s| s.owner == Some(owner) && sources::delayed(plan, s));
        if dynamic || scope.instances {
            for (i, id) in slots(plan).iter().enumerate() {
                let slot = &plan.slots[*id as usize];
                if slot.owner == Some(owner) {
                    initializers.push(if sources::delayed(plan, slot) {
                        let value = crate::list_maximum::admit(
                            plan,
                            slot.ty,
                            census.expression(plan, slot.init, scope, &format!("slot:{id}")),
                            plan.str(slot.name),
                        );
                        format!("routeLocal({i},k,()=>{value})")
                    } else {
                        format!("routeLocal({i},k)")
                    });
                }
            }
        }
    } else if root
        && plan
            .slots
            .iter()
            .any(|s| s.owner.is_none() && sources::delayed(plan, s))
    {
        initializers.push("initialize()".into());
    }
    if initializers.is_empty() {
        Ok(format!("[{rows}]"))
    } else {
        Ok(format!("({},[{rows}])", initializers.join(",")))
    }
}
pub(crate) fn slots<'a>(plan: &'a Plan) -> &'a [u32] {
    if let Some(cold) = &plan.facts.cold_region {
        &cold.slots
    } else {
        plan.facts.slots.get_or_init(|| reached(plan))
    }
}
fn reached(plan: &Plan) -> Vec<u32> {
    let mut reached = active::writable(plan).clone();
    reached.extend(plan.mutations.iter().map(|m| m.slot.0));
    let mut codes = plan
        .bindings
        .iter()
        .filter(|b| !props::native_focus_hint(b))
        .map(|b| b.expr)
        .collect::<Vec<_>>();
    codes.extend(plan.regions.iter().flat_map(|r| [r.subject, r.key]));
    codes.extend(
        plan.nodes
            .iter()
            .flat_map(|n| crate::drawing::codes(plan, &n)),
    );
    codes.extend(
        plan.derives
            .iter()
            .filter(|d| d.owner.is_none())
            .map(|d| d.body),
    );
    for r in &plan.resources {
        codes.extend(active::resource_inputs(plan, r));
    }
    codes.extend(plan.handlers.iter().map(|h| plan.action(h.action).body));
    reached.extend(
        plan.timers
            .iter()
            .flat_map(|t| active::access(plan, plan.action(t.action).body, Opcode::StoreSlot)),
    );
    codes.extend(
        plan.timers
            .iter()
            .flat_map(|t| [t.gate, t.key, plan.action(t.action).body]),
    );
    for code in codes {
        reached.extend(active::access(plan, code, Opcode::LoadSlot));
    }
    loop {
        let before = reached.len();
        for id in reached.clone() {
            reached.extend(active::access(
                plan,
                plan.slots[id as usize].init,
                Opcode::LoadSlot,
            ));
        }
        if reached.len() == before {
            break;
        }
    }
    reached
        .into_iter()
        .filter(|id| plan.router != Some(exact_plan::SlotsId(*id)))
        .collect()
}
pub(crate) const RUNTIME: &str = include_str!("resource.js");
pub(crate) fn each_runtime(plan: &Plan, source: &str, flat: bool) -> Checked<String> {
    let hook = crate::active::events::replace_once;
    let mut each = source.to_owned();
    let mut emit = "return emit(v,id+':'+ordinal);";
    if flat {
        each = hook(&each, "rows,key,emit)", "rows,key,emit,site)")?;
        each = hook(&each, "key(v)", "key(v,site)")?;
        let named = "return emit(v,id+':'+ordinal,site);";
        each = hook(&each, emit, named)?;
        emit = named;
    }
    if crate::projection::nodes::scoped_ids(plan) {
        each = hook(&each, "function each(", "const $ids=[];function each(")?;
        each = hook(
            &each,
            emit,
            &format!("$ids.push(id+':'+ordinal);try{{{emit}}}finally{{$ids.pop();}}"),
        )?;
    }
    Ok(each)
}

pub(crate) fn script(plan: &Plan, page: &mut Page, census: &mut Census) -> Checked<()> {
    if crate::routes::enabled(plan) || census.development && plan.router.is_some() {
        crate::routes::script(plan, page, census)?;
        return Ok(());
    }
    if census.development || transactional(plan) {
        crate::mutation::script(plan, page, census, census.development, None)?;
        return Ok(());
    }
    if plan.router.is_some() || !plan.mutations.is_empty() {
        return Err("resource routes or mutations".into());
    }
    let mut js = crate::expr::SCRIPT_START.to_owned();
    js.push_str("const r=document.currentScript.parentElement;");
    let extended = sources::extended(plan);
    let maximum_start = js.len();
    for (id, index) in slots(plan).iter().enumerate() {
        census.record(format!("slot {index}"), "script");
        let init = sources::initial(plan, *index, census);
        js.push_str(&format!("let s{id}={init};"));
    }
    if let Some(initializers) = sources::root_initializers(plan, census) {
        js.push_str(&initializers);
    }
    if extended {
        js.push_str(&sources::helpers(plan));
    }
    js.push_str("function scalar(v,t){if(typeof v!==t||(t==='number'&&!Number.isFinite(v)))throw Error('shape');return v}function array(v){if(!Array.isArray(v))throw Error('shape');return v}const resources=[");
    for (id, r) in plan.resources.iter().enumerate() {
        let initial = sources::resource(plan, r)?;
        let fetch = plan
            .fetches
            .iter()
            .find(|f| plan.str(plan.sources[f.source.0 as usize].name) == plan.str(r.source))
            .ok_or("resource needs a declared source")?;
        let request = if sources::carried(plan, fetch) || !plan.str(fetch.body).is_empty() {
            if fetch.params.len != r.args.len {
                return Err("resource source argument count".into());
            }
            let args = sources::arguments(plan, r)?;
            format!("({})([{args}])", sources::request(plan, fetch)?)
        } else {
            let mut url = plan.str(fetch.url).to_string();
            if fetch.params.len != r.args.len {
                return Err("resource source argument count".into());
            }
            for (part, arg) in fetch.params.iter().zip(r.args.iter()) {
                let arg = crate::lowering::lower(plan, plan.arg(arg).expr)?;
                let crate::lowering::Expr::Text(value) = arg.value else {
                    return Err("resource request needs constant string arguments".into());
                };
                let encoded = value.bytes().fold(String::new(), |mut out, b| {
                    use std::fmt::Write;
                    if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                        out.push(b as char);
                    } else {
                        write!(out, "%{b:02X}").unwrap();
                    }
                    out
                });
                url = url.replace(
                    &format!("{{{}}}", plan.str(plan.fetch_parts[part.0 as usize].name)),
                    &encoded,
                );
            }
            format!(
                "({{method:{},url:{},body:'',headers:[]}})",
                quote(plan.str(fetch.method)),
                quote(&url)
            )
        };
        let gate = r
            .gate
            .iter()
            .map(|a| expr(plan, plan.arg(a).expr))
            .collect::<Checked<Vec<_>>>()?;
        // An absent gate state is unevaluated; false is the engine's sleeping state.
        let source = if extended {
            format!("source:{},", quote(plan.str(r.source)))
        } else {
            String::new()
        };
        js.push_str(&format!("{{{source}value:{initial},pending:false,failed:false,failure:null,gate:()=>{},decode:v=>{},request:()=>{request}}},",gate.first().map(String::as_str).unwrap_or("true"),decode(plan,r.ty,&sources::selected(plan,fetch.pointer,"v"),extended.then(|| plan.str(r.name)))?));
        let key = format!("resource {id}");
        if !census.drops(&key) {
            census.record(key, "script");
        }
    }
    let guarded = guarded(plan, None);
    js.push_str(if guarded {
        "];const k='';const view=()=>"
    } else {
        "];const k='';function render(){patch(r,"
    });
    js.push_str(&children(plan, None, None, census)?);
    js.push_str(if guarded { ";" } else { ")} " });
    let template = crate::head::simple_patch(plan, RUNTIME, census)?;
    let mut runtime = each_runtime(plan, &template, false)?;
    if extended {
        runtime = runtime
            .replace(
                "catch{kind='Shape'}",
                "catch(error){kind='Shape';reply.message=error.message}",
            )
            .replace(
                "reply.message||'',",
                "reply.message?resources[entry.resource].source+': '+reply.message:'',",
            );
    }
    if guarded {
        let values = (0..slots(plan).len())
            .map(|i| format!("s{i}"))
            .collect::<Vec<_>>()
            .join(",");
        js.push_str(&format!(
            "const read=()=>[{values}],restore=v=>{{[{values}]=v}};"
        ));
        js.push_str(include_str!("finite.js"));
        js.push_str(include_str!("resource-turn.js"));
        runtime = runtime.replace("entry.status='Consumed';resource.pending=false;", "entry.status='Consumed';const result=turn(()=>{resource.pending=false;")
            .replace("if(!kind)resource.value=value;gates();render();return 'Accepted';", "if(!kind)resource.value=value;});if(result==='CommitRefused')turn(()=>{resource.pending=false;resource.failed=true;resource.failure=['error',turn.error.message,''];});return 'Accepted';")
            .replace("if(resource.enabled)ask(index,before[index]===false);else cancel(resource);", "effects.push(()=>{if(resource.enabled)ask(index,before[index]===false);else cancel(resource);});")
            .replace("gates();render();", "turn(()=>{});");
        if census.development {
            runtime = runtime.replace("r.exact={", "r.exact={get verdict(){return verdict},");
        }
    }
    let runtime = crate::number_rows::wire(plan, runtime, false)?;
    let runtime = crate::active::events::wire(plan, &runtime, "node.onclick=row.press||null;")?;
    let runtime = runtime.as_str();
    if plan
        .nodes
        .iter()
        .any(|n| !n.handlers.is_empty() && crate::admission::repeated(plan, n.parent, n.arm))
    {
        js.push_str(&runtime.replace(
            "node.onclick=row.press||null;",
            "node._press=row.press;node._door=e=>r.contains(node)?(node._press(e),'Accepted'):'Dropped';node.onclick=row.press?node._door:null;",
        ));
    } else {
        js.push_str(runtime);
    }
    js.push_str("})();</script>");
    census.handler_count(plan, census.emitted_handlers)?;
    js.insert_str(
        maximum_start,
        &crate::list_maximum::runtime(plan, false, crate::list_maximum::Carrier::Resource),
    );
    page.activation = crate::expr::script(plan, js, false, false, census)?;
    Ok(())
}

fn heading_tag(plan: &Plan, node: &exact_plan::NodesRow, scope: &Scope) -> Checked<Option<String>> {
    let mut props = exact_kernel::PropList::default();
    for id in node.bindings.iter() {
        let b = plan.binding(id);
        if b.kind != BindingKind::Prop
            || ![
                PropId::AccessibilityRole as u16,
                PropId::AccessibilityHeadingLevel as u16,
            ]
            .contains(&b.id)
        {
            continue;
        }
        let value = match crate::lowering::lower(plan, b.expr).map(|body| body.value) {
            Ok(crate::lowering::Expr::Number(n)) => exact_plan::Value::Number(n),
            Ok(crate::lowering::Expr::Text(s)) => exact_plan::Value::str(&s),
            _ if b.id == PropId::AccessibilityRole as u16 => {
                let mut scope = scope.clone();
                scope.finite_items = true;
                crate::expr::finite(plan, b.expr, &scope, &mut |role| match role.as_str() {
                    Some(role) if role != "heading" => Ok(String::new()),
                    _ => Err("A heading role needs constant heading metadata".into()),
                })?;
                continue;
            }
            _ => return Err("Heading levels need constant numbers".into()),
        };
        let (id, value) =
            exact_runner::bridge::prop_value(b.id, &value).map_err(|e| format!("{e:?}"))?;
        props.set(id, value);
    }
    crate::projection::heading_tag(&props)
}

#[cfg(test)]
mod sources_tests {
    use crate as exact_static_web;
    include!("../tests/sources.rs");
}

#[cfg(test)]
mod requests_tests {
    use crate as exact_static_web;
    include!("../tests/sources-requests.rs");
}

#[cfg(test)]
mod status_tests {
    use crate as exact_static_web;
    include!("../tests/sources-status.rs");
}

#[cfg(test)]
mod item_tests {
    use crate as exact_static_web;
    include!("../tests/source_state.rs");
}
