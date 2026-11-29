// The schema of a fixture's arguments, input and names: included by each fixture's
// `schema` example after it names its `Args` and `Drift`.
use exact_game_core::{data::Shape, Data, Game, InputEvent, Registration, Sim};
use std::collections::BTreeMap;

fn fields(fields: &[exact_game_core::data::Field], caps: Option<(u32, u32)>) -> String {
    fields
        .iter()
        .map(|f| format!("[{:?},{}]", f.name, shape_with_caps(&f.shape, caps)))
        .collect::<Vec<_>>()
        .join(",")
}
fn shape(s: &Shape) -> String {
    shape_with_caps(s, None)
}
fn shape_with_caps(s: &Shape, caps: Option<(u32, u32)>) -> String {
    use Shape::*;
    match s {
        Record(r) => format!("{{record:[{}]}}", fields(&r.fields, caps)),
        Enum(e) => format!(
            "{{variants:[{}]}}",
            e.variants
                .iter()
                .map(|v| format!("[{}, {:?}, [{}]]", v.tag, v.name, fields(&v.fields, caps)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Array(item, n) => format!("{{array:[{n},{}]}}", shape_with_caps(item, caps)),
        Option(item) => format!("{{option:{}}}", shape_with_caps(item, caps)),
        Seq(item, cap) if caps.is_some() => format!(
            "{{seq:{},max:{}}}",
            shape_with_caps(item, caps),
            if cap.0 == u32::MAX { caps.unwrap().0 } else { cap.0 }
        ),
        Seq(item, _) => format!("{{seq:{}}}", shape_with_caps(item, caps)),
        Str(cap) if caps.is_some() => format!("{{str:{}}}", if cap.0 == u32::MAX { caps.unwrap().1 } else { cap.0 }),
        Bool | U8 | U16 | U32 | U64 | I8 | I16 | I32 | I64 | F32 | F64 | Str(_) => {
            format!("'{s:?}'")
        }
    }
}

/// The names a delivery build does not carry, by id: a list's, a component's, a
/// look's, a resource's, a record's and an enum's by `0x…`, a variant's by `0x…/tag`;
/// with the shape a name was found with, where it has one.
type Names = BTreeMap<String, (&'static str, Option<Shape>)>;

fn key(id: u64) -> String {
    format!("{id:#018x}")
}

/// Adds one name, refusing another name, or another shape, under the same id.
fn put(
    names: &mut Names,
    key: String,
    name: &'static str,
    shape: Option<&Shape>,
) -> Result<(), String> {
    let (held, was) = names.entry(key.clone()).or_insert((name, None));
    let fix = "fix: give one a distinct #[data(name = \"…\")]";
    if *held != name {
        return Err(format!("`{held}` and `{name}` have one id, {key}; {fix}"));
    }
    match (was.as_ref(), shape) {
        (Some(was), Some(shape)) if was != shape => Err(format!(
            "two types named `{name}` have one id, {key}, and different shapes; {fix}"
        )),
        (None, Some(shape)) => {
            *was = Some(shape.clone());
            Ok(())
        }
        _ => Ok(()),
    }
}

fn shaped(s: &Shape, names: &mut Names) -> Result<(), String> {
    let within = |fields: &[exact_game_core::data::Field], names: &mut Names| {
        fields.iter().try_for_each(|f| shaped(&f.shape, names))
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

/// Every name `data::shown` erases from a delivery of this registration, and from
/// the shapes of its arguments and input.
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

/// The words a delivery's files are scanned for: the reserved topic prefix, then
/// each development command's name.
fn development_commands() -> Vec<String> {
    let description = exact_game_core::authoring::describe::<Drift, ()>().unwrap();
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
    commands
}

fn main() {
    println!("export const developmentCommands = {:?};", development_commands());
    println!("export const input = {};", shape(&InputEvent::shape()));
    println!("export const argumentsShape = {};", shape(&Args::shape()));
    println!(
        "export const tickRate = {};",
        Sim::describe::<Drift>().tick_rate
    );
    println!("export const seed = {}n;", exact_game_drift::SEED);
    let more = [Args::shape(), InputEvent::shape()];
    let names =
        sidecar(&Drift::registration(), &more).unwrap_or_else(|refused| panic!("{refused}"));
    let rows: Vec<_> = names
        .iter()
        .map(|(id, (name, _))| format!("{id:?}:{name:?}"))
        .collect();
    println!("export const names = {{{}}};", rows.join(","));
}
