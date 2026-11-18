//! Every generated kind has a web disposition. The element's namespace is
//! data in both the static markup and the live row (LLP 1172.011 E3).
use exact_kernel::{NodeType, PropId, PropList};
use exact_plan::{EventKind, NodesRow};

pub(crate) const SVG: &str = "http://www.w3.org/2000/svg";
pub(crate) const HTML: &str = "http://www.w3.org/1999/xhtml";
pub(crate) const TIME_REFUSAL: &str = "live time formatting needs locale, zone and scheduled updates; use text with formatted content";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    Element(&'static str, &'static str),
    Behaviour(&'static str),
    NotYet(&'static str),
}

pub(crate) fn default_css(kind: NodeType, explicit_overflow: bool) -> &'static str {
    match (kind, explicit_overflow) {
        (NodeType::List | NodeType::ScrollView, false) => "overflow-y:auto;",
        _ => "",
    }
}

pub(crate) const fn disposition(kind: NodeType) -> Disposition {
    use Disposition::*;
    use NodeType::*;
    match kind {
        View | Text | ScrollView | List => Element("div", HTML),
        Image => Element("img", HTML),
        TextInput => Element("input", HTML),
        Pressable | Control => Element("button", HTML),
        Svg | SvgViewport => Element("svg", SVG),
        SvgGroup => Element("g", SVG),
        SvgPath => Element("path", SVG),
        SvgPolyline => Element("polyline", SVG),
        SvgPolygon => Element("polygon", SVG),
        SvgCircle => Element("circle", SVG),
        SvgLine => Element("line", SVG),
        SvgRect => Element("rect", SVG),
        SvgEllipse => Element("ellipse", SVG),
        SvgDefs => Element("defs", SVG),
        SvgLinearGradient => Element("linearGradient", SVG),
        SvgRadialGradient => Element("radialGradient", SVG),
        SvgStop => Element("stop", SVG),
        SvgUse => Element("use", SVG),
        SvgSymbol => Element("symbol", SVG),
        SvgClipPath => Element("clipPath", SVG),
        SvgText => Element("text", SVG),
        SvgTSpan => Element("tspan", SVG),
        SvgMarker => Element("marker", SVG),
        SvgMask => Element("mask", SVG),
        SvgPattern => Element("pattern", SVG),
        SvgForeignObject => Element("foreignObject", SVG),
        SvgFilter => Element("filter", SVG),
        SvgFe => NotYet("filter primitives need their fe tag and lighting child cases"),
        Head => Element("template", HTML),
        NativeView => Behaviour("a native module needs its own web implementation"),
        Canvas => Behaviour("a drawing surface needs its renderer and lifecycle"),
        WebView => NotYet("an embedded document needs its navigation and message policy"),
        Video => NotYet("media needs its playback and completion policy"),
    }
}

pub(crate) fn is_void(tag: &str) -> bool {
    matches!(tag, "input" | "img" | "hr")
}

pub(crate) fn keep_style(tag: &str, id: u16, written: bool) -> bool {
    match (tag, written) {
        (_, true) => true,
        ("option", false) => id != exact_kernel::StyleId::Display as u16,
        ("hr", false) => false,
        _ => true,
    }
}

/// Native control selection is a row, shared by cold and live projection.
pub(crate) const fn control_row(kind: exact_kernel::ControlKind) -> Disposition {
    use exact_kernel::ControlKind::*;
    use Disposition::*;
    match kind {
        Button => Element("button", HTML),
        Progress | ProgressBar => Element("progress", HTML),
        Select => Element("select", HTML),
        Checkbox | Switch => Element("input", HTML),
        Range => Element("input", HTML),
        Radio => Behaviour("radio needs controlled group selection; use a select"),
        File => Behaviour("file needs picker and file-record delivery; use a file-capable host"),
        Date | Time | DateTimeLocal => Behaviour(
            "calendar inputs need their value and accessibility projection; use a text input",
        ),
    }
}

