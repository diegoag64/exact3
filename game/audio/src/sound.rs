//! The sounds and buses a game registers.

use crate::refusal::{self, raise};
use crate::{BusId, Fault, Refused, SoundId};
use exact_game_core::data::{DecodeError, Reader, Writer};
use std::sync::Arc;

/// A game's buses and sounds, by name. The master bus is registered by `new`.
///
/// ```
/// use exact_game_audio::*;
/// let audio = Audio::new()
///     .bus("music")
///     .bus("effects")
///     .sound("thud", Source::Samples(Samples::mono(48_000, vec![0, 8_000, 0])))
///     .filter("thud", Filter::low_pass(800.0))
///     .distance("thud", Distance::Linear { reference: 1.0, max: 40.0, rolloff: 1.0 });
/// ```
#[derive(Clone, Debug)]
pub struct Audio {
    pub(crate) buses: Vec<(BusId, String)>,
    pub(crate) sounds: Vec<(SoundId, String, Source, Heard)>,
}

pub(crate) use heard::Heard;

mod heard {
    use super::{Distance, Filter};

    /// How a registered sound is heard besides its source: the filter it plays through
    /// and how its distance from the listener attenuates it.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub(crate) struct Heard {
        filter: Filter,
        distance: Distance,
        /// Its prefixes as `Audio::encode` writes them, none for a sound heard as by
        /// default.
        prefix: Vec<u8>,
    }

    impl Heard {
        /// A sound heard through a filter and by a distance model, with the prefixes
        /// that say them. A `Heard` is made here, by default or as a copy, and no
        /// other way, so every bank that holds a filter or a model, registered or
        /// decoded, came through here. It is kept a function of its own: a page whose
        /// game links it plays the mixer that filters and models distance, and any
        /// other page the one that does neither.
        #[inline(never)]
        pub(super) fn set(filter: Filter, distance: &Distance, prefix: Vec<u8>) -> Heard {
            Heard {
                filter,
                distance: *distance,
                prefix,
            }
        }

        pub(crate) fn filter(&self) -> &Filter {
            &self.filter
        }

        pub(crate) fn distance(&self) -> &Distance {
            &self.distance
        }

        pub(super) fn prefix(&self) -> &[u8] {
            &self.prefix
        }

        /// Whether the sound sets a filter or a distance model.
        pub(crate) fn is_set(&self) -> bool {
            !self.prefix.is_empty()
        }
    }
}

