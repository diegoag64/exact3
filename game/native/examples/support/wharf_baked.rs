use super::{bundle, keys};
use exact_game_native::{Options, Start};
use exact_game_wharf::{producers, Args, WharfGame, IDENTITY};

pub fn main(
    run: impl FnOnce(Options<WharfGame>) -> std::process::ExitCode,
    admit: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, String>,
) -> std::process::ExitCode {
    // The seed its page and its pinned runs start from.
    let start = Start::new(IDENTITY, Args::default())
        .seed(1)
        .producers(producers);
    let start =
        match bundle::beside("wharf.shaders").and_then(|bundle| bundle.map(admit).transpose()) {
            Ok(Some(bundle)) => start.shaders(bundle),
            Ok(None) => start,
            Err(unread) => {
                eprintln!("{unread}");
                return std::process::ExitCode::FAILURE;
            }
        };
    run(Options {
        title: "Wharf",
        start,
        bindings: Some(keys::bindings()),
        size: keys::SIZE,
    })
}
