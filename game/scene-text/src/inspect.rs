//! Projections of checked text for a tuning session. Canonical bytes come from
//! the value checker; source text remains the text a rewrite preserves.
use crate::edit::trees;
use crate::near::Near;
use crate::parse::{Value, V};
use crate::resident::{opt, q};
use crate::value::Ctx;
use crate::{Checked, Desc, Seeds};
use exact_game_core::authoring::{Node, Role};

pub(crate) fn values(desc: &Desc, files: &[(String, String)]) -> String {
    let mut out = Vec::new();
    let near = Near::new(0, Seeds::default());
    for (file, role, ty, key, value) in trees(files) {
        let Ok((node, qualified)) = desc.tool(role, &ty, &near) else {
            continue;
        };
        let identity = [
            match role {
                Role::Row => "table",
                Role::Look => "look",
                _ => unreachable!("only table and look blocks have tuning values"),
            },
            qualified,
            &key,
        ]
        .map(q)
        .join(",");
        visit(
            desc,
            node,
            "",
            &value,
            (&format!("{ty}/{key}"), &identity),
            &files[file],
            &mut out,
        );
    }
    format!("[{}]", out.join(","))
}

fn visit(
    desc: &Desc,
    node: u32,
    unit: &str,
    v: &Value,
    (path, identity): (&str, &str),
    file: &(String, String),
    out: &mut Vec<String>,
) {
    let near = Near::new(0, Seeds::default());
    let mut ctx = Ctx::new(desc, Err("a tuning row has no parameters"), &near);
    let mut checked = Checked::default();
    ctx.tables = true;
    ctx.value(node, unit, v, &mut path.into(), &mut checked);
    let mut canonical: String = checked.bytes.iter().map(|b| format!("{b:02x}")).collect();
    let text = file.1.get(v.span.0..v.span.1);
    if !ctx.faults.is_empty() {
        canonical = format!("invalid:{}", text.unwrap_or_default());
    }
    let (p, f, text) = (q(path), q(&file.0), opt(text));
    let field = path.split('/').skip(2).collect::<Vec<_>>().join("/");
    out.push(format!(
        "{{\"path\":{p},\"identity\":[{identity},{}],\"file\":{f},\"value\":{text},\"canonical\":{}}}",
        q(field), q(canonical)
    ));
    crate::describe::members(desc, node, Some(v), &file.1, |m, text, _| {
        if let Some((text, child)) =
            text.and_then(|text| crate::parse::parsed_value(text).map(|v| (text, v)))
        {
            visit(
                desc,
                m.node,
                &m.unit,
                &child,
                (&format!("{path}/{}", m.name), identity),
                &(file.0.clone(), text.into()),
                out,
            );
        }
    });
    if let (Node::Array { item, .. } | Node::Seq { item, .. }, V::List(items)) =
        (desc.node(crate::describe::unwrapped(desc, node)), &v.v)
    {
        for (i, child) in items.iter().enumerate() {
            visit(
                desc,
                *item,
                unit,
                child,
                (&format!("{path}/{i}"), identity),
                file,
                out,
            );
        }
    }
}

/// Equality of complete row values, including defaults, as the checker reads them.
pub(crate) fn same(desc: &Desc, before: &[(String, String)], after: &[(String, String)]) -> bool {
    let read = |files| {
        let near = Near::new(0, Seeds::default());
        trees(files)
            .into_iter()
            .map(|(_, role, ty, key, v)| {
                let (node, _) = desc.tool(role, &ty, &near).ok()?;
                let mut ctx = Ctx::new(desc, Err("no parameters"), &near);
                let mut out = Checked::default();
                ctx.tables = true;
                ctx.value(node, "", &v, &mut String::new(), &mut out);
                ctx.faults.is_empty().then_some((ty, key, out))
            })
            .collect::<Option<Vec<_>>>()
    };
    let a = read(before);
    a.is_some() && a == read(after)
}
