#![forbid(unsafe_code)]
mod support;
use exact_js_vm::Realm;

const BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/number-optional.bin"));

fn main() {
    support::run(
        Realm::with_builtins(
            Default::default(),
            Default::default(),
            &exact_js_typed_arrays::TypedArrays,
        )
        .with_regexp(&exact_js_regexp::RegExp),
        BYTECODE,
    )
}
