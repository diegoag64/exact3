//! The digest of the table of samples, for a host that loads this as a module
//! (`scripts/digest-wasm.mjs`).

#[path = "../tests/common/table.rs"]
mod table;

#[no_mangle]
pub extern "C" fn clips_digest() -> u64 {
    table::digest()
}
