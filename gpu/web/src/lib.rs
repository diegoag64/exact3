//! Browser bindings own one device; encoded frames and replies are the only submission boundary.
#![forbid(unsafe_code)]
#[cfg(target_arch = "wasm32")]
mod browser;
