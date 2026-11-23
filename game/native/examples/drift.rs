//! The fixture in a window: `cargo run -p exact-game-native --example drift`.
//! The arrow keys or A and D move the first body; a click is recorded where it lands.
use exact_game_core::{Identity, Player};
use exact_game_native::{run, Bindings, Options, Renderer, Start};
use exact_game_web_fixture::{Args, Drift};

fn producers(renderer: &mut Renderer) {
    renderer.add(exact_game_drift::sprites());
    renderer.add(exact_game_drift::meshes());
}

fn main() -> std::process::ExitCode {
    let mut bindings = Bindings::new();
    for (action, key) in [
        ("right", "ArrowRight"),
        ("right", "KeyD"),
        ("left", "ArrowLeft"),
        ("left", "KeyA"),
    ] {
        bindings
            .bind_action(Player(0), action, key)
            .expect("distinct keys");
    }
    // The fixture reads no simulation content; its logic digest is not yet published.
    let start = Start::new(Identity::default(), Args::default());
    let start = start.seed(exact_game_drift::SEED).producers(producers);
    run::<Drift>(Options {
        title: "Drift",
        start,
        bindings,
        size: [544.0, 544.0],
    })
}
