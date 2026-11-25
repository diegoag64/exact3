//! The sounding fixture for its browser check: the delivery's exports, and a test's
//! rollback, which no delivery exports.
#![forbid(unsafe_code)]
pub use exact_game_web_sounding::*;
exact_game_web_sound::rollback!();
exact_game_web_store::export!();
