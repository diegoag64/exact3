//! The hostile records' verdicts as wasm (LLP 1183.006 §3 law 9): `verdicts`
//! returns the hash `tests/records.rs` pins natively. Built for
//! `wasm32-unknown-unknown` and called from Bun.

#![allow(dead_code)]

#[path = "../tests/common/hostile.rs"]
mod hostile;

#[no_mangle]
pub extern "C" fn verdicts() -> u64 {
    hostile::verdicts()
}
