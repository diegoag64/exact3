use crate::{
    diagnostic::{refusal, STATIC},
    provenance,
};
use exact_diag::{Diagnostic, Range};
use exact_kernel::{Kernel, NodeRef, NodeType, PropId, RowValue, StyleId};
use exact_runner::Runner;
use std::{collections::BTreeMap, path::Path};
const ELEMENTS: &[(NodeType, &str)] = &[
    (NodeType::TextInput, "input"),
    (NodeType::Control, "button"),
    (NodeType::Pressable, "a"),
    (NodeType::Pressable, "button"),
    (NodeType::View, "div"),
    (NodeType::Text, "div"),
];
pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub(crate) struct Page {
    pub html: String,
    pub elements: BTreeMap<String, Range>,
    active: crate::active::Active,
}

struct Context<'a> {
    map: &'a contract::SourceMap,
    app: &'a Path,
    routes: &'a [(String, String)],
    census: &'a mut crate::census::Census,
    live: bool,
}

pub(crate) fn project(
    runner: &Runner<()>,
    map: &contract::SourceMap,
    app: &Path,
    routes: &[(String, String)],
    census: &mut crate::census::Census,
    live: bool,
) -> Result<Page, Box<Diagnostic>> {
    if census.development && crate::routes::joined(runner.plan()) {
        census.sites = provenance::sites(runner.plan(), map, app).map_err(unsupported)?;
    }
    let mut page = Page {
        html: String::new(),
        elements: BTreeMap::new(),
        active: Default::default(),
    };
    let mut context = Context {
        map,
        app,
        routes,
        census,
        live,
    };
    for (index, root) in runner.kernel().roots().iter().enumerate() {
        let node = runner.kernel().node(*root).expect("A kernel root exists");
        emit(node, &index.to_string(), runner, &mut page, &mut context)?;
    }
    if live {
        crate::resource::script(runner.plan(), &mut page, context.census).map_err(unsupported)?;
    } else {
        page.html
            .push_str(&page.active.script(runner.plan(), context.census));
    }
    Ok(page)
}

