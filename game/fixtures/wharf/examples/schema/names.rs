// The schema's names, walked for a game that registers the physics. Each of the
// physics' `PagedMap` resources gives its map and entry types one name and one id
// whatever their keys and values, which the shared walk refuses. Here a map is
// known by the path of the resource that owns it: its row's key is that
// resource's id and the map's (`<resource>/<map>`), checked for one shape there,
// and the map's own id keeps its name for a reader that sees only the id, marked so
// that no other record may share it. An `Entry` is the map's only inside a
// `PagedMap`; anywhere else, as every other name, a second shape under one id is
// refused (`tests/schema.rs`). Included by a game's `schema` example after it
// names its `Args` and `Drift`.
#[allow(dead_code)]
mod body {
    use super::*;
    include!("../../../../web/fixture/examples/schema/body.rs");
    pub fn print_shapes() {
        println!("export const developmentCommands = {:?};", development_commands());
        println!("export const input = {};", shape(&InputEvent::shape()));
        println!("export const argumentsShape = {};", shape(&Args::shape()));
        println!(
            "export const tickRate = {};",
            Sim::describe::<Drift>().tick_rate
        );
        println!("export const seed = {}n;", exact_game_drift::SEED);
    }
    /// The paged map's record, and its entry's within it.
    const MAP: &str = "PagedMap";
    const ENTRY: &str = "Entry";
    fn checked(names: &mut Names, key: String, name: &'static str, s: Option<&Shape>) {
        put(names, key, name, s).unwrap_or_else(|refused| panic!("{refused}"));
    }
    /// Walks a shape under `owner`, the key of the resource or column that holds it;
    /// `in_map` is the key of the paged map it is inside of, if any.
    pub fn walk(names: &mut Names, s: &Shape, owner: &str, in_map: Option<&str>) -> Result<(), String> {
        match s {
            Shape::Record(r) if r.name == MAP || (r.name == ENTRY && in_map.is_some()) => {
                let at = format!("{}/{}", in_map.unwrap_or(owner), key(r.id));
                put(names, at.clone(), r.name, Some(s))?;
                // No record's shape is `Bool`: any other record under this id differs.
                put(names, key(r.id), r.name, Some(&Shape::Bool))?;
                let map = if r.name == MAP { Some(at.as_str()) } else { in_map };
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
    fn walked(names: &mut Names, s: &Shape, owner: &str) {
        walk(names, s, owner, None).unwrap_or_else(|refused| panic!("{refused}"));
    }
    pub fn names() -> Names {
        let mut names = Names::new();
        for list in Drift::registration().lists() {
            checked(&mut names, key(list.id.0), list.name, None);
            for c in list.columns {
                checked(&mut names, key(c.id), c.name, None);
                if let Some(s) = (c.kind)(64).shape() {
                    walked(&mut names, &s, &key(c.id));
                }
            }
            for l in list.looks {
                checked(&mut names, key(l.id), l.name, None);
            }
            for r in list.resources {
                checked(&mut names, key(r.id), r.name, None);
                walked(&mut names, &(r.shape)(), &key(r.id));
            }
        }
        walked(&mut names, &Args::shape(), "arguments");
        walked(&mut names, &InputEvent::shape(), "input");
        names
    }
}

fn main() {
    body::print_shapes();
    let rows: Vec<_> = body::names()
        .iter()
        .map(|(id, (name, _))| format!("{id:?}:{name:?}"))
        .collect();
    println!("export const names = {{{}}};", rows.join(","));
}