impl Heard {
    /// Sets a registered sound's filter and distance model, writing each prefix where
    /// it is set, so a game that sets neither links none of their encoding.
    fn register(&mut self, filter: Filter, distance: Distance) {
        let mut w = Writer::new();
        if filter != Filter::default() {
            w.u8(FILTERED);
            [filter.low_pass, filter.high_pass]
                .iter()
                .for_each(|x| w.f32(*x));
        }
        if distance != Distance::default() {
            w.u8(DISTANT);
            let (model, values) = distance.words();
            w.u8(model);
            values.iter().for_each(|x| w.f32(*x));
        }
        *self = Heard::set(filter, &distance, w.into_bytes());
    }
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
        self.sounds
            .push((id, name.into(), source, Heard::default()));
        self
    }

    /// Plays a registered sound through a filter.
    ///
    /// # Panics
    /// When the sound is not registered, or the filter is refused
    /// ([`Filter::refusal`]).
    pub fn filter(mut self, name: &str, filter: Filter) -> Audio {
        let id = SoundId::named(name);
        if let Some(why) = filter.refusal() {
            raise(refusal::sound_refused(id.0, why));
        }
        let heard = self.heard(id);
        heard.register(filter, *heard.distance());
        self
    }

    /// Attenuates a registered sound by its distance from the listener by a model.
    ///
    /// # Panics
    /// When the sound is not registered, or the model is refused
    /// ([`Distance::refusal`]).
    pub fn distance(mut self, name: &str, distance: Distance) -> Audio {
        let id = SoundId::named(name);
        if let Some(why) = distance.refusal() {
            raise(refusal::sound_refused(id.0, why));
        }
        let heard = self.heard(id);
        heard.register(*heard.filter(), distance);
        self
    }

    fn heard(&mut self, id: SoundId) -> &mut Heard {
        match self.sounds.iter_mut().find(|(known, ..)| *known == id) {
            Some((.., heard)) => heard,
            None => raise(refusal::unknown_sound(id.0)),
        }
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
        for (_, name, source, heard) in &self.sounds {
            w.str(name);
            // A sound heard as by default writes no prefix, so its bytes are as before.
            w.raw(heard.prefix());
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
        Audio::decode_with::<true>(bytes, None)
    }

    /// [`Audio::decode`] for a mixer that plays no filter and no distance model
    /// ([`crate::Mixer::plain`]), linking the decoding of neither: a sound that sets
    /// one is refused.
    pub fn decode_plain(bytes: &[u8]) -> Result<Audio, Refused> {
        Audio::decode_with::<false>(bytes, None)
    }

    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn decode_seeded(bytes: &[u8], seed: Fault) -> Result<Audio, Refused> {
        Audio::decode_with::<true>(bytes, Some(seed))
    }

    fn decode_with<const HEARD: bool>(bytes: &[u8], seed: Option<Fault>) -> Result<Audio, Refused> {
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
            let name = r.str().map_err(text)?;
            let id = SoundId::named(name);
            let (source, mut heard) = match HEARD {
                true => read_heard(&mut r, bytes).map_err(text)?,
                false => match r.u8().map_err(text)? {
                    FILTERED | DISTANT => return Err(refusal::sound_heard_plain(id.0)),
                    kind => (read_source(&mut r, kind).map_err(text)?, Heard::default()),
                },
            };
            if HEARD && cfg!(debug_assertions) && seed == Some(Fault::DecodeDropsHeard) {
                let prefix = heard.prefix().to_vec();
                heard = Heard::set(Filter::default(), &Distance::default(), prefix);
            }
            let why = source.refusal();
            let why = match HEARD {
                true => why
                    .or(heard.filter().refusal())
                    .or(heard.distance().refusal()),
                false => why,
            };
            match why {
                _ if audio.sound_name(id).is_some() => return Err(refusal::sound_twice(id.0)),
                Some(why) => return Err(refusal::sound_refused(id.0, why)),
                None => audio = audio.sound(name, source),
            }
            *audio.heard(id) = heard;
        }
        r.finish().map_err(text)?;
        Ok(audio)
    }

    /// The sounds, in the order they were registered.
    pub fn sounds(&self) -> impl Iterator<Item = (SoundId, &str)> {
        self.sounds
            .iter()
            .map(|(id, name, ..)| (*id, name.as_str()))
    }

    /// A sound's name, if it is registered.
    pub fn sound_name(&self, id: SoundId) -> Option<&str> {
        let found = self.sounds.iter().find(|(known, ..)| *known == id);
        found.map(|(_, name, ..)| name.as_str())
    }
}

/// The prefixes a sound may have before its kind: a filter, then a distance model.
const FILTERED: u8 = 6;
const DISTANT: u8 = 7;

