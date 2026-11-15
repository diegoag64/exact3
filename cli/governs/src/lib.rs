//! What governs a path (LLP 1172.025 B3).
//!
//! The design record's documents declare the paths they govern and the
//! properties they hold, in their headers (`llp/AGENTS.md` states the form).
//! [`record`] reads those headers, [`cite`] finds the citations of the record
//! in any text, and [`answer`] puts them together for a path with its copy
//! records and owner. [`cli::run`] is the handler of `exact governs`;
//! [`checks`] resolves a property's check against the tests [`discover`]
//! finds in a package's own targets, for the test that holds the record
//! to its form. A developer tool's crate: nothing of it links into an app.

pub mod answer;
pub mod checks;
pub mod cite;
pub mod cli;
pub mod copied;
pub mod discover;
pub mod record;
pub mod tree;
