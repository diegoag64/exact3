//! Pictures and sounds from files (LLP 1183.006): what a game links of them.
//!
//! - **Handles** ([`Picture`], [`Sound`]): the hash of a path under the game's
//!   `assets/` directory, typed, eight bytes in a world. A game declares them with
//!   [`assets!`], and the bake checks each against the files (B2).
//! - **Records** ([`record`]): a fixed header and a body, read by a few lines
//!   written for them, never by the general codec (B3).
//! - **The catalogue** ([`Catalogue`]): fixed-width rows sorted by handle, read by
//!   binary search (B6).
//! - **Arrival** ([`Arrival`], [`Shelf`]): a host's records of the `start` group,
//!   checked and written into their layers, and what a producer resolves a
//!   handle with (B7, B8).
//! - **Facts** ([`Facts`]): what a tick may know of an asset, asked for where it is
//!   declared, supplied as content by digest (B1).
//!
//! A tool writes what this crate reads: the writers are beside their readers, so
//! each layout is stated once.

#![forbid(unsafe_code)]

mod arrival;
pub mod catalogue;
mod facts;
pub mod record;

pub use arrival::{Arrival, Found, Missed, Placed, Shelf, START};
pub use catalogue::{Catalogue, Cells, Entry, Place};
pub use facts::{resolve, Fact, Facts, FACT_NAMES};
pub use record::{Rect, Refused, Sampling};

/// Declares a game's assets once, beside its identity:
///
/// ```ignore
/// assets! {
///     pub KEEPER: Picture = "art/keeper.png", facts(frames);
///     pub THUD: Sound = "sfx/thud.wav";
///     pub BEEP: Sound = code "beep";
/// }
/// ```
///
/// Each line is a constant handle. `code "name"` names a sound the game makes in
/// code, so the bake can refuse a file whose hash is its. The expansion also
/// holds `ASSETS`, every declaration with its file and line, which the export
/// gives the description (`Description::declare`); a delivery build holds none
/// of it.
pub use exact_game_derive::assets;

use exact_game_core::data::fnv1a;
use exact_game_core::{components, Data, Registration, RollKey};

components! {
    resources: [Facts],
}

/// A picture: the hash of its path under `assets/`, as a key's id is the hash of
/// its path (LLP 1183.004 K4). It rolls as its path does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
#[data(name = "exact.asset.picture")]
pub struct Picture(pub u64);

/// A sound: the hash of its path under `assets/`, or of the name a game made it
/// under in code. Its id is the audio crate's `SoundId::named` of the same text:
/// one id space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
#[data(name = "exact.asset.sound")]
pub struct Sound(pub u64);

impl Picture {
    pub const fn named(path: &str) -> Picture {
        Picture(fnv1a(path.as_bytes()))
    }
}

impl Sound {
    pub const fn named(path: &str) -> Sound {
        Sound(fnv1a(path.as_bytes()))
    }
}

/// The words a path rolls as: a `&str` key's kind and its hash.
const fn path_words(hash: u64) -> [u64; 2] {
    [3, hash]
}

impl RollKey for Picture {
    fn words(&self) -> [u64; 2] {
        path_words(self.0)
    }
}

impl RollKey for Sound {
    fn words(&self) -> [u64; 2] {
        path_words(self.0)
    }
}

/// What a handle names: its kind in a declaration, a record and the catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Picture = 1,
    Sound = 2,
}

/// A handle type `assets!` accepts.
pub trait Asset {
    const KIND: Kind;
}

impl Asset for Picture {
    const KIND: Kind = Kind::Picture;
}

impl Asset for Sound {
    const KIND: Kind = Kind::Sound;
}

/// Adds this crate's list and the supplied [`Facts`] to a registration: a world
/// is then made with the facts' digest (`Sim::new_with`).
pub fn register(registration: Registration) -> Registration {
    registration.list(list()).supplied::<Facts>(resolve)
}
