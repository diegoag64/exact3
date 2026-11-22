//! App calls (LLP 1172.005 E20): the interim engine's source that issues them
//! ([`AppSources`]). A carrier answers them (`exact-engine-carrier`). A host links this crate
//! only when its plan has an app source.
#![forbid(unsafe_code)]
mod source;
pub use source::{captured::CapturedAppSources, AppSources};
