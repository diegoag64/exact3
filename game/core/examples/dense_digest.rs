//! Exports the digest of the dense form's twin games (`tests/dense.rs`) as a
//! wasm32 module: under Bun, `dense_digest(600)` is the digest the native check
//! pins.

#[path = "../tests/dense/twins.rs"]
mod twins;

#[no_mangle]
pub extern "C" fn dense_digest(ticks: u32) -> u64 {
    twins::digest::<true>(ticks as u64)
}
