//! The shipped page's game with its kept identity's migration linked for byte accounting.
#![forbid(unsafe_code)]
#![cfg(target_arch = "wasm32")]
#[path = "../tests/migration_support.rs"]
mod migration_support;
use exact_game_belfry::Belfry;
use exact_game_core::{Identity, Sim};
use exact_game_web::{Renderer, WebGame};
use migration_support::Continued;

impl WebGame for Continued {
    fn producers(renderer: &mut Renderer) {
        Belfry::producers(renderer);
    }
    fn identity() -> Identity {
        Belfry::identity()
    }
    fn inspect(sim: &Sim) -> String {
        Belfry::inspect(sim)
    }
}
exact_game_web::calls! {
    make_migrated(s) -> u32 = s.make::<Continued>();
}
