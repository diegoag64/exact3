mod benchmark;
#[path = "../support/value.rs"]
mod support;
mod wire;
use std::io::{self, BufRead};
macro_rules! target {
    ($name:ident, $path:literal) => {
        #[allow(dead_code, unused_imports)]
        mod $name {
            use crate::support::*;
            include!($path);
            pub(crate) fn dispatch(name: &str, args: Vec<V>) -> V {
                let x = |i: usize| {
                    args.get(i)
                        .expect("missing argument; fix the input")
                        .clone()
                };
                match name {
                    "numeric" => numeric(x(0)),
                    "text_len" => text_len(x(0)),
                    "collection" => collection(x(0)),
                    "refusing" => refusing(x(0)),
                    "formatting" => formatting(x(0), x(1), x(2)),
                    "router" => router(x(0), x(1), x(2), x(3), x(4)),
                    "empty_router" => empty_router(),
                    "resource" => resource(x(0), x(1), x(2), x(3), x(4)),
                    "empty_resource" => empty_resource(),
                    _ => panic!("unknown function; use a declared rule"),
                }
            }
        }
    };
}
target!(a, "../target/generated/A/rules.rs");
target!(b, "../target/generated/B/rules.rs");
target!(c, "../target/generated/C/rules.rs");
fn main() {
    let form = std::env::args().nth(1).expect("specify A, B or C");
    for line in io::stdin().lock().lines() {
        let line = line.expect("read a complete JSON line");
        let input: serde_json::Value =
            serde_json::from_str(&line).expect("valid JSON input required");
        let name = input["fn"].as_str().expect("function name required");
        let args: Vec<support::V> = input["args"]
            .as_array()
            .expect("argument list required")
            .iter()
            .map(wire::decode)
            .collect();
        let eval = || match form.as_str() {
            "A" => a::dispatch(name, args.clone()),
            "B" => b::dispatch(name, args.clone()),
            "C" => c::dispatch(name, args.clone()),
            _ => panic!("unknown form; use A, B or C"),
        };
        if let Some(iterations) = input["iterations"].as_u64() {
            println!("{}", benchmark::run(iterations, eval));
        } else {
            println!("{}", wire::encode(eval()));
        }
    }
}
