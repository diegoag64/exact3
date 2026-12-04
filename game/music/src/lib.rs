//! Opt-in streaming music codec (`EXM1` IMA-ADPCM), bounded zero-allocation
//! stream queue, bar/loop-aligned 4-slot crossfade scheduler, and pre-clamp
//! mixer integration (LLP 1183.024, LLP 1183.008.017).
//!
//! Games that do not depend on `exact-game-music` link zero bytes of it.
#![forbid(unsafe_code)]

mod codec;
mod scheduler;
mod stream;

pub use codec::{
    decode_exm1_block, encode_exm1, parse_exm1_header, BlockError, Exm1Header, TrackMeta,
    BLOCK_FRAMES, EXM1_HEADER_BYTES,
};
pub use scheduler::{
    mix_pre_clamp, tick_frame_count, MusicCommand, MusicScheduler, Transition, MAX_LAYERS,
};
pub use stream::{StreamQueue, MAX_BUFFERED_BLOCKS};
