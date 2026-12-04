//! Opt-in GPU ID-buffer picking and exact pixel occlusion autopsy over
//! `LookReport` (LLP 1183.023, LLP 1183.008.002 V2).
//!
//! Delivery builds that do not depend on `exact-game-id-pass` link zero bytes
//! of it; `render-core::Role` and color passes remain unchanged.
#![forbid(unsafe_code)]

mod buffer;
mod encoding;
mod gpu_frame;
mod table;

pub use buffer::{audit_visibility, ExactCoverage, ExactVisibility, IdBuffer, OwnerRef, PickHit};
pub use encoding::{decode_id, encode_id, IdError, MAX_OBJECT_ID};
pub use gpu_frame::{build_id_readback_frame, IdTargetSpec};
pub use table::{IdRecord, ProducerIdTable};
