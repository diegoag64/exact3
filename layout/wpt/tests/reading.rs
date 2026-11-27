//! The converter's reading of a document, written back out as HTML.
//!
//! The same elements, attributes, text and scripts stand in the same places, so
//! the checker selects and visits the same nodes at the same moment. Each
//! element's `style` attribute holds the computed style the converter handed
//! the engine, and no author sheet remains: a sheet keeps only its import of
//! the pinned Ahem face, and a stylesheet link other than that face loses its
//! `href`. The browser replays this beside the original, and a file whose
//! checked boxes differ between the two is refused.

use crate::{
    css,
    document::{Child, Document, AHEM},
};
use std::fmt::Write;

const VOID: [&str; 3] = ["br", "link", "meta"];

/// The URL path the reading of `path` is served at, beside the original so
/// that relative references resolve the same.
pub fn path(path: &str) -> String {
    format!("{path}.exact-reading.html")
}

fn escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
    out
}

pub fn html(doc: &Document<'_>, styles: &[String]) -> String {
    let mut out = String::from("<!DOCTYPE html>");
    element(doc, styles, 0, &mut out);
    out
}

fn text_of(doc: &Document<'_>, index: usize) -> String {
    doc.elements[index]
        .children
        .iter()
        .filter_map(|child| match child {
            Child::Text(text) => Some(text.as_str()),
            Child::Element(_) => None,
        })
        .collect()
}

fn element(doc: &Document<'_>, styles: &[String], index: usize, out: &mut String) {
    let node = &doc.elements[index];
    let name = node.name.as_str();
    let stylesheet_link = name == "link"
        && node.attrs.get("rel").is_some_and(|rel| {
            rel.trim_matches(css::space)
                .eq_ignore_ascii_case("stylesheet")
        });
    write!(out, "<{name}").unwrap();
    for (attribute, value) in &node.attrs {
        if attribute == "style" || (stylesheet_link && attribute == "href" && value != AHEM) {
            continue;
        }
        write!(out, " {attribute}=\"{}\"", escape(value, true)).unwrap();
    }
    write!(out, " style=\"{}\">", escape(&styles[index], true)).unwrap();
    if VOID.contains(&name) {
        return;
    }
    match name {
        "style" => {
            // The converter's admission refuses every other import.
            if css::sheet(&text_of(doc, index)).is_ok_and(|(ahem, _)| ahem) {
                write!(out, "@import url({AHEM});").unwrap();
            }
        }
        "script" => out.push_str(&text_of(doc, index)),
        _ => {
            if name == "pre"
                && matches!(node.children.first(), Some(Child::Text(text)) if text.starts_with('\n'))
            {
                // The parser drops one newline directly after the start tag.
                out.push('\n');
            }
            for child in &node.children {
                match child {
                    Child::Element(child) => element(doc, styles, *child, out),
                    Child::Text(text) => out.push_str(&escape(text, false)),
                }
            }
        }
    }
    write!(out, "</{name}>").unwrap();
}
