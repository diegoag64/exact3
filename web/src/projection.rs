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
        kind: NodeType::Control,
        tag: "button",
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

pub(crate) fn project(
    runner: &Runner<()>,
    map: &contract::SourceMap,
    app: &Path,
) -> Result<Page, Box<Diagnostic>> {
    let mut page = Page {
        html: String::new(),
        elements: BTreeMap::new(),
        active: Default::default(),
    };
    for (index, root) in runner.kernel().roots().iter().enumerate() {
        let node = runner.kernel().node(*root).expect("A kernel root exists");
        emit(node, &index.to_string(), runner, map, app, &mut page)?;
    }
    page.html.push_str(&page.active.script());
    Ok(page)
}

fn emit(
    node: NodeRef<'_>,
    path: &str,
    runner: &Runner<()>,
    map: &contract::SourceMap,
    app: &Path,
    page: &mut Page,
) -> Result<(), Box<Diagnostic>> {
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
                && (e.kind != NodeType::Control || node.props.str(PropId::Type) == Some("button"))
        })
        .ok_or_else(|| {
            unsupported(format!(
                "Node {} needs {:?} projection",
                site.0, node.node_type
            ))
            .range(range.clone())
        })?;
    let css = styles(&node)
        .map_err(|e| unsupported(format!("Node {} needs {e}", site.0)).range(range.clone()))?;
    let mut attrs = String::new();
    for (id, value) in node.props.iter() {
        match id {
            PropId::Text => {}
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
    }
    if page
        .active
        .node(runner, site)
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
    page.html.push_str(&(element.content)(&node));
    for (index, child) in node.child_nodes().enumerate() {
        emit(child, &format!("{path}/{index}"), runner, map, app, page)?;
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

fn styles(node: &NodeRef<'_>) -> Result<String, String> {
    let mut css = String::new();
    for id in node.style.mask.union(node.style.written).iter() {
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
