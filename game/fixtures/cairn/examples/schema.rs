//! The page's schema, with the names walked as Wharf's are
//! (`game/fixtures/wharf/examples/schema/names.rs`): the shared walk refuses
//! the physics' `PagedMap` resources.
use exact_game_cairn::{Args, CairnGame};
type Drift = CairnGame;
mod exact_game_drift {
    pub const SEED: u64 = 1;
}
include!("../../wharf/examples/schema/names.rs");