/// A sound's source and how it is heard: its prefixes, each at most once and in
/// order, then its kind and its fields.
fn read_heard(r: &mut Reader, bytes: &[u8]) -> Result<(Source, Heard), DecodeError> {
    let (mut filter, mut distance, start) = (Filter::default(), Distance::default(), r.position());
    let mut kind = r.u8()?;
    if kind == FILTERED {
        let [low_pass, high_pass] = [(); 2].map(|_| r.f32());
        let (low_pass, high_pass) = (low_pass?, high_pass?);
        filter = Filter {
            low_pass,
            high_pass,
        };
        kind = r.u8()?;
    }
    if kind == DISTANT {
        let (at, model) = (r.position(), r.u8()?);
        let [a, b, c] = [(); 3].map(|_| r.f32());
        distance = Distance::from_words(model, [a?, b?, c?]).ok_or(DecodeError::Invalid {
            at,
            what: "a distance model",
        })?;
        kind = r.u8()?;
    }
    // The prefixes as they came, so the sounds encode to the bytes they decoded from.
    let heard = Heard::set(filter, &distance, bytes[start..r.position() - 1].to_vec());
    Ok((read_source(r, kind)?, heard))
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

/// A one-pole low-pass and a one-pole high-pass in series, through which a sound
/// plays (LLP 1183.000 F2). Each is its resistor-capacitor circuit sampled at the
/// mixer's rate, so its coefficient is reached by the four exact operations alone:
/// with `w = 2π · hz / rate` for its cutoff, the low-pass is
/// `y ← y + w / (1 + w) · (x − y)` and the high-pass, after it,
/// `y ← ((y + x) − x′) / (1 + w)`, `x′` its input a sample before. A cutoff of zero
/// is no pole: the default passes the sound unchanged. Each channel is filtered
/// alone, from rest at the sound's first sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Filter {
    /// Hz above which the sound falls away by 6 dB an octave; zero for none.
    pub low_pass: f32,
    /// Hz below which the sound falls away by 6 dB an octave; zero for none.
    pub high_pass: f32,
}

impl Filter {
    /// A low-pass alone.
    pub fn low_pass(hz: f32) -> Filter {
        Filter {
            low_pass: hz,
            high_pass: 0.0,
        }
    }

    /// A high-pass alone.
    pub fn high_pass(hz: f32) -> Filter {
        Filter {
            low_pass: 0.0,
            high_pass: hz,
        }
    }

    /// Why the filter cannot be played, if it cannot.
    pub fn refusal(&self) -> Option<&'static str> {
        let hz = |f: f32| (0.0..=1.0e6).contains(&f);
        let fine = hz(self.low_pass) && hz(self.high_pass);
        (!fine).then_some("a filter's cutoffs are from 0 to 10^6 Hz")
    }
}

/// How a placed sound falls away with its distance `d` from the listener, in world
/// units: the three models of Web Audio's `PannerNode`, evaluated in this order of
/// operations with the engine's math. A sound heard without a place is not
/// attenuated. The default, the inverse from one unit with a rolloff of one, is
/// `1 / max(d, 1)`, to the bit, at every distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Distance {
    /// `reference / (reference + rolloff · (max(d, reference) − reference))`.
    Inverse { reference: f32, rolloff: f32 },
    /// `1 − rolloff · (min(max(d, reference), max) − reference) / (max − reference)`:
    /// silent from `max` on when the rolloff is one.
    Linear {
        reference: f32,
        max: f32,
        rolloff: f32,
    },
    /// `(max(d, reference) / reference)^−rolloff`, as `2^(−rolloff · log2 x)` by the
    /// four exact operations alone in `f64` ([`falloff`]): within 10^−6 of the true
    /// power.
    Exponential { reference: f32, rolloff: f32 },
}

impl Default for Distance {
    fn default() -> Distance {
        Distance::Inverse {
            reference: 1.0,
            rolloff: 1.0,
        }
    }
}

