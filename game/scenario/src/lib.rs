//! Hostless world scenarios as Rust values (LLP 1183.001 A6).
//!
//! A scenario owns its frozen start and ordered lines. Drives may advance a
//! simulation; expectations only read the tick they reach or the journal made by
//! the preceding drive. Every line receives a verdict.
#![forbid(unsafe_code)]

mod drive;
pub mod feedback;
#[cfg(not(target_arch = "wasm32"))]
mod program;
mod report;
mod run;
pub mod shrink;
mod start;
pub mod sweep;
mod wasm;
pub mod why;

pub use drive::{
    drive, drive_from_save, drive_history, drive_history_with, Drive, DriveHash, DriveInput,
    DrivePin, History,
};
pub use feedback::{EventCoverage, FeedbackChannel, FeedbackCoverage, UnansweredEvent};
#[cfg(not(target_arch = "wasm32"))]
pub use program::{drive_command, drive_program};
pub use report::{
    JournalEntry, LineReport, PinEvidence, PinReport, Report, RunOutcome, Status, Summary,
};
#[cfg(debug_assertions)]
pub use run::ScenarioFault;
pub use run::{
    Budget, BudgetKind, Condition, ConditionValue, Expect, JournalRange, Line, Look, LookTarget,
    Pin, RollbackInput, Scenario, Step,
};
pub use shrink::{shrink_schedule, ScheduledInput, ShrinkReport};
pub use start::{Anchor, Origin, PersonSettings, PlayerStart, Start, ViewStart};
#[cfg(not(target_arch = "wasm32"))]
pub use sweep::sweep_forks_parallel;
pub use sweep::{sweep_forks, FeelTarget, FeelTrace, SweepOutcome};
#[doc(hidden)]
pub use wasm::DriveBuffer;
pub use why::{why_invisible, ClipEdges, VisibilityVerdict};
