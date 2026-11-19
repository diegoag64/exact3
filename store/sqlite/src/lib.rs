//! The native byte store from LLP 1172.026.004 §4.
//!
//! Store handles hold a shared filesystem lease across processes. Creation and
//! destruction take it exclusively. Leave the empty lease file beside the store
//! so all callers lock the same file. Direct SQLite access bypasses this lease.
//! SQLite also refuses destruction when its own locks prevent leaving WAL mode.

#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
compile_error!("exact-store-sqlite requires a native target");

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{Sqlite, SqliteDirectory};