pub(crate) fn element(kind: NodeType, props: &PropList) -> Result<(&str, &str), String> {
    super::props::editor_scope(kind == NodeType::Control, props.contains(PropId::Editable))?;
    let Disposition::Element(tag, ns) = disposition(kind) else {
        let why = match disposition(kind) {
            Disposition::Behaviour(why) | Disposition::NotYet(why) => why,
            Disposition::Element(..) => unreachable!(),
        };
        return Err(format!("{kind:?} projection: {why}"));
    };
    if kind == NodeType::Image
        && props
            .str(PropId::ImageSource)
            .is_some_and(|s| s.starts_with("symbol:"))
    {
        super::props::symbol(props.str(PropId::ImageSource).unwrap())?;
        return Ok(("svg", SVG));
    }
    if kind == NodeType::Control {
        let control = exact_kernel::ControlKind::of(kind, props).expect("a control has its kind");
        return match control_row(control) {
            Disposition::Element(tag, ns) => Ok((tag, ns)),
            Disposition::Behaviour(why) | Disposition::NotYet(why) => {
                Err(format!("control {control:?} projection: {why}"))
            }
        };
    }
    if kind == NodeType::Pressable && props.str(PropId::Href).is_some() {
        return Ok(("a", HTML));
    }
    if let Some(semantic) = props.str(PropId::SemanticTag) {
        if semantic == "time" {
            return Err(TIME_REFUSAL.into());
        }
        if ns != HTML
            || !matches!(
                semantic,
                "a" | "option"
                    | "hr"
                    | "main"
                    | "section"
                    | "article"
                    | "aside"
                    | "nav"
                    | "header"
                    | "footer"
                    | "dialog"
                    | "progress"
                    | "ul"
                    | "ol"
                    | "li"
                    | "span"
                    | "table"
                    | "caption"
                    | "form"
                    | "thead"
                    | "tbody"
                    | "tfoot"
                    | "tr"
                    | "th"
                    | "td"
            )
        {
            return Err(format!("semantic element {semantic} needs its web cases"));
        }
        return Ok((semantic, ns));
    }
    Ok((tag, ns))
}

fn changing_inputs(plan: &crate::plan::Plan, codes: Vec<exact_plan::Code>) -> bool {
    crate::active::walk(plan, codes).iter().any(|op| {
        op.op == exact_plan::Opcode::LoadResource
            || op.op == exact_plan::Opcode::LoadSlot
                && (plan.router == Some(exact_plan::SlotsId(op.args[0] as u32))
                    || plan.actions.iter().any(|a| {
                        crate::active::access(plan, a.body, exact_plan::Opcode::StoreSlot)
                            .contains(&(op.args[0] as u32))
                    }))
    })
}
fn changing_control_membership(
    plan: &crate::plan::Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
) -> bool {
    match (parent, arm) {
        (Some(id), _) => {
            let n = plan.node(id);
            changing_control_membership(plan, n.parent, n.arm)
        }
        (_, Some(id)) => {
            let r = plan.region(plan.arm(id).region);
            changing_inputs(plan, vec![r.subject, r.key])
                || changing_control_membership(plan, r.parent, r.arm)
        }
        _ => false,
    }
}

pub(crate) fn needs_control(
    plan: &crate::plan::Plan,
    site: usize,
    node: &exact_plan::NodesRow,
) -> bool {
    let Ok((tag, _)) = plan_element(plan, node) else {
        return false;
    };
    if tag != "select" && !(tag == "input" && node.node_type == NodeType::Control as u8) {
        return false;
    }
    if node.handlers.iter().any(|id| {
        matches!(
            plan.handler(id).event,
            exact_plan::EventKind::Input
                | exact_plan::EventKind::Change
                | exact_plan::EventKind::Press
        )
    }) || node.bindings.iter().any(|id| {
        let b = plan.binding(id);
        b.kind == exact_plan::BindingKind::Prop
            && matches!(
                PropId::from_wire(b.id),
                Some(PropId::Value | PropId::Checked)
            )
            && !exact_runner::vm::is_literal(plan, plan.code(b.expr))
    }) {
        return true;
    }
    tag == "select"
        && (changing_control_membership(plan, node.parent, node.arm)
            || changing_inputs(
                plan,
                crate::bindings::codes(plan, Some(exact_plan::NodesId(site as u32)), node.arm).0,
            ))
}

pub(crate) fn controlled(plan: &crate::plan::Plan) -> bool {
    plan.nodes
        .iter()
        .enumerate()
        .any(|(site, node)| needs_control(plan, site, &node))
}

fn reads_control(plan: &crate::plan::Plan, node: &NodesRow) -> bool {
    let reads = |id| matches!(plan.handler(id).event, EventKind::Input | EventKind::Change);
    node.handlers.iter().any(reads)
}

pub(crate) fn unread_control(plan: &crate::plan::Plan, site: usize, node: &NodesRow) -> bool {
    !reads_control(plan, node) && needs_control(plan, site, node)
}

