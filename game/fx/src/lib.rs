//! Hostless particle content, declarations and histories (LLP 1183.010).
#![forbid(unsafe_code)]
pub mod definition;
mod effect;
mod history;
mod look;
mod particle;
pub use effect::*;
pub use exact_game_core::{Curve, Tick};
pub use history::*;
pub use look::*;
pub use particle::*;
pub const WGSL: &str = exact_game_math::shader_text!(exact_game_core::TRACK_WGSL, definition::TEXT);
