use exact_game_web_fixture::{Args, Drift};
include!("schema/body.rs");

#[cfg(test)]
#[path = "../tests/sidecar/schema.rs"]
mod tests;