const CONTROL_MOUNT: &str = "const r=document.currentScript.parentElement;";
const DIRTY_CONTROL_HOOKS: [(&str, &str); 2] = [
    (CONTROL_MOUNT, "unread controlled input observation"),
    ("patch(r,prepared);", "dirty controlled input publication"),
];

/// Specialise only pages that use a new DOM operation. The existing live row
/// writers share this seam; unused operations add no shipped bytes (P9).
/// The return value tells a cold publication whether it must retire the observer.
pub(crate) fn runtime(
    plan: &crate::plan::Plan,
    html: &mut String,
    development: bool,
) -> Result<bool, String> {
    let controls: Vec<_> = plan
        .nodes
        .iter()
        .enumerate()
        .filter(|(site, n)| needs_control(plan, *site, n))
        .collect();
    let observe_unread = controls.iter().any(|(_, n)| !reads_control(plan, n));
    if !controls.is_empty() {
        let uses = |kind| {
            controls.iter().any(|(site, _)| {
                super::props::literal(plan, *site, PropId::Type).as_deref() == Some(kind)
            })
        };
        let (checked, range) = (uses("checkbox"), uses("range"));
        let readers = controls.iter().any(|(_, n)| !n.handlers.is_empty());
        let text = plan
            .nodes
            .iter()
            .any(|n| n.node_type == NodeType::TextInput as u8);
        control_runtime(html, checked, readers, range, text)?;
        if observe_unread {
            let [(mount, observe), (patch, flush)] = DIRTY_CONTROL_HOOKS;
            hook(
                html,
                mount,
                &format!("{mount}{}", include_str!("control-dirty.js")),
                observe,
            )?;
            hook(html, patch, &format!("{patch}controlFlush();"), flush)?;
        }

        if uses("select") {
            hook(
                html,
                "node.model=String(value);",
                "node.model=String(value);if(row.tag==='select')continue;",
                "select value after options",
            )?;
            hook(html, "let node=old.get(row.key);", "let node=old.get(row.key);const select=parent.localName==='select'?parent:node?.parentElement?.localName==='select'?node.parentElement:null;if(select&&(!node||node._row?.attrs.value!==row.attrs.value||node._row?.text!==row.text||node._row?.attrs.disabled!==row.attrs.disabled||node!==cursor))select._choices=null;", "option value invalidation")?;
            let removal = if readers {
                "for(const node of old.values()){controlDrop(node);node.remove();}"
            } else {
                "for(const node of old.values())node.remove();"
            };
            let drop = if readers { "controlDrop(node);" } else { "" };
            hook(html, removal, &format!("for(const node of old.values()){{if(parent.localName==='select')parent._choices=null;{drop}node.remove();}}"), "option removal invalidation")?;
            hook(html, "function controlRepair(n){if(n._clickReading)return;", &format!("{}function controlRepair(n){{if(n._clickReading)return;if(n.localName==='select'){{if(n._control)controlSelect(n);return;}}", include_str!("select.js")), "selected identity helper")?;
        }
        hook(
            html,
            "addEventListener('pagehide',event=>{",
            &format!(
                "addEventListener('pagehide',event=>{{{}",
                include_str!("control-snapshot.js")
            ),
            "controlled document snapshot",
        )?;
        let numeric = plan.nodes.iter().enumerate().any(|(site, n)| {
            super::props::literal(plan, site, PropId::Type).as_deref() == Some("range")
                && reads_control(plan, &n)
        });
        if numeric {
            hook(
                html,
                "step:n.step",
                "step:n.step,min:n.min,max:n.max",
                "range observation bounds",
            )?;
            let anchor = "<script>(()=>{";
            hook(
                html,
                anchor,
                &format!("{anchor}{}", include_str!("range-number.js")),
                "range numeric input",
            )?;
        }
    }
    let image_values = plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == PropId::ImageSource as u16
            && !crate::expr::lower(plan, b.expr, &Default::default())
                .is_ok_and(|v| serde_json::from_str::<String>(&v).is_ok())
    });
    if plan.nodes.iter().enumerate().any(|(i, n)| {
        (n.node_type == NodeType::Control as u8
            && plan_element(plan, &n).is_ok_and(|(tag, _)| tag == "input"))
            || n.node_type == NodeType::TextInput as u8
                && super::props::literal(plan, i, PropId::Type).is_some_and(|t| {
                    !["text", "search", "url", "tel", "password"].contains(&t.as_str())
                })
    }) && (development
        || crate::resource::transactional(plan)
        || crate::routes::enabled(plan) && crate::routes::stateful(plan))
    {
        *html = crate::active::events::replace_once(
            html,
            "if(fresh&&row.tag==='input')node.setSelectionRange",
            "if(fresh&&row.tag==='input'&&node.selectionStart!==null)node.setSelectionRange",
        )?;
    }
    if image_values && html.contains("$image(") {
        let anchor = "<script>(()=>{";
        let helper = super::props::image_runtime();
        hook(
            html,
            anchor,
            &format!("{anchor}{helper}"),
            "image source activation",
        )?;
    }
    let scoped_ids = plan.nodes.iter().enumerate().any(|(site, n)| {
        crate::admission::repeated(plan, n.parent, n.arm)
            && n.bindings.iter().any(|b| {
                let b = plan.binding(b);
                b.kind == exact_plan::BindingKind::Prop
                    && (b.id == PropId::AlertPart as u16
                        || (b.id == PropId::Id as u16
                            && super::props::literal(plan, site, PropId::Id).is_some()))
            })
    });
    if scoped_ids {
        let anchor = include_str!("resource.js")
            .lines()
            .find(|s| s.starts_with("function each("))
            .unwrap();
        let mut helper = anchor.to_string();
        hook(
            &mut helper,
            "function each(",
            "const $ids=[];function each(",
            "instance id scope",
        )?;
        hook(
            &mut helper,
            "return emit(v,id+':'+ordinal);",
            "$ids.push(id+':'+ordinal);try{return emit(v,id+':'+ordinal);}finally{$ids.pop();}",
            "instance id key",
        )?;
        hook(html, anchor, &helper, "instance id rows")?;
    }
    if html.contains("'data-symbol':") {
        hook(
            html,
            "else patch(node,row.children);",
            "else if(row.attrs['data-symbol']){if(node.innerHTML!==row.attrs['data-symbol'])node.innerHTML=row.attrs['data-symbol'];}else patch(node,row.children);",
            "symbol contents",
        )?;
    }
    let svg = html.contains("'data-symbol':")
        || plan.nodes.iter().any(|n| {
            NodeType::from_wire(n.node_type)
                .is_some_and(|kind| matches!(disposition(kind), Disposition::Element(_, SVG)))
        });
    if svg {
        let from = "document.createElement(row.tag)";
        hook(
            html,
            from,
            "row.ns?document.createElementNS(row.ns,row.tag):document.createElement(row.tag)",
            "SVG live projection",
        )?;
    }
    let presence = plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && PropId::from_wire(b.id).is_some_and(super::props::is_presence)
            && !exact_runner::vm::instructions(plan.code(b.expr)).all(|i| {
                i.is_ok_and(|i| {
                    matches!(i.op, exact_plan::Opcode::Bool | exact_plan::Opcode::Return)
                })
            })
    });
    if presence {
        let from = "if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);";
        hook(html,from,"if(value===null)node.removeAttribute(name);else if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);","boolean projection")?;
    }
    Ok(observe_unread)
}

