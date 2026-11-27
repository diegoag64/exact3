//! The cluster key: a reduced tree with every declaration's value and the
//! element and host inputs that distinguish it, then the first difference's
//! box, field and delta. Replay recomputes it for every representative.
use crate::{
    document::{Element, Node},
    geometry::Difference,
    property::{Css, Kind},
};
use std::fmt::Write;

fn shape(node: &Node, output: &mut String) {
    output.push_str(&node.display().css());
    if node.element != Element::Div {
        write!(output, "<{}>", node.element.tag()).unwrap();
    }
    if let Some([width, height]) = node.element.pixels() {
        write!(output, "@natural={width}x{height}").unwrap();
    }
    if !node.text.is_empty() {
        output.push_str("+text");
    }
    output.push('[');
    let declarations: Vec<_> = node
        .properties
        .iter()
        .filter(|p| p.kind() != Kind::Display)
        .map(|p| {
            let (name, value) = p.declaration();
            format!("{name}:{value}")
        })
        .collect();
    output.push_str(&declarations.join(";"));
    output.push(']');
    if !node.children.is_empty() {
        output.push('(');
        for (i, child) in node.children.iter().enumerate() {
            if i != 0 {
                output.push(',');
            }
            shape(child, output);
        }
        output.push(')');
    }
}

pub fn key(document: &Node, d: Difference) -> String {
    let mut key = String::new();
    shape(document, &mut key);
    match (d.expected, d.actual) {
        (Some(expected), Some(actual)) if d.edge != "box" && d.edge != "fragments" => {
            let delta = i64::from(actual) - i64::from(expected);
            write!(key, "/{}:{}{delta:+}", d.node, d.edge)
        }
        _ => write!(key, "/{}:{}", d.node, d.edge),
    }
    .unwrap();
    key
}
