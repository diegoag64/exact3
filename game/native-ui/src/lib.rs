//! Reusable native Exact Contract UI host for exact3 games.
//!
//! Mounts any `.contract` UI over a native game window (`exactSurface(<name>)`
//! and `postMessage(cmd, <name>)`) with native platform widgets and live
//! `.contract` hot-reload without restarting the 3D world.

pub mod session;

#[cfg(target_os = "macos")]
pub mod macos;

pub use session::{ContractSession, PaintKind, PaintNode};

#[cfg(target_os = "macos")]
pub use macos::{AppKitContractOverlay, AppKitTextMeasurer, AuditReport};
