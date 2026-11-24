//! The player on a browser's audio thread: plain exports over
//! [`exact_game_audio_player::Player`], as a WebAssembly module of its own.
#![deny(unsafe_code)]
mod exports;
