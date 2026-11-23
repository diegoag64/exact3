//! Lantern Field in a window: `cargo run -p exact-game-native --example lantern-field`.
//! WASD moves the keeper; Space or a click rings the bell.
use exact_game_core::Identity;
use exact_game_lantern_field::{bindings, sprites, Args, LanternField};
use exact_game_native::{run, Options, Renderer, Start};

fn producers(renderer: &mut Renderer) {
    renderer.add(sprites());
}

fn main() -> std::process::ExitCode {
    let args = Args {
        moths: 200,
        ..Args::default()
    };
    // The game reads no simulation content; its logic digest is not yet published.
    let start = Start::new(Identity::default(), args)
        .seed(0x1a17_3f13)
        .producers(producers);
    let size = [960.0, 640.0];
    run::<LanternField>(Options {
        title: "Lantern Field",
        start,
        bindings: bindings(),
        size,
    })
}
