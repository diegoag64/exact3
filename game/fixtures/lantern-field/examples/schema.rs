use exact_game_core::{data::Shape, Data, Game, InputEvent, Registration, Sim};
use exact_game_lantern_field::{Args, LanternField};
use std::collections::BTreeMap;

fn fields(fs: &[exact_game_core::data::Field]) -> String {
    fs.iter()
        .map(|f| format!("[{:?},{}]", f.name, shape(&f.shape)))
        .collect::<Vec<_>>()
        .join(",")
}

fn shape(s: &Shape) -> String {
    match s {
        Shape::Record(r) => format!("{{record:[{}]}}", fields(&r.fields)),
        Shape::Enum(e) => {
            let vs: Vec<_> = e
                .variants
                .iter()
                .map(|v| format!("[{}, {:?}, [{}]]", v.tag, v.name, fields(&v.fields)))
                .collect();
            format!("{{variants:[{}]}}", vs.join(","))
        }
        Shape::Array(t, n) => format!("{{array:[{n},{}]}}", shape(t)),
        Shape::Option(t) => format!("{{option:{}}}", shape(t)),
        Shape::Seq(t, _) => format!("{{seq:{}}}", shape(t)),
        _ => format!("'{s:?}'"),
    }
}

type Names = BTreeMap<String, (&'static str, Option<Shape>)>;

fn put(names: &mut Names, key: String, name: &'static str, s: Option<&Shape>) {
    let (held, was) = names.entry(key.clone()).or_insert((name, None));
    assert_eq!(*held, name, "`{held}` and `{name}` share id {key}");
    if let Some(s) = s {
        assert!(
            was.as_ref().is_none_or(|w| w == s),
            "two `{name}` shapes share id {key}"
        );
        *was = Some(s.clone());
    }
}

fn shaped(s: &Shape, names: &mut Names) {
    match s {
        Shape::Record(r) => {
            put(names, format!("{:#018x}", r.id), r.name, Some(s));
            r.fields.iter().for_each(|f| shaped(&f.shape, names));
        }
        Shape::Enum(e) => {
            put(names, format!("{:#018x}", e.id), e.name, Some(s));
            for v in &e.variants {
                put(names, format!("{:#018x}/{}", e.id, v.tag), v.name, None);
                v.fields.iter().for_each(|f| shaped(&f.shape, names));
            }
        }
        Shape::Array(t, _) | Shape::Option(t) | Shape::Seq(t, _) => shaped(t, names),
        _ => {}
    }
}

fn sidecar(reg: &Registration, more: &[Shape]) -> Names {
    let mut names = Names::new();
    for list in reg.lists() {
        put(&mut names, format!("{:#018x}", list.id.0), list.name, None);
        for c in list.columns {
            put(&mut names, format!("{:#018x}", c.id), c.name, None);
            if let Some(s) = (c.kind)(64).shape() {
                shaped(&s, &mut names);
            }
        }
        for l in list.looks {
            put(&mut names, format!("{:#018x}", l.id), l.name, None);
        }
        for r in list.resources {
            put(&mut names, format!("{:#018x}", r.id), r.name, None);
            shaped(&(r.shape)(), &mut names);
        }
    }
    more.iter().for_each(|s| shaped(s, &mut names));
    names
}

/// With `--description <path>`, also writes the authoring description there
/// (LLP 1183.004 K14), beside the names this prints.
fn main() {
    let description = exact_game_core::authoring::describe::<LanternField, ()>().unwrap();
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
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, path] = &argv[..] {
        assert_eq!(
            flag, "--description",
            "usage: schema [--description <path>]"
        );
        use exact_game_lantern_field::authored::Authored;
        let description = exact_game_core::authoring::describe::<LanternField, Authored>()
            .unwrap_or_else(|refused| panic!("{refused}"));
        std::fs::write(path, description.export()).expect("the description is written");
    }
    let (args, input) = (Args::shape(), InputEvent::shape());
    println!("export const input = {};", shape(&input));
    println!("export const argumentsShape = {};", shape(&args));
    println!(
        "export const tickRate = {};",
        Sim::describe::<LanternField>().tick_rate
    );
    println!("export const seed = 7348957n;");
    let rows: Vec<_> = sidecar(&LanternField::registration(), &[args, input])
        .iter()
        .map(|(id, (n, _))| format!("{id:?}:{n:?}"))
        .collect();
    println!("export const names = {{{}}};", rows.join(","));
}
