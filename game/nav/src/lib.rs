//! Opt-in pure-integer deterministic cell pathfinding, CoW-paged incremental
//! distance fields, and playable reachability witnesses (LLP 1183.025,
//! LLP 1183.008.005).
//!
//! Games that do not depend on `exact-game-nav` link zero bytes of it.
//! Uses zero floats and zero `BTreeMap`/`HashMap` (web delivery ledger safe).
#![forbid(unsafe_code)]

mod claim;
mod domain;
mod field;
mod path;

pub use claim::{verify_reach, ClaimVerdict, ReachClaim};
pub use domain::{Bounds, Connectivity, Domain, NavCell, TileDomain};
pub use field::{DistanceField, OpenEntry};
pub use path::{find_path, PathResult};
