//! One sound as the mixer plays it: a source prepared at the mixer's rate, and a
//! slot that renders it sample by sample with the engine's math.
//!
//! Every value a sample takes is a function of the sound's commands and the sample's
//! place alone, never of where a render or a segment began, so a range rendered in
//! one call and tick by tick are the same bits.
//!
//! Every sound rises from zero and falls back to it over at least the boundary fade
//! ([`fade`]): an attack or a release shorter than that, a sample's first and last
//! frames, and a cut (a silence, the end of a history, a change of sound) all take
//! that long, so no boundary clicks.

use crate::mixer::SoundKey;
use crate::sound::{Envelope, Source, Wave, LONGEST};
use crate::{Fault, VoiceKey, VoiceState};
use exact_game_core::data::Hasher;
use exact_game_core::math::{round, sin, sqrt, Quat, Vec3};
use exact_game_core::{Tick, Track};
use std::sync::Arc;

/// One in a 32-bit fraction.
const FRACTION: f64 = 4_294_967_296.0;

/// The boundary fade at a rate: a millisecond, rounded down, and a sample at least.
/// 48 samples at 48 kHz.
pub(crate) fn fade(rate: u32) -> u64 {
    (rate as u64 / 1000).max(1)
}

/// An envelope in samples at the mixer's rate, with a one-shot's length. Its attack
/// and its release last the boundary fade at least.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    attack: u64,
    decay: u64,
    sustain: f32,
    pub release: u64,
    length: u64,
}

impl Shape {
    fn new(envelope: &Envelope, seconds: f32, rate: u32, fade: u64) -> Shape {
        let samples = |s: f32| round(s * rate as f32) as u64;
        Shape {
            attack: samples(envelope.attack).max(fade),
            decay: samples(envelope.decay),
            sustain: envelope.sustain,
            release: samples(envelope.release).max(fade),
            length: samples(seconds).max(1),
        }
    }

    /// The level `n` samples after the onset, before any release.
    fn held(&self, n: u64) -> f32 {
        if n < self.attack {
            n as f32 / self.attack as f32
        } else if n - self.attack < self.decay {
            let t = (n - self.attack) as f32 / self.decay as f32;
            1.0 + (self.sustain - 1.0) * t
        } else {
            self.sustain
        }
    }
}

/// A source at the mixer's rate.
#[derive(Clone, Debug)]
pub(crate) enum Prepared {
    Samples {
        data: Arc<[i16]>,
        stereo: bool,
        frames: u64,
        /// The source's frames per output frame at unity pitch.
        ratio: f64,
        shape: Shape,
    },
    Tone {
        wave: Wave,
        hz: f32,
        shape: Shape,
    },
    Noise {
        shape: Shape,
    },
}

impl Prepared {
    pub fn new(source: &Source, rate: u32, fade: u64) -> Prepared {
        match source {
            Source::Samples(s) => Prepared::Samples {
                data: s.data.clone(),
                stereo: s.stereo,
                frames: s.frames() as u64,
                ratio: s.rate as f64 / rate as f64,
                // Samples have no envelope of their own: they rise and fall over the fade.
                shape: Shape::new(&Envelope::default(), LONGEST, rate, fade),
            },
            Source::Oscillator(o) => Prepared::Tone {
                wave: o.wave,
                hz: o.hz,
                shape: Shape::new(&o.envelope, o.seconds, rate, fade),
            },
            Source::Noise(n) => Prepared::Noise {
                shape: Shape::new(&n.envelope, n.seconds, rate, fade),
            },
        }
    }

    pub fn shape(&self) -> &Shape {
        match self {
            Prepared::Samples { shape, .. }
            | Prepared::Tone { shape, .. }
            | Prepared::Noise { shape } => shape,
        }
    }

    /// How many samples a sound plays before it ends by itself: a voice never does,
    /// and a one-shot of samples ends when its frames are spent at its pitch.
    pub fn length(&self, pitch: f32, voice: bool) -> u64 {
        match self {
            _ if voice => u64::MAX,
            Prepared::Samples { frames, ratio, .. } => {
                let frames = (*frames as u128) << 32;
                let length = crate::command::div_ceil_u64(frames, step(pitch, *ratio).max(1));
                length.min(u64::MAX as u128) as u64
            }
            Prepared::Tone { shape, .. } | Prepared::Noise { shape } => shape.length,
        }
    }
}

/// How far a source of samples moves in a sample at a pitch: in its frames, with a
/// 32-bit fraction. Zero never moves.
pub(crate) fn step(pitch: f32, ratio: f64) -> u64 {
    (pitch as f64 * ratio * FRACTION) as u64
}

/// A move from one pair of gains to what they are now, over its own length: a tick
/// of the history it began in, whatever the ticks after it are.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Ramp {
    pub from: [f32; 2],
    pub left: u32,
    pub length: u32,
}

impl Ramp {
    pub fn new(from: [f32; 2], length: u32) -> Ramp {
        let left = length;
        Ramp { from, left, length }
    }

