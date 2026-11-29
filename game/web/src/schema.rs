//! Native-only generator for a web page's `examples/schema.rs` output.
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

/// The names a delivery build does not carry, by id (`0x…`, a variant's
/// `0x…/tag`, a paged map's `<owner>/0x…`), with the shape each was found with.
type Names = BTreeMap<String, (&'static str, Option<Shape>)>;

fn key(id: u64) -> String {
    format!("{id:#018x}")
}

/// Adds one name, refusing another name, or another shape, under the same id.
fn put(names: &mut Names, k: String, name: &'static str, s: Option<&Shape>) -> Result<(), String> {
    let (held, was) = names.entry(k.clone()).or_insert((name, None));
    let fix = "fix: give one a distinct #[data(name = \"…\")]";
    if *held != name {
        return Err(format!("`{held}` and `{name}` have one id, {k}; {fix}"));
    }
    match (was.as_ref(), s) {
        (Some(was), Some(s)) if was != s => Err(format!(
            "two types named `{name}` have one id, {k}, and different shapes; {fix}"
        )),
        (None, Some(s)) => {
            *was = Some(s.clone());
            Ok(())
        }
        _ => Ok(()),
    }
}

const MAP: &str = "PagedMap";
const ENTRY: &str = "Entry";

/// Walks a shape under `owner`, the key of the resource or column holding it;
/// `in_map` is the key of the paged map it is inside, if any. Every paged map
/// and its entries share one name and id whatever their keys and values, so a
/// map is keyed by its owner (`<owner>/<map>`, its entry by `<map key>/<entry>`)
/// and checked for one shape there. The bare id keeps its name, marked with a
/// shape no record has, so that no other record may share it; an `Entry` is
/// the map's only inside a `PagedMap`.
fn walk(names: &mut Names, s: &Shape, owner: &str, in_map: Option<&str>) -> Result<(), String> {
    match s {
        Shape::Record(r) if r.name == MAP || (r.name == ENTRY && in_map.is_some()) => {
            let at = format!("{}/{}", in_map.unwrap_or(owner), key(r.id));
            put(names, at.clone(), r.name, Some(s))?;
            put(names, key(r.id), r.name, Some(&Shape::Bool))?;
            let map = if r.name == MAP {
                Some(at.as_str())
            } else {
                in_map
            };
            r.fields
                .iter()
                .try_for_each(|f| walk(names, &f.shape, owner, map))
        }
        Shape::Record(r) => {
            put(names, key(r.id), r.name, Some(s))?;
            r.fields
                .iter()
                .try_for_each(|f| walk(names, &f.shape, owner, in_map))
        }
        Shape::Enum(e) => {
            put(names, key(e.id), e.name, Some(s))?;
            for v in &e.variants {
                put(names, format!("{}/{}", key(e.id), v.tag), v.name, None)?;
                v.fields
                    .iter()
                    .try_for_each(|f| walk(names, &f.shape, owner, in_map))?;
            }
            Ok(())
        }
        Shape::Array(item, _) | Shape::Option(item) | Shape::Seq(item, _) => {
            walk(names, item, owner, in_map)
        }
        _ => Ok(()),
    }
}

/// Every name of the registration, its arguments and its input.
fn sidecar(registration: &Registration, args: &Shape) -> Result<Names, String> {
    let mut names = Names::new();
    for list in registration.lists() {
        put(&mut names, key(list.id.0), list.name, None)?;
        for c in list.columns {
            put(&mut names, key(c.id), c.name, None)?;
            if let Some(s) = (c.kind)(64).shape() {
                walk(&mut names, &s, &key(c.id), None)?;
            }
        }
        for l in list.looks {
            put(&mut names, key(l.id), l.name, None)?;
        }
        for r in list.resources {
            put(&mut names, key(r.id), r.name, None)?;
            walk(&mut names, &(r.shape)(), &key(r.id), None)?;
        }
    }
    walk(&mut names, args, "arguments", None)?;
    walk(&mut names, &InputEvent::shape(), "input", None)?;
    Ok(names)
}

/// Renders the JavaScript schema module expected by `game/web/build.mjs`:
/// `developmentCommands`, `input`, `argumentsShape`, `tickRate`, `seed`, and `names`.
pub fn render<G: Game>(seed: u64) -> Result<String, String> {
    let description = exact_game_core::authoring::describe::<G, ()>()
        .map_err(|e| format!("authoring description refused: {e:?}"))?;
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
    let names = sidecar(&G::registration(), &G::Args::shape())?;
    let rows: Vec<_> = names
        .iter()
        .map(|(id, (name, _))| format!("{id:?}:{name:?}"))
        .collect();
    Ok(format!(
        "export const developmentCommands = {commands:?};\n\
         export const input = {};\n\
         export const argumentsShape = {};\n\
         export const tickRate = {};\n\
         export const seed = {seed}n;\n\
         export const names = {{{}}};",
        shape(&InputEvent::shape()),
        shape(&G::Args::shape()),
        Sim::describe::<G>().tick_rate,
        rows.join(","),
    ))
}

/// Prints the page schema module to stdout, panicking on any id collision.
pub fn print<G: Game>(seed: u64) {
    println!(
        "{}",
        render::<G>(seed).unwrap_or_else(|refused| panic!("{refused}"))
    );
}