fn emit(
    node: NodeRef<'_>,
    path: &str,
    runner: &Runner<()>,
    page: &mut Page,
    context: &mut Context<'_>,
) -> Result<(), Box<Diagnostic>> {
    let Context {
        map,
        app,
        routes,
        census,
        live,
    } = context;
    let site = runner
        .site_of(node.id)
        .ok_or_else(|| unsupported("A node lacks its plan site"))?
        .0;
    let range = provenance::range(map, site.0 as usize, app).map_err(unsupported)?;
    let requirement = if node.is_inline_run() {
        Some("inline run projection")
    } else if node.is_root && !crate::routes::joined(runner.plan())
        && matches!(
            node.style.get(StyleId::Height),
            RowValue::Dimension(exact_kernel::Dimension::Percent(_))
        )
    {
        Some("a percentage-height root containing block")
    } else {
        None
    };
    if let Some(requirement) = requirement {
        return Err(unsupported(format!("Node {} needs {requirement}", site.0))
            .range(range)
            .into());
    }
    let (_, tag) = ELEMENTS
        .iter()
        .find(|(kind, tag)| {
            *kind == node.node_type
                && (*kind != NodeType::Pressable || node.props.str(PropId::Href).is_some() == (*tag == "a"))
                && (*kind != NodeType::Control || node.props.str(PropId::Type) == Some("button"))
        })
        .ok_or_else(|| {
            unsupported(format!(
                "Node {} needs {:?} projection",
                site.0, node.node_type
            ))
            .range(range.clone())
        })?;
    let heading = heading_tag(&node.props).map_err(|e| unsupported(e).range(range.clone()))?;
    let tag = heading.as_deref().unwrap_or_else(|| if crate::routes::joined(runner.plan()) { node.props.str(PropId::SemanticTag).unwrap_or(tag) } else { tag });
    let pressable = node.node_type == NodeType::Pressable && tag == "button";
    let css = styles(&node, site.0, census).map(|css| if pressable { format!("{RESET}{css}") } else { css })
        .map_err(|e| unsupported(format!("Node {} needs {e}", site.0)).range(range.clone()))?;
    let mut attrs = if *live { format!(" data-k=\"n{}\"", site.0) } else { String::new() } + if pressable { " type=\"button\"" } else { "" };
    for (id, value) in node.props.iter() {
        let key = format!("property {}:{}", site.0, id.name());
        census.want(key.clone());
        if census.drops(&key) {
            continue;
        }
        match id {
            PropId::Value if node.node_type == NodeType::TextInput => attrs.push_str(&format!(
                " value=\"{}\"",
                escape(value.as_str().unwrap_or(""))
            )),
            PropId::AccessibilityRole
                if node.node_type == NodeType::TextInput && value.as_str() == Some("textbox") => {}
            PropId::Text if node.node_type == NodeType::Text => {}
            PropId::NavigationKey => {}
            PropId::SemanticTag if crate::routes::joined(runner.plan()) => {}
            PropId::NavigationBack if value.as_str() == Some("") => {}
            PropId::Href => {
                if tag != "a" {
                    return Err(unsupported("A link handler needs anchor projection")
                        .range(range.clone())
                        .into());
                }
                let raw = value.as_str().unwrap_or("");
                if raw.contains('#') {
                    return Err(unsupported("A link fragment needs navigation lowering")
                        .range(range.clone())
                        .into());
                }
                let href = exact_route::canonical(raw);
                if !runner.route_matches(&href) || !routes.iter().any(|(url, _)| *url == href) {
                    return Err(unsupported(format!("Unreachable link {href}"))
                        .range(range.clone())
                        .into());
                }
                attrs.push_str(&format!(" href=\"{}\"", escape(&href)));
            }
            PropId::AccessibilityRole
                if node.node_type == NodeType::Pressable && value.as_str() == Some(if pressable { "button" } else { "link" }) => {}
            PropId::Disabled if value.as_bool() == Some(true) => attrs.push_str(" disabled"),
            PropId::Disabled if value.as_bool() == Some(false) => {}
            PropId::Type if node.node_type == NodeType::Control => {
                attrs.push_str(" type=\"button\"")
            }
            PropId::AccessibilityRole
                if node.node_type == NodeType::Control && value.as_str() == Some("button") => {}
            PropId::AccessibilityRole | PropId::AccessibilityHeadingLevel if heading.is_some() => {}
            PropId::FontShorthand if heading.is_some() => {}
            PropId::TestId => attrs.push_str(&format!(
                " data-testid=\"{}\"",
                escape(value.as_str().unwrap_or(""))
            )),
            PropId::AccessibilityLabel => attrs.push_str(&format!(
                " aria-label=\"{}\"",
                escape(value.as_str().unwrap_or(""))
            )),
            _ => {
                return Err(
                    unsupported(format!("Node {} needs property {}", site.0, id.name()))
                        .range(range.clone())
                        .into(),
                )
            }
        }
        // Document identity and native anchor roles are supplied by the HTML element.
        for binding in runner.plan().node(site).bindings.iter() {
            let b = runner.plan().binding(binding);
            if b.kind == exact_plan::BindingKind::Prop
                && b.id == id as u16
                && !*live
                && !crate::active::reads_state(runner.plan(), b.expr)
            {
                census.record(format!("binding {}", binding.0), "markup");
            }
        }
        census.record(key, "markup");
    }
    if !*live
        && page
            .active
            .node(
                runner,
                site,
                tag == "a",
                node.props.str(PropId::Text) == Some(""),
                census,
            )
            .map_err(|e| unsupported(format!("Node {} needs {e}", site.0)).range(range.clone()))?
    {
        attrs.push_str(&format!(" data-x=\"{}\"", site.0));
    }
    page.elements.insert(path.into(), range);
    page.html.push_str(&format!("<{tag}{attrs}"));
    if !css.is_empty() {
        page.html.push_str(&format!(" style=\"{}\"", escape(&css)));
    }
    page.html.push('>');
    if tag == "input" {
        return Ok(());
    }
    if node.node_type == NodeType::Text {
        page.html
            .push_str(&escape(node.props.str(PropId::Text).unwrap_or("")));
    }
    for (index, child) in node.child_nodes().enumerate() {
        emit(child, &format!("{path}/{index}"), runner, page, context)?;
    }
    page.html.push_str(&format!("</{tag}>"));
    Ok(())
}

fn unsupported(message: impl Into<String>) -> Diagnostic {
    refusal(
        STATIC,
        message,
        "Remove the named feature, or add its static projection to the element table",
    )
}