    /// The gains for this sample: the target, or a step of the way to it from where
    /// the ramp began.
    pub fn apply(&mut self, target: [f32; 2]) -> [f32; 2] {
        if self.left == 0 {
            return target;
        }
        let k = self.left as f32 / self.length as f32;
        self.left -= 1;
        let step = |i: usize| target[i] + (self.from[i] - target[i]) * k;
        [step(0), step(1)]
    }
}

/// The gains of a sound at a place, heard from a listener: equal-power panning by
/// its direction, and an attenuation of one over its distance from one unit out. A
/// distance past `f32`'s range is too far to hear.
pub(crate) fn spatial(
    place: Option<Vec3>,
    listener: (Vec3, Quat),
    seed: Option<Fault>,
) -> [f32; 2] {
    let Some(place) = place else {
        return [1.0, 1.0];
    };
    let local = listener.1.inverse().rotate(place - listener.0);
    let distance = local.length();
    if !distance.is_finite() {
        return [0.0, 0.0];
    }
    let pan = match distance > 1e-6 {
        true => (local.x / distance).clamp(-1.0, 1.0),
        false => 0.0,
    };
    let flat = seed == Some(Fault::NoDistance);
    let level = if flat { 1.0 } else { 1.0 / distance.max(1.0) };
    // `1 + −pan` is `1 − pan`, bit for bit.
    let side = |pan: f32| level * sqrt((1.0 + pan) * 0.5);
    [side(-pan), side(pan)]
}

/// A playing sound.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slot {
    pub key: SoundKey,
    /// Zero while its key finds it; once a sound of its key replaced it, a number of
    /// its own, greater than every earlier one, so it fades out beside the new.
    pub tag: u64,
    pub sound: usize,
    pub bus: usize,
    /// The sample it began at, and the sample it began on its bus at.
    pub onset: u64,
    pub since: u64,
    /// Its span in the current render's timeline.
    pub span: usize,
    pub gain: Track<f32>,
    pub pitch: Track<f32>,
    pub place: Option<Vec3>,
    /// Its gains from where it is: left, right.
    pub pan: [f32; 2],
    /// The gains of its last sample before its envelope: where a ramp starts.
    pub last: [f32; 2],
    pub ramp: Ramp,
    /// Samples after the onset at which it was released, its level then, and how
    /// long it falls.
    pub released: Option<(u64, f32, u64)>,
    /// A voice loops its samples and holds its envelope until it is released.
    pub voice: bool,
    /// Samples it plays before it ends by itself ([`Prepared::length`]).
    pub length: u64,
    /// The read position in source frames, a 32-bit fraction below; or an
    /// oscillator's phase in the low 32 bits.
    pub position: u64,
    pub noise: u32,
    /// Restated since a rebuild began.
    pub kept: bool,
    /// The sample it ended at, in this segment.
    pub ended: Option<u64>,
}

impl Slot {
    /// A sound of a prepared source on a bus, given by their places in the mixer,
    /// starting at the sample `at` with the gains of its place.
    pub fn new(
        key: SoundKey,
        (sound, bus): (usize, usize),
        voice: &VoiceState,
        (at, length): (u64, u64),
        pan: [f32; 2],
    ) -> Slot {
        Slot {
            key,
            tag: 0,
            sound,
            bus,
            onset: at,
            since: at,
            span: 0,
            gain: voice.gain,
            pitch: voice.pitch,
            place: voice.place,
            pan,
            last: [0.0; 2],
            ramp: Ramp::default(),
            released: None,
            voice: matches!(key, SoundKey::Voice(_)),
            length,
            position: 0,
            noise: noise(key),
            kept: true,
            ended: None,
        }
    }

    /// Releases the sound `n` samples after its onset, falling from where it is to
    /// zero over `length` samples, unless it ends sooner already.
    pub fn release(&mut self, n: u64, length: u64, shape: &Shape) {
        let left = match self.released {
            Some((at, _, length)) => length.saturating_sub(n - at),
            None => self.length.saturating_sub(n),
        };
        if length < left {
            let level = self.envelope(n, shape).unwrap_or(0.0);
            self.released = Some((n, level, length));
        }
    }

    /// Its envelope `n` samples after its onset, or `None` once it has ended.
    fn envelope(&self, n: u64, shape: &Shape) -> Option<f32> {
        if let Some((at, level, length)) = self.released {
            let m = n - at;
            return (m < length).then(|| level * (length - m) as f32 / length as f32);
        }
        // A one-shot shorter than its release falls over its second half.
        let release = shape.release.min(self.length / 2).max(1);
        let off = self.length - release;
        match n {
            n if n >= self.length => None,
            n if n < off => Some(shape.held(n)),
            n => Some(shape.held(off) * (self.length - n) as f32 / release as f32),
        }
    }

