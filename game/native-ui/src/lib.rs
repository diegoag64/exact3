//! Reusable native Exact Contract UI host for exact3 games.
//!
//! Mounts any `.contract` UI over a native game window (`exactSurface(<name>)`
//! and `postMessage(cmd, <name>)`) with native platform widgets and live
//! `.contract` hot-reload without restarting the 3D world.

pub mod anchors;
pub mod audit;
pub mod durable_bridge;
pub mod session;

#[cfg(target_os = "macos")]
pub mod macos;

pub use anchors::{project_world_anchor, AnchorTable, ProjectedAnchor};
pub use audit::{
    audit_contract_matrix, check_surface_keys, monospace_width, pseudo_localize_json, HudIssue,
    HudMatrixReport, SurfaceKeyReport, ViewportProfile, STANDARD_VIEWPORTS,
};
pub use durable_bridge::{slot_record_edit, ByteStoreAdapter, SlotRecord, SlotSummary};
pub use session::{ContractSession, PaintKind, PaintNode};

#[cfg(target_os = "macos")]
pub use macos::{AppKitContractOverlay, AppKitTextMeasurer, AuditReport};
