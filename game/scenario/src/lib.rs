//! Hostless world scenarios as Rust values (LLP 1183.001 A6).
//!
//! A scenario owns its frozen start and ordered lines. Drives may advance a
//! simulation; expectations only read the tick they reach or the journal made by
//! the preceding drive. Every line receives a verdict.
#![forbid(unsafe_code)]

mod report;
mod run;
mod start;

pub use report::{
    JournalEntry, LineReport, PinEvidence, PinReport, Report, RunOutcome, Status, Summary,
};
pub use run::{
    Budget, BudgetKind, Condition, ConditionValue, Expect, JournalRange, Line, Look, LookTarget,
    Pin, Scenario, Step,
};
pub use start::{Anchor, Origin, PersonSettings, PlayerStart, Start, ViewStart};
