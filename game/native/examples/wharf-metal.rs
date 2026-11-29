//! Wharf in a window on the Metal executor:
//! `cargo run -p exact-game-native --example wharf-metal`. The game's shader
//! bundle is `wharf.shaders` beside the executable (gpu/census README, "A game's
//! shader bundle"); nothing is compiled from source. The arrow keys or A and D
//! move the crane, and Space, S or the down arrow drops a crate.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    on_metal::main()
}

/// The Metal screen is Apple's: elsewhere this refuses, naming the one to run.
#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("the Metal screen runs on macOS; fix: run --example wharf");
    std::process::ExitCode::FAILURE
}

#[cfg(target_os = "macos")]
#[path = "support/wharf_keys.rs"]
mod keys;

#[cfg(target_os = "macos")]
mod on_metal {
    use super::keys;
    use exact_game_native::{metal, Options, Start};
    use exact_game_wharf::{producers, Args, WharfGame, IDENTITY};

    pub fn main() -> std::process::ExitCode {
        // The seed its page and its pinned runs start from.
        let start = Start::new(IDENTITY, Args::default())
            .seed(1)
            .producers(producers);
        let beside = std::env::current_exe().map(|exe| exe.with_file_name("wharf.shaders"));
        let start = match beside.and_then(std::fs::read) {
            Ok(bundle) => start.shaders(bundle),
            Err(_) => start,
        };
        metal::run::<WharfGame>(Options {
            title: "Wharf",
            start,
            bindings: Some(keys::bindings()),
            size: keys::SIZE,
        })
    }
}
