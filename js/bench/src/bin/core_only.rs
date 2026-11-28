#![forbid(unsafe_code)]
mod support;
use exact_js_vm::Realm;
use exact_js_vm_api::JsRealm;
const BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/number-core.bin"));
fn main() {
    support::run(Realm::new(Default::default(), Default::default()), BYTECODE)
}
