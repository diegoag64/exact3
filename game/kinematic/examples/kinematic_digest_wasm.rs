//! The digest of the fixed script's answers, for a host that loads this as a
//! module (`scripts/digest-wasm.mjs`).

#[path = "../tests/common/script.rs"]
#[allow(dead_code)]
mod script;

#[no_mangle]
pub extern "C" fn kinematic_digest() -> u64 {
    script::digest()
}
