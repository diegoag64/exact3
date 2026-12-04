//! Focus over the applied scene revision (LLP 1177.024).

mod publication;
mod reader;

pub use applied::Applied;
pub use publication::{Publication, Publisher};
mod applied;
mod entries;
mod members;
mod order;
mod rank;

pub use reader::*;

mod wire;

mod focus_facts;

/// The selected native focus records. It imports independently of the base scene header.
pub const C_HEADER: &str = include_str!(concat!(env!("OUT_DIR"), "/SceneFocus.h"));

#[doc(hidden)]
pub use wire::FOCUS_RECORD_LAYOUTS;
