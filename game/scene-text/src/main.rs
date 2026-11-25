//! `scene-check`: the command [`exact_game_scene_text::command`] states.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(exact_game_scene_text::command(&args))
}
