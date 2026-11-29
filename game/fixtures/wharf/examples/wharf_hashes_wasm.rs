//! The rollback and save table as a wasm32 export: `tests/hashes-wasm.mjs` reads it.
#[path = "../tests/hashes/mod.rs"]
mod hashes;

/// Writes the table's sixteen hashes into the export's own buffer and returns its address.
#[no_mangle]
pub extern "C" fn wharf_hashes() -> *const u64 {
    Box::leak(hashes::table().into_boxed_slice()).as_ptr()
}
