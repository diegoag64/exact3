//! Structural shapes and effective text for controls, including unwritten defaults.
use crate::edit::trees;
use crate::near::Near;
use crate::parse::{Value, V};
use crate::resident::{opt, q};
use crate::{Desc, Seeds};
use exact_game_core::authoring::{Form, Member, Node};
use exact_game_core::data::{DecodeError, Reader};

pub(crate) fn default_text(desc: &Desc, m: &Member) -> Option<String> {
    m.defaulted
        .then(|| render(desc, m.node, &m.unit, &mut Reader::new(&m.default)).ok())
        .flatten()
}

fn render(desc: &Desc, node: u32, unit: &str, r: &mut Reader) -> Result<String, DecodeError> {
    let value = match desc.node(node) {
        Node::Hint { .. } => unreachable!("node unwraps hints"),
        Node::Leaf(_) => {
            let mut text = String::new();
            crate::shape(desc, node).render(r, &mut text)?;
            if unit == "ticks" {
                text.push('t');
            }
            text
        }
        Node::Str(_) => {
            let mut s = String::from("\"");
            for c in r.str()?.chars() {
                match c {
                    '"' | '\\' => {
                        s.push('\\');
                        s.push(c);
                    }
                    c if c.is_control() => s.push_str(&format!("\\u{{{:x}}}", c as u32)),
                    c => s.push(c),
                }
            }
            s + "\""
        }
        Node::Option(item) => {
            if r.bool()? {
                format!("some({})", render(desc, *item, unit, r)?)
            } else {
                "none".into()
            }
        }
        Node::Seq { item, .. } | Node::Array { item, .. } => {
            let n = match desc.node(node) {
                Node::Array { n, .. } => *n,
                _ => r.u32()?,
            };
            if unit == "srgb8" {
                format!(
                    "#{}",
                    r.take(n as usize)?
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                )
            } else {
                let values = (0..n)
                    .map(|_| render(desc, *item, unit, r))
                    .collect::<Result<Vec<_>, _>>()?;
                format!("[{}]", values.join(", "))
            }
        }
        Node::Record(_, _, form, members) => {
            let values = members
                .iter()
                .map(|m| {
                    let text = render(desc, m.node, &m.unit, r)?;
                    Ok(if *form == Form::Named {
                        format!("{}: {text}", m.name)
                    } else {
                        text
                    })
                })
                .collect::<Result<Vec<_>, DecodeError>>()?;
            match form {
                Form::Positional if members.len() == 1 => values[0].clone(),
                Form::Positional => format!("({})", values.join(", ")),
                _ => format!("{{{}}}", values.join(", ")),
            }
        }
        Node::Enum(id, _, variants) => {
            let tag = r.u32()?;
            let v = variants
                .iter()
                .find(|v| v.tag == tag)
                .ok_or(DecodeError::UnknownVariant { ty: *id, tag })?;
            let payload = render(desc, v.node, "", r)?;
            match desc.node(v.node) {
                Node::Record(_, _, Form::Unit, _) => v.name.clone(),
                Node::Record(_, _, Form::Positional, fields) if fields.len() == 1 => {
                    format!("{}({payload})", v.name)
                }
                Node::Record(_, _, Form::Positional, _) => format!("{}{payload}", v.name),
                _ => format!("{} {payload}", v.name),
            }
        }
    };
    Ok(value)
}

