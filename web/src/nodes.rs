//! Every generated kind has a web disposition. The element's namespace is
//! data in both the static markup and the live row (LLP 1172.011 E3).
use exact_kernel::{NodeType, PropId, PropList};

pub(crate) const SVG: &str = "http://www.w3.org/2000/svg";
pub(crate) const HTML: &str = "http://www.w3.org/1999/xhtml";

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

pub(crate) fn element(kind: NodeType, props: &PropList) -> Result<(&str, &str), String> {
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
        return match props.str(PropId::Type) {
            Some("button") => Ok(("button", HTML)),
            Some("progress") => Ok(("progress", HTML)),
            _ => Err(format!(
                "control projection of {} needs its native element case; the web projects button and progress",
                exact_kernel::ControlKind::of(kind, props).map_or(String::new(), |c| format!("{c:?}"))
            )),
        };
    }
    if kind == NodeType::Pressable && props.str(PropId::Href).is_some() {
        return Ok(("a", HTML));
    }
    if let Some(semantic) = props.str(PropId::SemanticTag) {
        if ns != HTML
            || !matches!(
                semantic,
                "a" | "main"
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

/// Specialise only pages that use a new DOM operation. The existing live row
/// writers share this seam; unused operations add no shipped bytes (P9).
pub(crate) fn runtime(
    plan: &crate::plan::Plan,
    html: &mut String,
    development: bool,
) -> Result<(), String> {
    let image_values = plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == PropId::ImageSource as u16
            && !crate::expr::lower(plan, b.expr, &Default::default())
                .is_ok_and(|v| serde_json::from_str::<String>(&v).is_ok())
    });
    if plan.nodes.iter().enumerate().any(|(i, n)| {
        n.node_type == NodeType::TextInput as u8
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
        hook(html,"else patch(node,row.children);","else if(row.attrs['data-symbol']){if(node.innerHTML!==row.attrs['data-symbol'])node.innerHTML=row.attrs['data-symbol'];}else patch(node,row.children);","symbol contents")?;
    }
    let svg = html.contains("'data-symbol':")
        || plan.nodes.iter().any(|n| {
            NodeType::from_wire(n.node_type)
                .is_some_and(|kind| matches!(disposition(kind), Disposition::Element(_, SVG)))
        });
    if svg {
        let from = "document.createElement(row.tag)";
        if html.matches(from).count() != 1 {
            return Err("SVG live projection needs the DOM creation seam".into());
        }
        *html = html.replace(
            from,
            "row.ns?document.createElementNS(row.ns,row.tag):document.createElement(row.tag)",
        );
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
        if html.matches(from).count() != 1 {
            return Err("boolean projection needs the DOM attribute seam".into());
        }
        *html = html.replace(from, "if(value===null)node.removeAttribute(name);else if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);");
    }
    Ok(())
}

/// Element selection is fixed at build. An authored link still selects an
/// anchor when its destination is live; type and semantic tag must be literal.
pub(crate) fn plan_element(
    plan: &crate::plan::Plan,
    node: &exact_plan::NodesRow,
) -> Result<(String, &'static str), String> {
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
    if text.matches(from).count() != 1 {
        return Err(format!(
            "{name} needs exactly one hook; restore its runtime anchor"
        ));
    }
    *text = text.replacen(from, to, 1);
    Ok(())
}
