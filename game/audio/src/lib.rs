//! Sound (LLP 1183.000 F2, C4; LLP 1183.001 A16): what a game writes to make a sound,
//! the one stream of commands everything audible goes through, and the mixer that
//! renders that stream with no device, so a test asserts on what a person would hear.
//!
//! - **A one-shot is a cue.** A tick writes [`play`]; the cue leaves the world once
//!   its tick is confirmed, and [`Commands::from_delivery`] makes its command.
//! - **What continues is a look.** `present` declares a [`Voice`] on an entity or an
//!   instance, and a [`Listener`] on the entity that hears. [`Commands::from_looks`]
//!   starts, changes and stops a voice as its look does, and
//!   [`Commands::from_poses`] follows the sources that moved. Neither is ever saved.
//! - **One stream.** Every sound is an [`AudioCommand`] stamped with a tick and a
//!   sample offset. The stream belongs to one history of a simulation; a [`Stream`]
//!   numbers its commands and hands them over in [`Batch`]es, which encode to bytes
//!   and back ([`encode`], [`decode`]).
//! - **One mixer.** [`Mixer`] renders a range of ticks to stereo samples and a
//!   timeline ([`Rendered`]) with the engine's math, so the samples are the same bits
//!   on every architecture. It refuses what it cannot play when it is pushed, and
//!   never panics on what it was given.
//!
//! A game that makes sound registers the crate's list
//! (`Registration::new().list(exact_game_audio::list())`).

#![forbid(unsafe_code)]

mod command;
mod mixer;
mod sound;
mod voice;
mod wire;

pub use command::{AudioCommand, AudioKind, Batch, Commands, Stream, VoiceKey, VoiceState};
pub use mixer::{Late, Level, Mixer, Rendered, SoundKey, Span};
pub use sound::{Audio, Envelope, Noise, Oscillator, Samples, Source, Wave};
pub use wire::{decode, encode};

#[cfg(debug_assertions)]
pub use wire::decode_seeded;

use exact_game_core::data::fnv1a;
use exact_game_core::math::{round, Vec3};
use exact_game_core::{components, CueKind, Data, Entity, Track, Transform, World};

/// A registered sound: the hash of its name, as a component's id is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
pub struct SoundId(pub u64);

impl SoundId {
    pub const fn named(name: &str) -> SoundId {
        SoundId(fnv1a(name.as_bytes()))
    }
}

/// A registered bus: the hash of its name. The master bus is always there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
pub struct BusId(pub u64);

impl BusId {
    /// The bus every other bus sums into, and what it renders.
    pub const MASTER: BusId = BusId::named("master");

    pub const fn named(name: &str) -> BusId {
        BusId(fnv1a(name.as_bytes()))
    }
}

/// What the mixer refused, and how to fix it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// One in fixed point: 65,536.
const ONE: f32 = 65_536.0;

/// A gain or a pitch, a cue's or a voice's, is below this: so no sum of what the
/// mixer admits leaves `f32`'s range.
pub(crate) const LIMIT: f32 = 256.0;

/// The fixed-point form of a ratio from zero to 256, refusing any other.
fn fixed(x: f32, what: &str) -> u32 {
    assert!(
        (0.0..LIMIT).contains(&x),
        "a {what} is a finite ratio from 0 up to 256, not {x}"
    );
    round(x * ONE) as u32
}

/// An amplitude in fixed point, 65,536 to one. A cue saves it as an integer, so two
/// hosts encode one cue alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
pub struct Gain(pub u32);

impl Gain {
    pub const UNITY: Gain = Gain(65_536);
    pub const ZERO: Gain = Gain(0);

    /// The nearest gain to an amplitude.
    ///
    /// # Panics
    /// When the amplitude is negative, not finite, or 256 or more.
    pub fn new(amplitude: f32) -> Gain {
        Gain(fixed(amplitude, "gain"))
    }

    pub fn to_f32(self) -> f32 {
        self.0 as f32 / ONE
    }
}

/// A playback rate in fixed point, 65,536 to one: two plays an octave up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
pub struct Pitch(pub u32);

impl Pitch {
    pub const UNITY: Pitch = Pitch(65_536);

    /// The nearest pitch to a rate.
    ///
    /// # Panics
    /// When the rate is negative, not finite, or 256 or more.
    pub fn new(rate: f32) -> Pitch {
        Pitch(fixed(rate, "pitch"))
    }

    pub fn to_f32(self) -> f32 {
        self.0 as f32 / ONE
    }
}

/// What a [`PLAY`] cue carries: a one-shot sound.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Play {
    pub sound: SoundId,
    pub bus: BusId,
    pub gain: Gain,
    pub pitch: Pitch,
    /// Where the cue's source was when the tick emitted it, so a delivery places it
    /// without reading the world. `None` is heard without a place.
    pub place: Option<Vec3>,
}

/// The cue kind of a one-shot sound.
pub const PLAY: CueKind = CueKind::named("exact.audio.play");

/// A sound that continues while `present` declares it, on an entity (whose world
/// pose places it) or on a keyed instance (heard without a place). It starts when it
/// appears, changes when its values do, and stops when its scope stops declaring it.
/// Gain and pitch are tracks, which the mixer evaluates at every sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    pub sound: SoundId,
    pub bus: BusId,
    pub gain: Track<f32>,
    pub pitch: Track<f32>,
}