fn shape(desc: &Desc, node: u32) -> String {
    let (kind, rest) = match desc.node(node) {
        Node::Hint { .. } => unreachable!("node unwraps hints"),
        Node::Leaf(_) => (desc.type_name(node), String::new()),
        Node::Str(cap) => (
            "string".into(),
            format!(
                ",\"capacity\":{}",
                cap.map_or("null".into(), |c| c.to_string())
            ),
        ),
        Node::Seq { item, cap } => (
            "sequence".into(),
            format!(
                ",\"capacity\":{},\"item\":{}",
                cap.map_or("null".into(), |c| c.to_string()),
                shape(desc, *item)
            ),
        ),
        Node::Array { item, n } => (
            "array".into(),
            format!(",\"length\":{n},\"item\":{}", shape(desc, *item)),
        ),
        Node::Option(item) => ("option".into(), format!(",\"item\":{}", shape(desc, *item))),
        Node::Record(_, names, form, members) => (
            "record".into(),
            format!(
                ",\"name\":{},\"form\":{},\"fields\":[{}]",
                q(&names[0]),
                q(match form {
                    Form::Named => "named",
                    Form::Positional => "positional",
                    Form::Unit => "unit",
                }),
                shapes(desc, members)
            ),
        ),
        Node::Enum(_, names, variants) => (
            "enum".into(),
            format!(
                ",\"name\":{},\"variants\":[{}]",
                q(&names[0]),
                shapes(desc, variants)
            ),
        ),
    };
    format!("{{\"kind\":{}{rest}}}", q(kind))
}
fn shapes(desc: &Desc, members: &[Member]) -> String {
    members
        .iter()
        .map(|m| {
            format!(
                "{{\"name\":{},\"unit\":{},\"shape\":{}}}",
                q(&m.name),
                q(&m.unit),
                shape(desc, m.node)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The textual record behind any transparent positional wrappers.
pub(crate) fn unwrapped(desc: &Desc, mut node: u32) -> u32 {
    while let Node::Record(_, _, Form::Positional, members) = desc.node(node) {
        let [one] = members.as_slice() else { break };
        node = one.node;
    }
    node
}

/// One traversal of record members for both controls and value projections.
pub(crate) fn members(
    desc: &Desc,
    node: u32,
    written: Option<&Value>,
    text: &str,
    visit: impl FnMut(&Member, Option<&str>, Option<&str>),
) {
    own_members(desc, unwrapped(desc, node), written, text, visit);
}

fn own_members(
    desc: &Desc,
    node: u32,
    written: Option<&Value>,
    text: &str,
    mut visit: impl FnMut(&Member, Option<&str>, Option<&str>),
) {
    let Node::Record(_, _, _, members) = desc.node(node) else {
        return;
    };
    for (i, m) in members.iter().enumerate() {
        let v = match written.map(|v| &v.v) {
            Some(V::Record(fs)) => fs.iter().find(|(n, _)| n.text == m.name).map(|(_, v)| v),
            Some(V::Tuple(items)) => items.get(i),
            _ => None,
        };
        let raw = v.map(|v| &text[v.span.0..v.span.1]);
        let default = default_text(desc, m);
        visit(m, raw.or(default.as_deref()), raw);
    }
}

fn hints(desc: &Desc, node: u32) -> String {
    let (extent, step, group, kind) = match &desc.description.nodes[node as usize] {
        Node::Hint {
            extent,
            step,
            group,
            kind,
            ..
        } => (
            extent.map_or("null".into(), |[a, b]| format!("[{a},{b}]")),
            step.map_or("null".into(), |v| v.to_string()),
            opt((!group.is_empty()).then_some(group.as_str())),
            opt((!kind.is_empty()).then_some(kind.as_str())),
        ),
        _ => ("null".into(), "null".into(), "null".into(), "null".into()),
    };
    format!("{{\"extent\":{extent},\"step\":{step},\"group\":{group},\"kind\":{kind}}}")
}

pub(crate) fn fields(
    desc: &Desc,
    node: u32,
    written: Option<&Value>,
    text: &str,
    source: bool,
) -> String {
    own_fields(desc, unwrapped(desc, node), written, text, source)
}

/// A variant owns its positional members even when it has just one.
pub(crate) fn command_fields(desc: &Desc, node: u32) -> String {
    own_fields(desc, node, None, "", false)
}

fn own_fields(desc: &Desc, node: u32, written: Option<&Value>, text: &str, source: bool) -> String {
    let mut out = Vec::new();
    own_members(desc, node, written, text, |m, effective, raw| {
        let nested = effective.and_then(crate::parse::parsed_value);
        let children = fields(
            desc,
            m.node,
            nested.as_ref(),
            effective.unwrap_or(""),
            source && raw.is_some(),
        );
        let variants = match desc.node(m.node) {
            Node::Enum(_, _, vs) => vs.iter().map(|v| q(&v.name)).collect::<Vec<_>>().join(","),
            _ => String::new(),
        };
        out.push(format!("{{\"name\":{},\"type\":{},\"unit\":{},\"variants\":[{variants}],\"value\":{},\"written\":{},\"shape\":{},\"fields\":[{children}],\"hints\":{}}}", q(&m.name), q(desc.type_name(m.node)), q(&m.unit), opt(effective), opt(raw.filter(|_| source)), shape(desc, m.node), hints(desc, m.node)));
    });
    out.join(",")
}

pub(crate) fn describe(desc: &Desc, files: &[(String, String)]) -> Vec<String> {
    let near = Near::new(0, Seeds::default());
    trees(files)
        .into_iter()
        .filter_map(|(file, role, ty, key, v)| {
            let (node, _) = desc.tool(role, &ty, &near).ok()?;
            let fields = fields(desc, node, Some(&v), &files[file].1, true);
            Some(format!(
                "{{\"type\":{},\"key\":{},\"file\":{},\"fields\":[{fields}]}}",
                q(ty),
                q(key),
                q(&files[file].0)
            ))
        })
        .collect()
}
