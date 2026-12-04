//! Interactive agent playtest session, virtual clock control, O(1) CoW checkpoints,
//! and hardened JSONL protocol (LLP 1183.027).
//!
//! Strictly opt-in: depends only on `exact-game-core` and `exact-game-data`, adding
//! zero bytes to shipping web or native builds that do not link it.
#![forbid(unsafe_code)]

mod json;
mod session;
mod types;

pub use json::handle_json_line;
pub use session::PlaytestSession;
pub use types::{
    AdvanceOutcome, AudioProbe, AudioSummary, Cmp, FactValue, FactsDelta, FrameCapture, LookFilter,
    LookProvider, LookSnapshot, LookSummary, NoopAdapter, Observation, ObserveMask,
    PlaytestAdapter, PlaytestError, RecordedDrive, RecordedInput, RecordedPin, StopOn, StopReason,
    DEFAULT_MAX_STEP_BUDGET, MAX_CHECKPOINTS, MAX_EVENTS_RETAINED, MAX_JSON_DEPTH,
    MAX_JSON_LINE_BYTES, MAX_STOP_DEPTH,
};
