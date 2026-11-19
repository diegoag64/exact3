//! The worker's wire interface to LLP 1172.026.004.

#[cfg(any(target_arch = "wasm32", test))]
mod packet;

#[cfg(target_arch = "wasm32")]
mod files;
#[cfg(target_arch = "wasm32")]
mod session;
