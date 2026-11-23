//! The sounds and buses a game registers.

use crate::refusal::{self, raise};
use crate::{BusId, Refused, SoundId};
use exact_game_core::data::{DecodeError, Reader, Writer};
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
        if self.buses.iter().any(|(known, _)| *known == id) {
            raise(refusal::bus_same_id(id.0));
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
            raise(refusal::sound_refused(SoundId::named(name).0, why));
        }
        let id = SoundId::named(name);
        if self.sounds.iter().any(|(known, ..)| *known == id) {
            raise(refusal::sound_same_id(id.0));
        }
        self.sounds.push((id, name.into(), source));
        self
    }

    /// The buses, the master first, in the order they were registered.
    pub fn buses(&self) -> impl Iterator<Item = (BusId, &str)> {
        self.buses.iter().map(|(id, name)| (*id, name.as_str()))
    }

    /// The buses and sounds as bytes, for a mixer in another module or thread.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.len(self.buses.len() - 1);
        self.buses[1..].iter().for_each(|(_, name)| w.str(name));
        w.len(self.sounds.len());
        for (_, name, source) in &self.sounds {
            w.str(name);
            let envelope = |w: &mut Writer, s: f32, e: &Envelope| {
                [s, e.attack, e.decay, e.sustain, e.release]
                    .iter()
                    .for_each(|x| w.f32(*x));
            };
            match source {
                Source::Samples(s) => {
                    w.u8(0);
                    w.bool(s.stereo);
                    w.u32(s.rate);
                    w.len(s.data.len() * 2);
                    s.data.iter().for_each(|x| w.i16(*x));
                }
                Source::Oscillator(o) => {
                    w.u8(1 + o.wave as u8);
                    w.f32(o.hz);
                    envelope(&mut w, o.seconds, &o.envelope);
                }
                Source::Noise(n) => (w.u8(5), envelope(&mut w, n.seconds, &n.envelope)).1,
            }
        }
        w.into_bytes()
    }

    /// The buses and sounds [`Audio::encode`] wrote, refusing what `bus` and `sound`
    /// refuse rather than panicking.
    pub fn decode(bytes: &[u8]) -> Result<Audio, Refused> {
        let mut r = Reader::new(bytes);
        let mut audio = Audio::new();
        let text = |e: DecodeError| refusal::sounds_bytes(refusal::at(&e));
        for _ in 0..r.count().map_err(text)? {
            let name = r.str().map_err(text)?;
            if audio.buses.iter().any(|(id, _)| *id == BusId::named(name)) {
                return Err(refusal::bus_twice(BusId::named(name).0));
            }
            audio = audio.bus(name);
        }
        for _ in 0..r.count().map_err(text)? {
            let (name, kind) = (r.str().map_err(text)?, r.u8().map_err(text)?);
            let source = read_source(&mut r, kind).map_err(text)?;
            let id = SoundId::named(name);
            match source.refusal() {
                _ if audio.sound_name(id).is_some() => return Err(refusal::sound_twice(id.0)),
                Some(why) => return Err(refusal::sound_refused(id.0, why)),
                None => audio = audio.sound(name, source),
            }
        }
        r.finish().map_err(text)?;
        Ok(audio)
    }

    /// The sounds, in the order they were registered.
    pub fn sounds(&self) -> impl Iterator<Item = (SoundId, &str)> {
        self.sounds.iter().map(|(id, name, _)| (*id, name.as_str()))
    }

    /// A sound's name, if it is registered.
    pub fn sound_name(&self, id: SoundId) -> Option<&str> {
        let found = self.sounds.iter().find(|(known, ..)| *known == id);
        found.map(|(_, name, _)| name.as_str())
    }
}

fn read_source(r: &mut Reader, kind: u8) -> Result<Source, DecodeError> {
    let (at, what) = (r.position(), "a kind of sound");
    let envelope = |r: &mut Reader| -> Result<(f32, Envelope), DecodeError> {
        let [seconds, attack, decay, sustain, release] = [(); 5].map(|_| r.f32());
        let envelope = Envelope {
            attack: attack?,
            decay: decay?,
            sustain: sustain?,
            release: release?,
        };
        Ok((seconds?, envelope))
    };
    const WAVES: [Wave; 4] = [Wave::Sine, Wave::Square, Wave::Saw, Wave::Triangle];
    Ok(match kind {
        0 => {
            let (stereo, rate, at) = (r.bool()?, r.u32()?, r.position());
            let raw = r.bytes()?;
            if raw.len() % 2 == 1 {
                return Err(DecodeError::Invalid {
                    at,
                    what: "whole samples",
                });
            }
            let data = raw.chunks(2).map(|x| i16::from_le_bytes([x[0], x[1]]));
            Source::Samples(Samples {
                stereo,
                rate,
                data: data.collect(),
            })
        }
        1..=4 => {
            let (wave, hz) = (WAVES[kind as usize - 1], r.f32()?);
            let (seconds, envelope) = envelope(r)?;
            Source::Oscillator(Oscillator {
                wave,
                hz,
                seconds,
                envelope,
            })
        }
        5 => {
            let (seconds, envelope) = envelope(r)?;
            Source::Noise(Noise { seconds, envelope })
        }
        _ => return Err(DecodeError::Invalid { at, what }),
    })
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
    pub fn refusal(&self) -> Option<&'static str> {
        let seconds = |s: f32| s.is_finite() && s > 0.0 && s <= LONGEST;
        // A range holds no NaN and no infinity.
        let time = |t: &f32| (0.0..=LONGEST).contains(t);
        let envelope = |e: &Envelope| {
            [e.attack, e.decay, e.release].iter().all(time) && (0.0..=1.0).contains(&e.sustain)
        };
        match self {
            Source::Samples(s) if s.rate == 0 => Some("samples have a rate above zero"),
            Source::Samples(s) if s.frames() == 0 => Some("samples hold one frame or more"),
            Source::Samples(s) if s.stereo && s.data.len() % 2 == 1 => {
                Some("stereo samples hold a left and a right for each frame")
            }
            Source::Samples(s) if s.frames() >= 1 << 31 => {
                Some("samples hold fewer than 2^31 frames")
            }
            Source::Oscillator(o) if !(o.hz.is_finite() && o.hz > 0.0) => {
                Some("an oscillator's frequency is finite and above zero")
            }
            Source::Oscillator(Oscillator { seconds: s, .. })
            | Source::Noise(Noise { seconds: s, .. })
                if !seconds(*s) =>
            {
                Some("a sound lasts more than zero seconds and at most 300")
            }
            Source::Oscillator(Oscillator { envelope: e, .. })
            | Source::Noise(Noise { envelope: e, .. })
                if !envelope(e) =>
            {
                Some("an envelope's times are from 0 to 300 seconds and its sustain from 0 to 1")
            }
            _ => None,
        }
    }
}