    /// The next frame of its source at a pitch, left and right, or `None` once a
    /// one-shot's samples are spent.
    fn frame(&mut self, sound: &Prepared, pitch: f32, rate: u32) -> Option<(f32, f32)> {
        match sound {
            Prepared::Samples {
                data,
                stereo,
                frames,
                ratio,
                ..
            } => {
                let mut index = self.position >> 32;
                if index >= *frames {
                    if !self.voice {
                        return None;
                    }
                    self.position %= frames << 32;
                    index = self.position >> 32;
                }
                let next = match index + 1 {
                    n if n < *frames => Some(n),
                    _ if self.voice => Some(0),
                    _ => None,
                };
                let channels = 1 + *stereo as u64;
                let at = |frame: Option<u64>, channel: u64| {
                    frame.map_or(0.0, |f| {
                        data[(f * channels + channel) as usize] as f32 / 32_768.0
                    })
                };
                let fraction = (self.position & 0xffff_ffff) as f32 / FRACTION as f32;
                let mix = |channel| {
                    let a = at(Some(index), channel);
                    a + (at(next, channel) - a) * fraction
                };
                let (left, right) = (mix(0), mix(channels - 1));
                self.position = self.position.wrapping_add(step(pitch, *ratio));
                Some((left, right))
            }
            Prepared::Tone { wave, hz, .. } => {
                let hz = (hz * pitch).min(rate as f32 * 0.5);
                let step = (hz as f64 / rate as f64 * FRACTION) as u32;
                let phase = self.position as u32;
                let t = phase as f32 / FRACTION as f32;
                let dt = step as f32 / FRACTION as f32;
                let x = match wave {
                    Wave::Sine => sin(std::f32::consts::TAU * t),
                    Wave::Square => {
                        let fall = (phase.wrapping_add(1 << 31)) as f32 / FRACTION as f32;
                        let naive = if t < 0.5 { 1.0 } else { -1.0 };
                        naive + blep(t, dt) - blep(fall, dt)
                    }
                    Wave::Saw => 2.0 * t - 1.0 - blep(t, dt),
                    Wave::Triangle => 1.0 - 4.0 * (t - 0.5).abs(),
                };
                self.position = phase.wrapping_add(step) as u64;
                Some((x, x))
            }
            Prepared::Noise { .. } => {
                let mut x = self.noise;
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                self.noise = x;
                let x = (x >> 8) as f32 / 8_388_608.0 - 1.0;
                Some((x, x))
            }
        }
    }
}

/// The residual of a band-limited step at phase zero, for a phase advancing `dt` a
/// sample: what a square or a saw subtracts at each edge.
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Where a segment of samples is: its first sample, the tick it is in, where that
/// tick starts and how long it is.
pub(crate) struct Segment {
    pub first: u64,
    pub tick: u64,
    pub tick_start: u64,
    pub tick_length: u64,
    pub rate: u32,
    /// The seeded failures: a gain evaluated once, at the tick's start; a ramp
    /// between gains the envelope shaped.
    pub gain_per_tick: bool,
    pub ramp_enveloped: bool,
}

/// Adds a slot's frames into a bus's interleaved buffer. Returns the frame it ended
/// at, if it ended in the segment.
pub(crate) fn render(
    slot: &mut Slot,
    sound: &Prepared,
    out: &mut [f32],
    at: &Segment,
) -> Option<usize> {
    let tick = Tick(at.tick);
    for (f, frame) in out.chunks_exact_mut(2).enumerate() {
        let s = at.first + f as u64;
        // A frame a shift held before its tick is at the tick's start.
        let phase = s.saturating_sub(at.tick_start) as f32 / at.tick_length as f32;
        let Some(envelope) = slot.envelope(s - slot.onset, sound.shape()) else {
            return Some(f);
        };
        // A ramp moves the gains alone, and the envelope shapes what it reaches, so a
        // fade falls to zero however far a change has still to go.
        let held = if at.ramp_enveloped { envelope } else { 1.0 };
        let shaped = if at.ramp_enveloped { 1.0 } else { envelope };
        let gain_phase = if at.gain_per_tick { 0.0 } else { phase };
        let gain = slot.gain.at_fraction(tick, gain_phase) * held;
        let Some((left, right)) = slot.frame(sound, slot.pitch.at_fraction(tick, phase), at.rate)
        else {
            return Some(f);
        };
        let gains = slot.ramp.apply([gain * slot.pan[0], gain * slot.pan[1]]);
        slot.last = gains;
        frame[0] += left * gains[0] * shaped;
        frame[1] += right * gains[1] * shaped;
    }
    None
}

/// A noise generator's first state for a sound: from its key, never zero.
fn noise(key: SoundKey) -> u32 {
    let words = match key {
        SoundKey::Voice(VoiceKey::Entity(e)) => [0, e.index as u64, e.generation as u64, 0],
        SoundKey::Voice(VoiceKey::Instance(h)) => [1, h, 0, 0],
        SoundKey::OneShot(k) => {
            let source = k
                .source
                .map_or(0, |e| (e.index as u64) << 32 | e.generation as u64);
            [2, k.tick.0 ^ k.kind, source, k.n as u64]
        }
    };
    let mut hash = Hasher::new();
    words.iter().for_each(|w| hash.u64(*w));
    hash.finish() as u32 | 1
}
