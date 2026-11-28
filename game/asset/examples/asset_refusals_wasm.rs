//! The hostile records' verdicts as wasm (LLP 1183.006 §3 law 9): `verdicts`
//! returns the hash `tests/records.rs` pins natively. Built for
//! `wasm32-unknown-unknown` and called from Bun.

#![allow(dead_code)]

#[path = "../tests/common/hostile.rs"]
mod hostile;

#[path = "../tests/common/motion_counts.rs"]
mod motion_counts;

#[no_mangle]
pub extern "C" fn motion_counts() -> u32 {
    motion_counts::refusals()
}
#[path = "../tests/models/mod.rs"]
mod models;

#[no_mangle]
pub extern "C" fn verdicts() -> u64 {
    hostile::verdicts()
}

#[no_mangle]
pub extern "C" fn model_verdicts() -> u64 {
    models::verdicts()
}
