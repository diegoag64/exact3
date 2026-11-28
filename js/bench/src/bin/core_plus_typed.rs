#![forbid(unsafe_code)]
mod support;
use exact_js_vm::Realm;
const BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/number-typed.bin"));
fn main() {
    support::run(
        Realm::with_builtins(
            Default::default(),
            Default::default(),
            &exact_js_typed_arrays::TypedArrays,
        ),
        BYTECODE,
    )
}