/// A pressable is the platform's button without its look (LLP 1172.023.000 §1): these
/// declarations remove the user agent's button box and type, and keep its focus and keys.
pub(crate) const RESET: &str = "background:none;border:0;padding:0;font:inherit;color:inherit;";

// Units and names come from the kernel vocabulary; this table admits the thin static slice.
pub(crate) const STYLES: &[(StyleId, &str, &str)] = &[
    (StyleId::TextAlign, "text-align", ""),
    (StyleId::TextColor, "color", ""),
    (StyleId::PositionType, "position", ""),
    (StyleId::Top, "top", "px"),
    (StyleId::Right, "right", "px"),
    (StyleId::Bottom, "bottom", "px"),
    (StyleId::Left, "left", "px"),
    (StyleId::RowGap, "row-gap", "px"),
    (StyleId::ColumnGap, "column-gap", "px"),
    (StyleId::BoxSizing, "box-sizing", ""),
    (StyleId::Appearance, "appearance", ""),
    (StyleId::Display, "display", ""),
    (StyleId::FlexDirection, "flex-direction", ""),
    (StyleId::Width, "width", ""),
    (StyleId::Height, "height", ""),
    (StyleId::PaddingTop, "padding-top", "px"),
    (StyleId::PaddingRight, "padding-right", "px"),
    (StyleId::PaddingBottom, "padding-bottom", "px"),
    (StyleId::PaddingLeft, "padding-left", "px"),
    (StyleId::FontSize, "font-size", "px"),
    (StyleId::FontWeight, "font-weight", ""),
    (StyleId::LineHeight, "line-height", ""),
];

fn styles(
    node: &NodeRef<'_>,
    site: u32,
    census: &mut crate::census::Census,
) -> Result<String, String> {
    let mut css = String::new();
    for id in node.style.mask.union(node.style.written).iter() {
        let key = format!("style {site}:{}", id.name());
        census.want(key.clone());
        let (_, name, unit) = STYLES
            .iter()
            .find(|(row, ..)| *row == id)
            .ok_or_else(|| format!("style {} projection", id.name()))?;
        let value = style_value(node.style, id, unit)?;
        css.push_str(&format!("{name}:{value};"));
        census.record(key, "markup");
    }
    Ok(css)
}

pub(crate) fn style_value(
    style: &exact_kernel::StyleProps,
    id: StyleId,
    unit: &str,
) -> Result<String, String> {
    Ok(if !style.mask.has(id) {
        "unset".into()
    } else if let Some((relative, value)) = style.relative.get(id) {
        use exact_kernel::style::relative::Unit;
        match relative {
            Unit::Rem => format!("{value}rem"),
            Unit::Em => format!("{value}em"),
            Unit::Viewport(unit) => format!("{value}{}", unit.name()),
            Unit::TextStyle(_) => {
                let medium = exact_kernel::style::relative::MEDIUM;
                let rem = relative.px(value, medium, medium, 1., &Default::default()) / medium;
                format!("{rem}rem")
            }
            _ => return Err(format!("relative style {} projection", id.name())),
        }
    } else {
        match style.get(id) {
            RowValue::Enum(value) => value.into(),
            RowValue::Number(value) => format!("{value}{unit}"),
            RowValue::Dimension(value) => match value {
                exact_kernel::Dimension::Auto => "auto".into(),
                exact_kernel::Dimension::Points(value) => format!("{value}px"),
                exact_kernel::Dimension::Percent(value) => format!("{value}%"),
                _ => return Err(format!("dimension {} projection", id.name())),
            },
            RowValue::LineHeight(value) => value.css(),
            RowValue::ColorValue(value) => { let mut css=String::new();exact_kernel::gradient::color_css(&mut css,value);css },
            _ => return Err(format!("style {} value projection", id.name())),
        }
    })
}

pub(crate) fn boot(plan: exact_plan::Plan, route: &str) -> Result<Runner<()>, Box<Diagnostic>> {
    Runner::boot(
        plan,
        (),
        Kernel::with_monospace(),
        Default::default(),
        route,
    )
    .map_err(|e| unsupported(format!("Static settlement failed: {e:?}")).into())
}

pub(crate) fn heading_tag(props:&exact_kernel::PropList)->Result<Option<String>,String>{
    let level=props.heading();
    if level.is_some_and(|n|!(1..=6).contains(&n)){return Err("Heading level must be 1 to 6".into());}
    Ok(level.map(|n|format!("h{n}")))
}