/// Element selection is fixed at build. An authored link still selects an
/// anchor when its destination is live; type and semantic tag must be literal.
pub(crate) fn plan_element(
    plan: &crate::plan::Plan,
    node: &exact_plan::NodesRow,
) -> Result<(String, &'static str), String> {
    super::props::editor_scope(
        node.node_type == NodeType::Control as u8,
        node.bindings.iter().any(|id| {
            let b = plan.binding(id);
            b.kind == exact_plan::BindingKind::Prop && b.id == PropId::Editable as u16
        }),
    )?;
    let mut props = PropList::new();
    for b in node
        .bindings
        .iter()
        .map(|b| plan.binding(b))
        .filter(|b| b.kind == exact_plan::BindingKind::Prop)
    {
        let id = PropId::from_wire(b.id).ok_or("unknown property")?;
        if id == PropId::Href {
            props.set(id, "".into());
        }
        if id == PropId::ImageSource {
            if let Ok(crate::lowering::Body {
                value: crate::lowering::Expr::Text(value),
                ..
            }) = crate::lowering::lower(plan, b.expr)
            {
                if value.starts_with("symbol:") {
                    props.set(id, value.into());
                }
            }
        }
        if matches!(id, PropId::Type | PropId::SemanticTag) {
            let value = match crate::lowering::lower(plan, b.expr)?.value {
                crate::lowering::Expr::Text(value) => value,
                _ => return Err(format!("element selection needs constant {}", id.name())),
            };
            props.set(id, value.into());
        }
    }
    let kind = NodeType::from_wire(node.node_type).ok_or("unknown node kind")?;
    if kind == NodeType::Image
        && props.str(PropId::ImageSource).is_none()
        && node.bindings.iter().any(|id| {
            let b = plan.binding(id);
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel::StyleId::TintColor as u16
        })
    {
        return Err(super::props::RASTER_TINT.into());
    }
    let (tag, ns) = element(kind, &props)?;
    Ok((tag.into(), if ns == SVG { SVG } else { HTML }))
}

