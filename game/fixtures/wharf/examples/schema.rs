//! The page's schema. It walks the shared schema body's names itself
//! (`schema/names.rs`): the physics registers several `PagedMap` resources,
//! which the shared walk refuses (`tests/schema.rs`).
use exact_game_wharf::{Args, WharfGame};
type Drift = WharfGame;
mod exact_game_drift {
    pub const SEED: u64 = 1;
}
include!("schema/names.rs");
