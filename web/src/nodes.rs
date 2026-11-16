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
        Head => NotYet("document metadata needs a head-output seam"),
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
    if kind == NodeType::Control {
        return match props.str(PropId::Type) {
            Some("button") => Ok(("button", HTML)),
            Some("progress") => Ok(("progress", HTML)),
            _ => Err("control projection needs button or progress; other controls need their native element cases".into()),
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
pub(crate) fn runtime(plan: &exact_plan::Plan, html: &mut String) -> Result<(), String> {
    let svg = plan.nodes.iter().any(|n| {
        NodeType::from_wire(n.node_type)
            .is_some_and(|kind| matches!(disposition(kind), Disposition::Element(_, SVG)))
    });
    if svg {
        let from = "document.createElement(row.tag)";
        if !html.contains(from) {
            return Err("SVG live projection needs the DOM creation seam".into());
        }
        *html = html.replace(
            from,
            "row.ns?document.createElementNS(row.ns,row.tag):document.createElement(row.tag)",
        );
    }
    let presence = plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && PropId::from_wire(b.id).is_some_and(|p| super::props::is_presence(p))
            && !exact_runner::vm::instructions(plan.code(b.expr)).all(|i| {
                i.is_ok_and(|i| {
                    matches!(i.op, exact_plan::Opcode::Bool | exact_plan::Opcode::Return)
                })
            })
    });
    if presence {
        let from = "if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);";
        if !html.contains(from) {
            return Err("boolean projection needs the DOM attribute seam".into());
        }
        *html = html.replace(from, "if(value===null)node.removeAttribute(name);else if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);");
    }
    Ok(())
}

/// Element selection is fixed at build. An authored link still selects an
/// anchor when its destination is live; type and semantic tag must be literal.
pub(crate) fn plan_element(
    plan: &exact_plan::Plan,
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
        if matches!(id, PropId::Type | PropId::SemanticTag) {
            let value = match crate::lowering::lower(plan, b.expr)?.value {
                crate::lowering::Expr::Text(value) => value,
                _ => return Err(format!("element selection needs constant {}", id.name())),
            };
            props.set(id, value.into());
        }
    }
    let kind = NodeType::from_wire(node.node_type).ok_or("unknown node kind")?;
    let (tag, ns) = element(kind, &props)?;
    Ok((tag.into(), if ns == SVG { SVG } else { HTML }))
}
