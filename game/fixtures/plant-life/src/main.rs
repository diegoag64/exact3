//! Plant Life in a window: `cargo run -p exact-game-plant-life`.
#![forbid(unsafe_code)]

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    exact_game_native::run(exact_game_plant_life::window::window())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