fn hook(text: &mut String, from: &str, to: &str, name: &str) -> Result<(), String> {
    *text = crate::active::events::replace_once(text, from, to)
        .map_err(|_| format!("{name} needs exactly one hook; restore its runtime anchor"))?;
    Ok(())
}

// A select takes its value after its options exist. Repair also runs when a
// rejected or equal model write causes no binding or subtree to be visited.
fn control_runtime(
    html: &mut String,
    checked: bool,
    readers: bool,
    range: bool,
    text: bool,
) -> Result<(), String> {
    if checked {
        hook(html, "if(name==='value'){", "if(name==='checked'&&row.control){node.checkedModel=value!==null;if(!node._clickReading&&node.checked!==node.checkedModel)node.checked=node.checkedModel;}else if(name==='value'){", "controlled checked property")?;
    }
    hook(
        html,
        "if(!node.composing&&node.value!==node.model)",
        "if(!node.composing&&!node._eventComposing&&node.value!==node.model)",
        "control composition ownership",
    )?;
    if range {
        hook(html,"if(!node.composing&&!node._eventComposing&&node.value!==node.model)node.value=node.model;","if(!node.composing&&!node._eventComposing&&node.value!==node.model)node.value=node.model;if(node.type==='range')node._painted=node.value;","native range normalization")?;
    }
    if html.contains("repair(node);") || html.contains("&&repair(n)") {
        hook(html,"function repair(node){if(node.model!==undefined&&!node.composing&&!node._eventComposing&&node.value!==node.model)node.value=node.model;}","function repair(node){if(!node._control)controlRepair(node)}","cached control repair")?;
    }
    if html.contains("function input(node){") || html.contains("input(node);") {
        hook(
            html,
            "input(node);",
            if text {
                "if(row.control){if(row.press)node.oninput=e=>node._door(e);}else input(node);"
            } else {
                "if(row.control&&row.press)node.oninput=e=>node._door(e);"
            },
            "native input listener",
        )?;
    }
    if !text {
        let legacy = include_str!("mutation-dom.js")
            .split_once("function patch(")
            .unwrap()
            .0;
        if html.contains("function input(node){") {
            hook(html, legacy, "", "unused editor input")?;
        }
    }
    if html.contains(crate::active::events::INPUT_RUNTIME) {
        let input = if text {
            crate::active::events::replace_once(crate::active::events::INPUT_RUNTIME,"if(row.event[0]==='input'){","if(row.event[0]==='input'){if(n._control){n.addEventListener('input',run);return;}")?
        } else {
            "if(row.event[0]==='input'){n.addEventListener('input',run);return;}".into()
        };
        hook(
            html,
            crate::active::events::INPUT_RUNTIME,
            &input,
            "native event listener",
        )?;
    }
    hook(
        html,
        "if(row.tag==='input'",
        "if((row.tag==='input'||row.tag==='select')&&!row.event&&!row.events",
        "control input attachment",
    )?;
    hook(
        html,
        "if(row.tag!=='input')",
        "if(row.tag!=='input'&&row.tag!=='select'||row.event?.[0]==='click')",
        "control click attachment",
    )?;
    if readers {
        hook(
            html,
            "for(const node of old.values())node.remove();",
            "for(const node of old.values()){controlDrop(node);node.remove();}",
            "control observation retirement",
        )?;
    }
    if readers || text {
        hook(
            html,
            "node._press(e)",
            "controlRun(node,e,e=>node._press(e))",
            "control activation door",
        )?;
    }
    let children = if readers {
        "node._control=row.control;controlRepair(node);controlListen(node,row);node._press=row.press;"
    } else {
        "node._control=row.control;controlRepair(node);node._press=row.press;"
    };
    hook(html, "node._press=row.press;", children, "control children")?;
    let call = if html.contains("n._events[id](e)") {
        "n._events[id](e)"
    } else {
        "n._eventRun(e)"
    };
    if (readers || text) && html.contains("function attachEvent(") {
        hook(
            html,
            call,
            &format!("controlRun(n,e,e=>{call})"),
            "control event",
        )?;
    }
    let anchor = "<script>(()=>{";
    let checked = if checked {
        "if(n.checkedModel!==undefined&&n.checked!==n.checkedModel)n.checked=n.checkedModel;"
    } else {
        ""
    };
    let value = if range {
        "(n.type==='range'?(n._painted??n.model):n.model)"
    } else {
        "n.model"
    };
    let observation = if readers {
        include_str!("controls.js")
    } else if text {
        "function controlRun(n,e,run){try{return run(e)}finally{controlRepair(n)}}"
    } else {
        ""
    };
    hook(
        html,
        anchor,
        &format!(
            "{anchor}{observation}function controlRepair(n){{if(n._clickReading)return;{checked}if(n.model!==undefined&&!n.composing&&!n._eventComposing&&n.value!=={value})n.value={value};}}"
        ),
        "control repair",
    )?;
    Ok(())
}

