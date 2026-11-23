use exact_game_core::{data::Shape, Data, InputEvent, Sim};
use exact_game_web_fixture::{Args, Drift};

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
        Seq(item) => format!("{{seq:{}}}", shape(item)),
        Bool | U8 | U16 | U32 | U64 | I8 | I16 | I32 | I64 | F32 | F64 | Str => format!("'{s:?}'"),
    }
}
fn main() {
    println!("export const input = {};", shape(&InputEvent::shape()));
    println!("export const argumentsShape = {};", shape(&Args::shape()));
    println!(
        "export const tickRate = {};",
        Sim::describe::<Drift>().tick_rate
    );
    println!("export const seed = {}n;", exact_game_drift::SEED);
}
