//! The sounds and buses a game registers.

use crate::{BusId, SoundId};
use std::sync::Arc;

/// A game's buses and sounds, by name. The master bus is registered by `new`.
///
/// ```
/// use exact_game_audio::*;
/// let audio = Audio::new()
///     .bus("music")
///     .bus("effects")
///     .sound("thud", Source::Samples(Samples::mono(48_000, vec![0, 8_000, 0])));
/// ```
#[derive(Clone, Debug)]
pub struct Audio {
    pub(crate) buses: Vec<(BusId, String)>,
    pub(crate) sounds: Vec<(SoundId, String, Source)>,
}

impl Default for Audio {
    fn default() -> Audio {
        Audio::new()
    }
}

impl Audio {
    /// No sounds, and the master bus alone.
    pub fn new() -> Audio {
        Audio {
            buses: vec![(BusId::MASTER, "master".into())],
            sounds: Vec::new(),
        }
    }

    /// Adds a bus, which sums into the master.
    ///
    /// # Panics
    /// When the name, or its id, is registered already.
    pub fn bus(mut self, name: &str) -> Audio {
        let id = BusId::named(name);
        if let Some((_, other)) = self.buses.iter().find(|(known, _)| *known == id) {
            panic!("the bus `{name}` has the id of the bus `{other}`: give it another name");
        }
        self.buses.push((id, name.into()));
        self
    }

    /// Adds a sound.
    ///
    /// # Panics
    /// When the name, or its id, is registered already, or the source is refused
    /// ([`Source::refusal`]).
    pub fn sound(mut self, name: &str, source: Source) -> Audio {
        if let Some(why) = source.refusal() {
            panic!("the sound `{name}` is refused: {why}");
        }
        let id = SoundId::named(name);
        if let Some((_, other, _)) = self.sounds.iter().find(|(known, ..)| *known == id) {
            panic!("the sound `{name}` has the id of the sound `{other}`: give it another name");
        }
        self.sounds.push((id, name.into(), source));
        self
    }

    /// The buses, the master first, in the order they were registered.
    pub fn buses(&self) -> impl Iterator<Item = (BusId, &str)> {
        self.buses.iter().map(|(id, name)| (*id, name.as_str()))
    }

    /// A sound's name, if it is registered.
    pub fn sound_name(&self, id: SoundId) -> Option<&str> {
        let found = self.sounds.iter().find(|(known, ..)| *known == id);
        found.map(|(_, name, _)| name.as_str())
    }
}

/// What a sound plays.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Recorded samples. A one-shot plays them once; a voice loops them.
    Samples(Samples),
    /// A periodic wave with an envelope.
    Oscillator(Oscillator),
    /// White noise with an envelope. Pitch does not change it.
    Noise(Noise),
}

/// Sixteen-bit samples at a stated rate, one channel or two interleaved.
#[derive(Clone, Debug, PartialEq)]
pub struct Samples {
    pub stereo: bool,
    /// Frames a second.
    pub rate: u32,
    pub data: Arc<[i16]>,
}

impl Samples {
    pub fn mono(rate: u32, data: impl Into<Arc<[i16]>>) -> Samples {
        Samples {
            stereo: false,
            rate,
            data: data.into(),
        }
    }

    /// Left then right, frame by frame.
    pub fn stereo(rate: u32, data: impl Into<Arc<[i16]>>) -> Samples {
        Samples {
            stereo: true,
            rate,
            data: data.into(),
        }
    }

    /// Frames: samples per channel.
    pub fn frames(&self) -> usize {
        self.data.len() / (1 + self.stereo as usize)
    }
}

/// The shape of a periodic wave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wave {
    Sine,
    /// Band-limited at its edges.
    Square,
    /// Band-limited at its edge.
    Saw,
    Triangle,
}

/// A wave at a frequency. A one-shot lasts `seconds`, its release inside them; a
/// voice holds its sustain until it is stopped, then releases.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oscillator {
    pub wave: Wave,
    pub hz: f32,
    pub seconds: f32,
    pub envelope: Envelope,
}

/// White noise. A one-shot lasts `seconds`, its release inside them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    pub seconds: f32,
    pub envelope: Envelope,
}

/// A level over time, in seconds: a linear rise to one over `attack`, a fall to
/// `sustain` over `decay`, and a fall to zero over `release` once released.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Envelope {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Default for Envelope {
    /// At one from the first sample to the last.
    fn default() -> Envelope {
        Envelope {
            attack: 0.0,
            decay: 0.0,
            sustain: 1.0,
            release: 0.0,
        }
    }
}

/// Seconds a sound may last, so its length in samples is exact in `f32`.
pub(crate) const LONGEST: f32 = 300.0;

impl Source {
    /// Why the source cannot be played, if it cannot.
    pub fn refusal(&self) -> Option<String> {
        let seconds = |s: f32| s.is_finite() && s > 0.0 && s <= LONGEST;
        // A range holds no NaN and no infinity.
        let time = |t: &f32| (0.0..=LONGEST).contains(t);
        let envelope = |e: &Envelope| {
            [e.attack, e.decay, e.release].iter().all(time) && (0.0..=1.0).contains(&e.sustain)
        };
        match self {
            Source::Samples(s) if s.rate == 0 => Some("samples have a rate above zero".into()),
            Source::Samples(s) if s.frames() == 0 => Some("samples hold one frame or more".into()),
            Source::Samples(s) if s.stereo && s.data.len() % 2 == 1 => {
                Some("stereo samples hold a left and a right for each frame".into())
            }
            Source::Samples(s) if s.frames() >= 1 << 31 => {
                Some("samples hold fewer than 2^31 frames".into())
            }
            Source::Oscillator(o) if !(o.hz.is_finite() && o.hz > 0.0) => {
                Some(format!("an oscillator's frequency is above zero, not {}", o.hz))
            }
            Source::Oscillator(Oscillator { seconds: s, .. }) | Source::Noise(Noise { seconds: s, .. })
                if !seconds(*s) =>
            {
                Some(format!("a sound lasts more than zero seconds and at most {LONGEST}"))
            }
            Source::Oscillator(Oscillator { envelope: e, .. })
            | Source::Noise(Noise { envelope: e, .. })
                if !envelope(e) =>
            {
                Some(format!(
                    "an envelope's times are from 0 to {LONGEST} seconds and its sustain from 0 to 1"
                ))
            }
            _ => None,
        }
    }
}
