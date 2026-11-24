//! The sounding game in a window, heard: `cargo run -p exact-game-native-sound
//! --example sounding`. Space plays a tap; the arrow keys move the first body.
//! `-- --held --ticks 600 --hash` runs it with no window and no device, and writes
//! the world's hash and the samples' digest.
use exact_game_core::Player;
use exact_game_native::{run, Bindings, Options, Start};
use exact_game_native_sound::consumer;
use exact_game_web::WebGame;
use exact_game_web_sounding::{sounds, Args, Sounding};

fn main() -> std::process::ExitCode {
    let mut bindings = Bindings::new();
    for (action, key) in [
        ("gust", "Space"),
        ("right", "ArrowRight"),
        ("left", "ArrowLeft"),
    ] {
        bindings
            .bind_action(Player(0), action, key)
            .expect("distinct keys");
    }
    let args = Args {
        bodies: 64,
        ..Args::default()
    };
    let start = Start::new(Sounding::identity(), args)
        .seed(exact_game_drift::SEED)
        .producers(<Sounding as WebGame>::producers)
        .consumer(|run, reader| consumer(&sounds(), run, reader));
    run::<Sounding>(Options {
        title: "Sounding",
        start,
        bindings: Some(bindings),
        size: [544.0, 544.0],
    })
}
