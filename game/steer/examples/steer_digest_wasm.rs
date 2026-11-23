//! Exports the 600-tick steering digest as a wasm32 module loaded by Bun.

#[path = "../tests/common/script.rs"]
#[allow(dead_code)]
mod script;

#[no_mangle]
pub extern "C" fn steer_digest() -> u64 {
    script::digest_600()
}
