#![forbid(unsafe_code)]

use exact_game_belfry::{Belfry, BelfryArgs};
use exact_game_core::{data::Shape, Data, Game, InputEvent, Registration, Sim};
use std::collections::BTreeMap;

fn fields(fields: &[exact_game_core::data::Field]) -> String {
    fields
        .iter()
        .map(|f| format!("[{:?},{}]", f.name, shape(&f.shape)))
        .collect::<Vec<_>>()
        .join(",")
}

fn shape(s: &Shape) -> String {
    use Shape::*;
    match s {
        Record(r) => format!("{{record:[{}]}}", fields(&r.fields)),
        Enum(e) => format!(
            "{{variants:[{}]}}",
            e.variants
                .iter()
                .map(|v| format!("[{}, {:?}, [{}]]", v.tag, v.name, fields(&v.fields)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Array(item, n) => format!("{{array:[{n},{}]}}", shape(item)),
        Option(item) => format!("{{option:{}}}", shape(item)),
        Seq(item, _) => format!("{{seq:{}}}", shape(item)),
        _ => format!("'{s:?}'"),
    }
}

type Names = BTreeMap<String, (&'static str, Option<Shape>)>;

fn key(id: u64) -> String {
    format!("{id:#018x}")
}

fn put(names: &mut Names, k: String, name: &'static str, s: Option<&Shape>) -> Result<(), String> {
    let (held, was) = names.entry(k.clone()).or_insert((name, None));
    if *held != name {
        return Err(format!("`{held}` and `{name}` share id {k}"));
    }
    match (was.as_ref(), s) {
        (Some(was), Some(s)) if was != s => {
            Err(format!("two types named `{name}` have different shapes"))
        }
        (None, Some(s)) => {
            *was = Some(s.clone());
            Ok(())
        }
        _ => Ok(()),
    }
}

fn shaped(s: &Shape, names: &mut Names) -> Result<(), String> {
    let within = |fs: &[exact_game_core::data::Field], names: &mut Names| {
        fs.iter().try_for_each(|f| shaped(&f.shape, names))
    };
    match s {
        Shape::Record(r) => {
            put(names, key(r.id), r.name, Some(s))?;
            within(&r.fields, names)
        }
        Shape::Enum(e) => {
            put(names, key(e.id), e.name, Some(s))?;
            for v in &e.variants {
                put(names, format!("{}/{}", key(e.id), v.tag), v.name, None)?;
                within(&v.fields, names)?;
            }
            Ok(())
        }
        Shape::Array(item, _) | Shape::Option(item) | Shape::Seq(item, _) => shaped(item, names),
        _ => Ok(()),
    }
}

fn sidecar(registration: &Registration, more: &[Shape]) -> Result<Names, String> {
    let mut names = Names::new();
    for list in registration.lists() {
        put(&mut names, key(list.id.0), list.name, None)?;
        for c in list.columns {
            put(&mut names, key(c.id), c.name, None)?;
            (c.kind)(64)
                .shape()
                .map_or(Ok(()), |s| shaped(&s, &mut names))?;
        }
        for l in list.looks {
            put(&mut names, key(l.id), l.name, None)?;
        }
        for r in list.resources {
            put(&mut names, key(r.id), r.name, None)?;
            shaped(&(r.shape)(), &mut names)?;
        }
    }
    more.iter().try_for_each(|s| shaped(s, &mut names))?;
    Ok(names)
}

fn main() {
    let description = exact_game_core::authoring::describe::<Belfry, ()>().unwrap();
    let mut commands = vec![exact_game_core::development::PREFIX.to_string()];
    for tool in &description.tools {
        if tool.role == exact_game_core::authoring::Role::Commands {
            if let exact_game_core::authoring::Node::Enum(_, _, variants) =
                &description.nodes[tool.node as usize]
            {
                commands.extend(variants.iter().map(|v| v.name.clone()));
            }
        }
    }
    println!("export const developmentCommands = {commands:?};");
    println!("export const input = {};", shape(&InputEvent::shape()));
    println!(
        "export const argumentsShape = {};",
        shape(&BelfryArgs::shape())
    );
    println!(
        "export const tickRate = {};",
        Sim::describe::<Belfry>().tick_rate
    );
    println!("export const seed = 11n;");
    let more = [BelfryArgs::shape(), InputEvent::shape()];
    let names =
        sidecar(&Belfry::registration(), &more).unwrap_or_else(|refused| panic!("{refused}"));
    let rows: Vec<_> = names
        .iter()
        .map(|(id, (name, _))| format!("{id:?}:{name:?}"))
        .collect();
    println!("export const names = {{{}}};", rows.join(","));
}