impl Voice {
    /// A voice of a sound on the master bus, at unity gain and pitch.
    pub fn new(sound: SoundId) -> Voice {
        Voice {
            sound,
            bus: BusId::MASTER,
            gain: Track::constant(1.0),
            pitch: Track::constant(1.0),
        }
    }

    pub fn bus(mut self, bus: BusId) -> Voice {
        self.bus = bus;
        self
    }

    pub fn gain(mut self, gain: f32) -> Voice {
        self.gain = Track::constant(gain);
        self
    }

    pub fn pitch(mut self, pitch: f32) -> Voice {
        self.pitch = Track::constant(pitch);
        self
    }

    pub fn gain_track(mut self, gain: Track<f32>) -> Voice {
        self.gain = gain;
        self
    }

    pub fn pitch_track(mut self, pitch: Track<f32>) -> Voice {
        self.pitch = pitch;
        self
    }
}

/// The entity that hears: placed sounds are attenuated by their distance from its
/// world pose and panned by their direction from it. Declared on an entity, by one
/// scope at a time. With none, the listener is at the origin, facing −z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listener;

components! {
    looks: [Voice, Listener],
    cues: [PLAY],
}

/// A one-shot sound, emitted from a tick when this is dropped: at the end of the
/// statement that makes it, unless it is kept.
///
/// ```
/// use exact_game_audio::{self as audio, BusId, Gain, SoundId};
/// use exact_game_core::{Entity, World};
///
/// const THUD: SoundId = SoundId::named("thud");
/// const EFFECTS: BusId = BusId::named("effects");
///
/// fn landed(w: &mut World, body: Entity) {
///     audio::play(w, THUD).at(body).bus(EFFECTS).gain(Gain::new(0.5));
/// }
/// ```
pub struct Shot<'w> {
    world: &'w World,
    source: Option<Entity>,
    play: Play,
}

/// A one-shot sound on the master bus at unity gain and pitch, heard without a place.
pub fn play(w: &World, sound: SoundId) -> Shot<'_> {
    let play = Play {
        sound,
        bus: BusId::MASTER,
        gain: Gain::UNITY,
        pitch: Pitch::UNITY,
        place: None,
    };
    Shot {
        world: w,
        source: None,
        play,
    }
}

impl Shot<'_> {
    /// Makes an entity the cue's source, placed where its transform is now. A source
    /// without a transform is heard without a place.
    pub fn at(mut self, source: Entity) -> Self {
        self.source = Some(source);
        self.play.place = self.world.get::<Transform>(source).map(|t| t.0.translation);
        self
    }

    pub fn bus(mut self, bus: BusId) -> Self {
        self.play.bus = bus;
        self
    }

    pub fn gain(mut self, gain: Gain) -> Self {
        self.play.gain = gain;
        self
    }

    pub fn pitch(mut self, pitch: Pitch) -> Self {
        self.play.pitch = pitch;
        self
    }
}

impl Drop for Shot<'_> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.world.cue(PLAY, self.source, self.play);
        }
    }
}

/// A way a piece is broken on purpose, for a check to refuse.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A voice whose look is gone keeps playing: no stop, and no rebuild.
    VoiceOutlivesScope,
    /// Every instance's voice is restated at every call, changed or not.
    RestateVoices,
    /// A bus's gain is taken as one.
    IgnoreBusGain,
    /// A placed sound is not attenuated by its distance.
    NoDistance,
    /// A gain is evaluated once a tick, at its start.
    GainPerTick,
    /// Sounds are summed in the reverse of their order.
    ReverseOrder,
    /// Each render allocates.
    AllocatePerRender,
    /// Each segment visits every slot, playing or not.
    MixIdleSlots,
    /// A stream with bytes after its last command decodes.
    AcceptTrailing,
    /// A zero-phase track is accepted in the longer fractional form.
    AcceptZeroPhase,
    /// A sequence the mixer took is protected from 64 commands on no longer.
    AgeOut,
    /// A rebuild drops no queued look command.
    RebuildKeepsQueued,
    /// A rebuild stops no voice that started after its tick.
    RebuildKeepsStarted,
    /// A one-shot whose samples never advance is queued.
    AcceptStuckShot,
    /// A voice's gain and pitch, and a listener's rotation, are not bounded.
    Unbounded,
    /// An offset past its tick's length is taken, when pushed or decoded.
    AcceptAnyOffset,
    /// A start past the slots is not reported.
    DropSilently,
    /// A second listener is taken, not refused.
    SecondListener,
    /// A rebuild does not restate the listener.
    ForgetListener,
    /// A voice whose source lost its world pose stays where it was.
    KeepLostPose,
    /// A voice that moves to another bus keeps its span on the first.
    SpanKeepsBus,
    /// A boundary is faded over one sample: a cut.
    NoFade,
    /// A render at another tick rate is taken without a new history.
    AnyRate,
    /// A command for a tick already rendered is dropped.
    DropLate,
    /// A bus's ramp left unfinished when a history begins is finished at the new tick's length.
    RampTakesNewTick,
    /// A ramp moves between gains the envelope already shaped, as a release ends under it.
    RampEnveloped,
    /// A render's bytes are not counted before its buffers are reserved.
    AnySize,
    /// A buffer that cannot be reserved panics, as `Vec::reserve` does.
    PanicOnAlloc,
    /// A render refused for its size or its allocation moves the clock as if it had rendered.
    RefusalMovesClock,
    /// `Stream::retry` numbers its batch after the refused one, as `Stream::batch` does.
    RetryKeepsNumbers,
    /// `Stream::retry` keeps the places the refused batch made.
    RetryKeepsPlaces,
}
