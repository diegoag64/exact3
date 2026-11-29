//! Command descriptions and admission use the same shapes and value checker as authored rows.
use crate::describe::command_fields;
use crate::near::Near;
use crate::resident::{no, q};
use crate::{Checked, Desc, Diagnostic, Seeds};
use exact_game_core::authoring::{Form, Node, Role};

pub(crate) fn describe(desc: &Desc) -> String {
    let mut commands = Vec::new();
    for tool in desc
        .description
        .tools
        .iter()
        .filter(|t| t.role == Role::Commands)
    {
        let Node::Enum(_, _, variants) = desc.node(tool.node) else {
            continue;
        };
        for variant in variants {
            let Node::Record(_, _, form, _) = desc.node(variant.node) else {
                continue;
            };
            let form = match form {
                Form::Named => "named",
                Form::Positional => "positional",
                Form::Unit => "unit",
            };
            commands.push(format!(
                "{{\"path\":{},\"name\":{},\"form\":{},\"fields\":[{}]}}",
                q(format!("{}/{}", tool.path, variant.name)),
                q(&variant.name),
                q(form),
                command_fields(desc, variant.node)
            ));
        }
    }
    format!("[{}]", commands.join(","))
}

pub(crate) fn command(desc: &Desc, path: &str, value: &str) -> String {
    let missing = || {
        no(
            "command",
            "name a command from describe before sending it",
            &[],
        )
    };
    let Some((name, command)) = path.rsplit_once('/') else {
        return missing();
    };
    let Some(tool) = desc
        .description
        .tools
        .iter()
        .find(|t| t.role == Role::Commands && t.path == name)
    else {
        return missing();
    };
    let Node::Enum(_, _, variants) = desc.node(tool.node) else {
        return missing();
    };
    let Some(variant) = variants.iter().find(|v| v.name == command) else {
        return missing();
    };
    let Some(value) = crate::parse::parsed_value(value) else {
        return no(
            "value",
            "write one complete command payload in its declared form",
            &[],
        );
    };
    let near = Near::new(0, Seeds::default());
    let mut ctx = crate::value::Ctx::new(desc, Err("commands have no parameters"), &near);
    ctx.tables = true;
    let mut checked = Checked::default();
    ctx.value(variant.node, "", &value, &mut command.into(), &mut checked);
    let diagnostics: Vec<_> = ctx
        .faults
        .into_iter()
        .map(|(pos, fault)| Diagnostic {
            file: path.into(),
            pos,
            fault,
        })
        .collect();
    if !diagnostics.is_empty() {
        return no("fields", &diagnostics[0].to_string(), &diagnostics);
    }
    if let Err(error) = desc
        .description
        .check_command_value(variant.node, &checked.bytes)
    {
        return no("fields", &error, &[]);
    }
    let bytes = variant.tag.to_le_bytes().into_iter().chain(checked.bytes);
    let payload: String = bytes.map(|b| format!("{b:02x}")).collect();
    let topic = q(format!("{}{name}", exact_game_core::development::PREFIX));
    format!("{{\"ok\":true,\"topic\":{topic},\"payload\":\"{payload}\"}}")
}

#[cfg(all(test, debug_assertions))]
#[path = "command_defaults.rs"]
mod command_defaults;