impl Distance {
    /// Why the model cannot be played, if it cannot.
    pub fn refusal(&self) -> Option<&'static str> {
        // A range holds no NaN and no infinity.
        let units = |x: &f32| (0.0..=1.0e9).contains(x);
        let (fine, why) = match *self {
            Distance::Inverse { reference, rolloff }
            | Distance::Exponential { reference, rolloff } => (
                units(&reference) && reference > 0.0 && units(&rolloff),
                "an inverse or exponential model's values are from 0 to 10^9, its reference above 0",
            ),
            Distance::Linear {
                reference,
                max,
                rolloff,
            } => (
                units(&reference)
                    && units(&max)
                    && reference < max
                    && (0.0..=1.0).contains(&rolloff),
                "a linear model's values are from 0 to 10^9, its max above its reference, its rolloff at most 1",
            ),
        };
        (!fine).then_some(why)
    }

    /// The gain at a finite distance from the listener, zero or more.
    pub fn gain(&self, d: f32) -> f32 {
        match *self {
            // The formula rounds apart from this past 2^24.
            _ if *self == Distance::default() => 1.0 / d.max(1.0),
            Distance::Inverse { reference, rolloff } => {
                reference / (reference + rolloff * (d.max(reference) - reference))
            }
            Distance::Linear {
                reference,
                max,
                rolloff,
            } => 1.0 - rolloff * (d.max(reference).min(max) - reference) / (max - reference),
            Distance::Exponential { reference, rolloff } => {
                falloff(d.max(reference) as f64 / reference as f64, rolloff)
            }
        }
    }

    /// [`Distance::gain`] broken by a seeded failure of a distance model.
    #[cfg(debug_assertions)]
    pub(crate) fn seeded(&self, d: f32, seed: Fault) -> f32 {
        match (seed, *self) {
            (Fault::DistanceDefault, _) => Distance::default().gain(d),
            (
                Fault::LinearUnclamped,
                Distance::Linear {
                    reference,
                    max,
                    rolloff,
                },
            ) => 1.0 - rolloff * (d.max(reference) - reference) / (max - reference),
            (Fault::DefaultByFormula, Distance::Inverse { reference, rolloff }) => {
                reference / (reference + rolloff * (d.max(reference) - reference))
            }
            (Fault::RatioInSingle, Distance::Exponential { reference, rolloff }) => {
                falloff((d.max(reference) / reference) as f64, rolloff)
            }
            _ => self.gain(d),
        }
    }

    /// The model's number and its three values, as the wire carries them.
    fn words(&self) -> (u8, [f32; 3]) {
        match *self {
            Distance::Inverse { reference, rolloff } => (0, [reference, rolloff, 0.0]),
            Distance::Linear {
                reference,
                max,
                rolloff,
            } => (1, [reference, max, rolloff]),
            Distance::Exponential { reference, rolloff } => (2, [reference, rolloff, 0.0]),
        }
    }

    fn from_words(model: u8, [a, b, c]: [f32; 3]) -> Option<Distance> {
        let two = |d| (c.to_bits() == 0).then_some(d);
        match model {
            0 => two(Distance::Inverse {
                reference: a,
                rolloff: b,
            }),
            1 => Some(Distance::Linear {
                reference: a,
                max: b,
                rolloff: c,
            }),
            2 => two(Distance::Exponential {
                reference: a,
                rolloff: b,
            }),
            _ => None,
        }
    }
}

/// `x^−y` for an `x` of one or more and a `y` of zero or more, as `2^(−y · log2 x)`
/// in `f64`: `log2 x` is the exponent of `x` and an odd series to the ninth power in
/// `t = (m − 1) / (m + 1)` for its mantissa `m`, held within √½ to √2; `2^p` is a
/// power of two by its bits times `e^(f · ln 2)`, a series to the seventh power, for
/// `f` the part of `p` past its nearest integer. Silent below 2^−126.
pub(crate) fn falloff(x: f64, y: f32) -> f32 {
    let bits = x.to_bits();
    let (mut e, mut m) = (
        (bits >> 52) as i32 - 1023,
        f64::from_bits(bits & 0x000f_ffff_ffff_ffff | 0x3ff0_0000_0000_0000),
    );
    if m > std::f64::consts::SQRT_2 {
        (e, m) = (e + 1, m * 0.5);
    }
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let series = [9.0, 7.0, 5.0, 3.0, 1.0]
        .iter()
        .fold(0.0, |s, k| 1.0 / k + t2 * s);
    let log = e as f64 + t * series * (2.0 / std::f64::consts::LN_2);
    let p = -(y as f64) * log;
    if p < -126.0 {
        return 0.0;
    }
    // The nearest integer, by truncation: `p` is zero or less.
    let n = -((0.5 - p) as i64);
    let g = (p - n as f64) * std::f64::consts::LN_2;
    let r = [7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0]
        .iter()
        .fold(1.0, |r, k| 1.0 + g * r / k);
    (r * f64::from_bits(((n + 1023) as u64) << 52)) as f32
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
