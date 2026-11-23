//! Exports the 600-tick camera digest for wasm32 (`scripts/digest-wasm.mjs`).

#[path = "../tests/common/script.rs"]
mod script;

#[no_mangle]
pub extern "C" fn camera_digest() -> u64 {
    script::digest_600()
}
