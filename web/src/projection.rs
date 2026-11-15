use std::{collections::BTreeMap, path::Path};

use exact_diag::{Diagnostic, Range};
use exact_kernel::{Kernel, NodeRef, NodeType, PropId, RowValue, StyleId};
use exact_runner::Runner;

use crate::{
    diagnostic::{refusal, STATIC},
    provenance,
};

struct Element {
    kind: NodeType,
    tag: &'static str,
    content: fn(&NodeRef<'_>) -> String,
}

const ELEMENTS: &[Element] = &[
    Element {
        kind: NodeType::TextInput,
        tag: "input",
        content: |_| String::new(),
    },
    Element {
        kind: NodeType::Control,
        tag: "button",
        content: |_| String::new(),
    },
    Element {
        kind: NodeType::Pressable,
        tag: "a",
        content: |_| String::new(),
    },
    Element {
        kind: NodeType::View,
        tag: "div",
        content: |_| String::new(),
    },
    Element {
        kind: NodeType::Text,
        tag: "div",
        content: |n| escape(n.props.str(PropId::Text).unwrap_or("")),
    },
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
}

pub(crate) fn project(
    runner: &Runner<()>,
    map: &contract::SourceMap,
    app: &Path,
    routes: &[(String, String)],
    census: &mut crate::census::Census,
) -> Result<Page, Box<Diagnostic>> {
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
    };
    for (index, root) in runner.kernel().roots().iter().enumerate() {
        let node = runner.kernel().node(*root).expect("A kernel root exists");
        emit(node, &index.to_string(), runner, &mut page, &mut context)?;
    }
    page.html
        .push_str(&page.active.script(runner.plan(), context.census));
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
    } = context;
    let site = runner
        .site_of(node.id)
        .ok_or_else(|| unsupported("A node lacks its plan site"))?
        .0;
    let range = provenance::range(map, site.0 as usize, app).map_err(unsupported)?;
    let requirement = if node.is_inline_run() {
        Some("inline run projection")
    } else if node.is_root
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
    let element = ELEMENTS
        .iter()
        .find(|e| {
            e.kind == node.node_type
                && (e.kind != NodeType::Pressable || node.props.str(PropId::Href).is_some())
                && (e.kind != NodeType::Control || node.props.str(PropId::Type) == Some("button"))
        })
        .ok_or_else(|| {
            unsupported(format!(
                "Node {} needs {:?} projection",
                site.0, node.node_type
            ))
            .range(range.clone())
        })?;
    let css = styles(&node, site.0, census)
        .map_err(|e| unsupported(format!("Node {} needs {e}", site.0)).range(range.clone()))?;
    let mut attrs = String::new();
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
            PropId::NavigationBack if value.as_str() == Some("") => {}
            PropId::Href => {
                if element.tag != "a" {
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
                if node.node_type == NodeType::Pressable && value.as_str() == Some("link") => {}
            PropId::Type if node.node_type == NodeType::Control => {
                attrs.push_str(" type=\"button\"")
            }
            PropId::AccessibilityRole
                if node.node_type == NodeType::Control && value.as_str() == Some("button") => {}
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
                && !crate::active::reads_state(runner.plan(), b.expr)
            {
                census.record(format!("binding {}", binding.0), "markup");
            }
        }
        census.record(key, "markup");
    }
    if page
        .active
        .node(
            runner,
            site,
            element.tag == "a",
            node.props.str(PropId::Text) == Some(""),
            census,
        )
        .map_err(|e| unsupported(format!("Node {} needs {e}", site.0)).range(range.clone()))?
    {
        attrs.push_str(&format!(" data-x=\"{}\"", site.0));
    }
    page.elements.insert(path.into(), range);
    page.html.push_str(&format!("<{}{attrs}", element.tag));
    if !css.is_empty() {
        page.html.push_str(&format!(" style=\"{}\"", escape(&css)));
    }
    page.html.push('>');
    if element.tag == "input" {
        return Ok(());
    }
    page.html.push_str(&(element.content)(&node));
    for (index, child) in node.child_nodes().enumerate() {
        emit(child, &format!("{path}/{index}"), runner, page, context)?;
    }
    page.html.push_str(&format!("</{}>", element.tag));
    Ok(())
}

fn unsupported(message: impl Into<String>) -> Diagnostic {
    refusal(
        STATIC,
        message,
        "Remove the named feature, or add its static projection to the element table",
    )
}

// Units and names come from the kernel vocabulary; this table admits the thin static slice.
const STYLES: &[(StyleId, &str, &str)] = &[
    (StyleId::PositionType, "position", ""),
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
        let value = if !node.style.mask.has(id) {
            "unset".into()
        } else if let Some((relative, value)) = node.style.relative.get(id) {
            use exact_kernel::style::relative::Unit;
            match relative {
                Unit::Rem => format!("{value}rem"),
                Unit::Em => format!("{value}em"),
                Unit::Viewport(unit) => format!("{value}{}", unit.name()),
                _ => return Err(format!("relative style {} projection", id.name())),
            }
        } else {
            match node.style.get(id) {
                RowValue::Enum(value) => value.into(),
                RowValue::Number(value) => format!("{value}{unit}"),
                RowValue::Dimension(value) => match value {
                    exact_kernel::Dimension::Auto => "auto".into(),
                    exact_kernel::Dimension::Points(value) => format!("{value}px"),
                    exact_kernel::Dimension::Percent(value) => format!("{value}%"),
                    _ => return Err(format!("dimension {} projection", id.name())),
                },
                RowValue::LineHeight(value) => value.css(),
                _ => return Err(format!("style {} value projection", id.name())),
            }
        };
        css.push_str(&format!("{name}:{value};"));
        census.record(key, "markup");
    }
    Ok(css)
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
