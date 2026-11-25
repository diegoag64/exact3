#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
exact_game_web::export!(exact_game_belfry::Belfry);
#[cfg(target_arch = "wasm32")]
exact_game_web_sound::export!(exact_game_belfry::sounds());
#[cfg(target_arch = "wasm32")]
exact_game_web_sound::rollback!();
