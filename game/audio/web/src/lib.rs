//! The player on a browser's audio thread: plain exports over
//! [`exact_game_audio_player::Player`], as a WebAssembly module of its own. A page
//! whose game links the function that sets a sound's filter or distance model, as
//! one that registers either or decodes its sounds from bytes does, loads the
//! example `mixer`; any other loads `mixer_plain`, which links neither and refuses
//! a sound that sets one.
#![deny(unsafe_code)]
mod exports;

#[doc(hidden)]
pub use exact_game_audio_player::Player;