pub(crate) fn extra_attributes(
    node: exact_kernel::NodeRef<'_>,
    kernel: &exact_kernel::Kernel,
) -> String {
    node.parent
        .and_then(|id| kernel.select_chosen(id))
        .filter(|c| c.view == node.id)
        .map_or(String::new(), |_| " selected".into())
}

#[test]
fn seeded_control_hooks_require_each_anchor_exactly_once() {
    let checkbox = include_str!("../tests/fixtures/native-checkbox.contract");
    for source in [
        checkbox.to_owned(),
        checkbox.replace("input=keep", "change=keep"),
        checkbox.replace("input=keep", "input=keep change=keep"),
        include_str!("../tests/fixtures/native-range.contract").to_owned(),
        include_str!("../tests/fixtures/native-select.contract").to_owned(),
    ] {
        let compiled = contract::compile(&source).unwrap();
        let plan = crate::plan::Plan::new(&compiled);
        let dom = crate::active::events::wire(
            &plan,
            include_str!("mutation-dom.js"),
            "if(row.tag!=='input')node.onclick=row.press?node._door:null;",
        )
        .unwrap();
        let dom = crate::bindings::dom(&dom).unwrap();
        let base = format!("<script>(()=>{{{}{dom}", include_str!("mutation.js"));
        runtime(&plan, &mut base.clone(), false).unwrap();
        let mut anchors=vec!["<script>(()=>{","if(!node.composing&&node.value!==node.model)","if(row.tag==='input'","if(row.tag!=='input')","node._press=row.press;","node._press(e)","for(const node of old.values())node.remove();","input(node);","addEventListener('pagehide',event=>{","function repair(node){if(node.model!==undefined&&!node.composing&&!node._eventComposing&&node.value!==node.model)node.value=node.model;}"];
        if source.contains("type=\"checkbox\"") {
            anchors.push("if(name==='value'){");
        }
        if !source.contains("select value") {
            anchors.push("if(fresh&&row.tag==='input')node.setSelectionRange");
        }
        for call in ["n._eventRun(e)", "n._events[id](e)"] {
            if base.contains(call) {
                anchors.push(call);
            }
        }
        for anchor in anchors {
            assert_eq!(base.matches(anchor).count(), 1, "{anchor}");
            for replacement in [String::new(), format!("{anchor}{anchor}")] {
                assert!(
                    runtime(&plan, &mut base.replacen(anchor, &replacement, 1), false).is_err(),
                    "{anchor}"
                );
            }
        }
    }
}

#[test]
fn seeded_dirty_control_hooks_require_each_anchor_once() {
    let checkbox = include_str!("../tests/fixtures/native-checkbox.contract");
    let compiled = contract::compile(&checkbox.replace("input=keep", "")).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let dom = crate::active::events::wire(
        &plan,
        include_str!("mutation-dom.js"),
        "if(row.tag!=='input')node.onclick=row.press?node._door:null;",
    )
    .unwrap();
    let dom = crate::bindings::dom(&dom).unwrap();
    let [(mount, _), _] = DIRTY_CONTROL_HOOKS;
    let base = format!("<script>(()=>{{{mount}{}{dom}", include_str!("mutation.js"));
    runtime(&plan, &mut base.clone(), false).unwrap();
    for (anchor, diagnostic) in DIRTY_CONTROL_HOOKS {
        for replacement in [String::new(), format!("{anchor}{anchor}")] {
            assert_eq!(
                runtime(&plan, &mut base.replacen(anchor, &replacement, 1), false).unwrap_err(),
                format!("{diagnostic} needs exactly one hook; restore its runtime anchor"),
            );
        }
    }
}
