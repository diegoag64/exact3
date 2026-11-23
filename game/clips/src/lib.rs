//! Clips (LLP 1183.000 C2): named channels of keys over ticks and named markers at
//! ticks, kept in a [`Library`] a game inserts as a resource at setup, and run in one
//! of two ways that are never mixed.
//!
//! - **Run by the tick,** when gameplay depends on it: a saved [`Playing`] holds a
//!   clip, a phase and a rate in ticks (16.16 fixed point) and a [`Mode`].
//!   [`advance`] moves every one a tick, in entity order, returns the markers each
//!   crossed, and moves an entity's `Transform` by its clip's root channel. A
//!   [`Fading`] crossfades from one run to another with both advancing; a
//!   [`Blending`] runs a blend space's clips at one synchronized fraction. A clip
//!   and a blend space are saved by an id that is a hash of their name
//!   ([`ClipId::of`]), so adding a clip to a library moves no saved reference.
//! - **Sampled by presentation,** for appearance: [`sample`] and a [`Cursor`] read a
//!   clip at a time and yield the markers between two samples. They take a clip and
//!   plain values, write nothing and are saved nowhere. A flipbook
//!   ([`Clip::flipbook`]) is a clip with one stepping channel.
//!
//! Durations are ticks (LLP 1183.003 T10). A clip a tick reads is simulation content
//! (LLP 1183.000 F7): the library is a saved resource, so it is in every save and
//! every hash, and [`Library::digest`] is the digest a game passes as its content's
//! in the simulation's `Identity`. A clip only presentation samples is art: keep it
//! outside the library, and it changes no hash.
//!
//! [`Spring`] and the retarget of the core's `Track` ([`Retarget`]) are values
//! anchored at a tick and evaluated in closed form.
//!
//! `sample` and a cursor cannot reach a writer: what advances a run takes a world or
//! the run itself mutably, and `present` holds only a `Read`, whose rows are read.
//!
//! ```compile_fail,E0596
//! use exact_game_clips::{Library, Playing};
//! use exact_game_core::{Entity, Read};
//! fn present(w: &Read, e: Entity) {
//!     let library = w.resource::<Library>();
//!     let mut crossed = Vec::new();
//!     w.require::<Playing>(e).step(&library, &mut crossed);
//! }
//! ```
//!
//! ```
//! use exact_game_clips::{Library, Playing};
//! use exact_game_core::{Entity, World};
//! fn tick(w: &World, e: Entity) {
//!     let library = w.resource::<Library>();
//!     let mut crossed = Vec::new();
//!     w.require_mut::<Playing>(e).step(&library, &mut crossed);
//! }
//! ```
//!
//! ```compile_fail,E0308
//! use exact_game_core::Read;
//! fn present(w: &Read) {
//!     let _ = exact_game_clips::advance(w);
//! }
//! ```
//!
//! ```
//! use exact_game_clips::{sample, Cursor, Library, Playing};
//! use exact_game_core::{Entity, Read};
//! fn present(w: &Read, e: Entity) -> Option<i32> {
//!     let library = w.resource::<Library>();
//!     let playing = w.require::<Playing>(e);
//!     let frame = playing.sample(&library, 0.5).get::<i32>("frame");
//!     let clip = library.clip(playing.clip());
//!     let _ = sample(clip, 3, 0.25).get::<f32>("glow");
//!     let mut crossed = Vec::new();
//!     Cursor::new(w.tick()).markers(clip, (w.tick(), 0.0), (w.tick(), 0.5), &mut crossed);
//!     frame
//! }
//! ```
#![forbid(unsafe_code)]

mod blend;
mod clip;
mod library;
mod motion;
mod play;
mod refusal;
mod sample;

pub use blend::{fade, Blending, Ease, Fading, Weights};
pub use clip::{Channel, Clip, ClipError, Draft, Interp, Key, Kind, Marker, Value, MAX_LENGTH};
pub use library::{ClipId, Library, Point, Space, SpaceId};
pub use motion::{Affine, Retarget, Spring};
pub use play::{advance, advance_into, Crossed, Mode, Playing, ONE};
pub use sample::{sample, Cursor, Sampled};

#[cfg(debug_assertions)]
#[doc(hidden)]
pub use motion::retarget_seeded;
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use sample::sample_seeded;

use exact_game_core::components;

components! {
    saved: [Playing, Fading, Blending],
    resources: [Library],
}

/// A behaviour broken on purpose, for a check to refuse. Development builds only: a
/// library carries one ([`Library::seeded`]) outside its encoding and its digest.
#[cfg(debug_assertions)]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, exact_game_core::Data)]
#[data(name = "clips.Seeded")]
pub enum Seeded {
    #[default]
    None,
    /// A cubic key eases to the next and ignores its tangents.
    CubicIgnoresTangents,
    /// A loop's wrap fires the markers at its start twice.
    SeamTwice,
    /// A run's phase is kept in the library, outside the saved component.
    PhaseOutside,
    /// A finished run is written every tick.
    WriteFinished,
    /// Root motion is the change in the root channel's value, ignoring wraps.
    RootSkipsWrap,
    /// A crossfade's first run stays where the fade started.
    FadeFreezesFirst,
    /// A blend space's clips share a time in ticks, each wrapping at its own length.
    BlendByTime,
    /// Outside a blend space's triangles, weights are not clamped.
    Extrapolates,
    /// A tween's retarget starts from the value its old track started from.
    TweenFromStart,
    /// A blend of rotations takes the side of its first clip.
    FirstSide,
    /// A blend's markers come from every entry of its winning clip.
    EveryWinner,
    /// A blend at its start stands on its seam.
    StartOnSeam,
    /// A stepping channel of numbers is averaged.
    StepAveraged,
    /// The spring steps by semi-implicit Euler, a step a tick, from its start.
    SpringSteps,
    /// A run leaving where it crossed its markers crosses them again.
    Recrosses,
    /// The rotation mean takes one sweep of rotations.
    OneSweep,
    /// The rotation mean is the dominant eigenvector at a tie too.
    NoTie,
    /// A blend's clock drops the remainder of each tick's step.
    DropsRest,
    /// A blend's cycle is its weighted length, not divided by the weights' sum.
    Unsummed,
    /// The spring's angle is reduced by a count of turns in a `u64` and an `f32`.
    TurnsSaturate,
    /// A retarget near its end is kept.
    NearOneKept,
    /// A library finds a name by its id alone.
    IdAlone,
}

/// A release build has no faults: its seed is nothing.
#[cfg(not(debug_assertions))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seeded;

/// No seed.
#[cfg(debug_assertions)]
pub(crate) const UNSEEDED: Seeded = Seeded::None;
#[cfg(not(debug_assertions))]
pub(crate) const UNSEEDED: Seeded = Seeded;

/// Whether a seed is the named fault: never, in a release build.
macro_rules! seeded {
    ($seed:expr, $fault:ident) => {{
        #[cfg(debug_assertions)]
        let held = $seed == $crate::Seeded::$fault;
        #[cfg(not(debug_assertions))]
        let held = {
            let _ = $seed;
            false
        };
        held
    }};
}
pub(crate) use seeded;
