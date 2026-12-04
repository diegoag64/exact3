//! Deterministic physical-modal impact audio synthesis (LLP 1183.016 V3).
//!
//! Synthesizes natural, zero-sample percussive impacts using damped 2-pole
//! resonant modes whose frequencies scale inversely with object size (cutting a
//! rod or pot in half raises its resonant pitch). Uses `exact_game_core::math`
//! exclusively so samples are bit-identical across architectures and render
//! directly through [`crate::Mixer`].

use crate::Samples;
use exact_game_core::math::{exp, sin_cos};

/// One resonant vibrational mode of a solid object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModalMode {
    /// Base resonant frequency in Hz at `size_scale = 1.0`.
    pub freq_hz: f32,
    /// Exponential amplitude decay time constant in seconds.
    pub decay_s: f32,
    /// Relative mode excitation gain.
    pub gain: f32,
}

/// Built-in physical material resonance presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialProfile {
    Terracotta,
    Wood,
    Stone,
    Glass,
    Metal,
}

impl MaterialProfile {
    /// Returns the resonant mode bank for this material at `size_scale = 1.0`.
    pub const fn modes(self) -> &'static [ModalMode] {
        match self {
            Self::Terracotta => &[
                ModalMode {
                    freq_hz: 310.0,
                    decay_s: 0.055,
                    gain: 0.55,
                },
                ModalMode {
                    freq_hz: 685.0,
                    decay_s: 0.038,
                    gain: 0.35,
                },
                ModalMode {
                    freq_hz: 1180.0,
                    decay_s: 0.022,
                    gain: 0.22,
                },
                ModalMode {
                    freq_hz: 1940.0,
                    decay_s: 0.014,
                    gain: 0.12,
                },
            ],
            Self::Wood => &[
                ModalMode {
                    freq_hz: 220.0,
                    decay_s: 0.045,
                    gain: 0.60,
                },
                ModalMode {
                    freq_hz: 510.0,
                    decay_s: 0.028,
                    gain: 0.35,
                },
                ModalMode {
                    freq_hz: 960.0,
                    decay_s: 0.015,
                    gain: 0.18,
                },
            ],
            Self::Stone => &[
                ModalMode {
                    freq_hz: 440.0,
                    decay_s: 0.040,
                    gain: 0.45,
                },
                ModalMode {
                    freq_hz: 1120.0,
                    decay_s: 0.026,
                    gain: 0.38,
                },
                ModalMode {
                    freq_hz: 2380.0,
                    decay_s: 0.016,
                    gain: 0.25,
                },
                ModalMode {
                    freq_hz: 3820.0,
                    decay_s: 0.009,
                    gain: 0.14,
                },
            ],
            Self::Glass => &[
                ModalMode {
                    freq_hz: 1240.0,
                    decay_s: 0.180,
                    gain: 0.48,
                },
                ModalMode {
                    freq_hz: 2610.0,
                    decay_s: 0.130,
                    gain: 0.34,
                },
                ModalMode {
                    freq_hz: 4190.0,
                    decay_s: 0.085,
                    gain: 0.22,
                },
                ModalMode {
                    freq_hz: 6150.0,
                    decay_s: 0.050,
                    gain: 0.12,
                },
            ],
            Self::Metal => &[
                ModalMode {
                    freq_hz: 580.0,
                    decay_s: 0.260,
                    gain: 0.46,
                },
                ModalMode {
                    freq_hz: 1590.0,
                    decay_s: 0.200,
                    gain: 0.36,
                },
                ModalMode {
                    freq_hz: 2940.0,
                    decay_s: 0.140,
                    gain: 0.25,
                },
                ModalMode {
                    freq_hz: 4710.0,
                    decay_s: 0.090,
                    gain: 0.16,
                },
            ],
        }
    }
}

/// Parameters controlling one synthesized modal impact.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModalImpact {
    pub material: MaterialProfile,
    /// Relative geometric size (`1.0` = nominal, `0.5` = half-size / octave higher).
    pub size_scale: f32,
    /// Normalized impact intensity in `[0.05, 1.0]`.
    pub impulse: f32,
    /// Synthesized clip duration in seconds (clamped to `[0.02, 2.0]`).
    pub duration_s: f32,
    /// Output sample rate in Hz (e.g. `48_000`).
    pub rate: u32,
}

impl ModalImpact {
    pub fn new(material: MaterialProfile, size_scale: f32, impulse: f32) -> Self {
        Self {
            material,
            size_scale,
            impulse,
            duration_s: 0.25,
            rate: 48_000,
        }
    }
}

/// Synthesizes a deterministic mono [`Samples`] clip for a physical modal impact.
///
/// Each resonant mode runs a damped 2-pole IIR resonator excited by a single
/// impulse at sample 0, normalized conservatively below `0.9` peak so mixing
/// multiple simultaneous impacts preserves headroom.
pub fn synthesize_modal_impact(params: ModalImpact) -> Samples {
    let rate = params.rate.clamp(8_000, 96_000);
    let duration_s = params.duration_s.clamp(0.02, 2.0);
    let size = params.size_scale.clamp(0.15, 8.0);
    let impulse = params.impulse.clamp(0.05, 1.0);
    let frames = ((rate as f32 * duration_s) as usize).max(16);
    let dt = 1.0 / rate as f32;
    let nyquist = rate as f32 * 0.45;
    let modes = params.material.modes();

    let mut mix = vec![0.0_f32; frames];
    for mode in modes {
        let freq = (mode.freq_hz / size).min(nyquist);
        if freq < 20.0 {
            continue;
        }
        // Smaller fragments damp slightly faster.
        let decay = (mode.decay_s * size.sqrt()).max(0.004);
        let r = exp(-dt / decay);
        let omega = 2.0 * std::f32::consts::PI * freq * dt;
        let (sin_w, cos_w) = sin_cos(omega);
        let a1 = 2.0 * r * cos_w;
        let a2 = r * r;
        // 2-pole resonator impulse response: y[n] = a1*y[n-1] - a2*y[n-2]
        // initialized so y[0] = 0, y[1] = r * sin(omega) * gain.
        let mut y1 = 0.0_f32;
        let mut y2 = 0.0_f32;
        let amp = mode.gain * impulse;
        if frames > 1 {
            y1 = r * sin_w * amp;
            mix[1] += y1;
        }
        for sample in mix.iter_mut().skip(2) {
            let y0 = a1 * y1 - a2 * y2;
            *sample += y0;
            y2 = y1;
            y1 = y0;
        }
    }

    // Apply a short 3 ms tail fade-out so the clip ends cleanly at zero.
    let fade = ((rate as usize) * 3 / 1000).min(frames / 4).max(1);
    let fade_start = frames - fade;
    for (i, sample) in mix[fade_start..].iter_mut().enumerate() {
        let t = 1.0 - (i as f32 + 1.0) / fade as f32;
        *sample *= t;
    }

    // Normalize conservatively to `0.85 * impulse` peak to avoid clipping.
    let peak = mix.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
    let target_peak = 0.85 * impulse;
    let norm = if peak > 1e-6 { target_peak / peak } else { 0.0 };

    let pcm: Vec<i16> = mix
        .into_iter()
        .map(|s| ((s * norm).clamp(-1.0, 1.0) * 32_767.0) as i16)
        .collect();
    Samples::mono(rate, pcm)
}

/// Estimates the dominant frequency in Hz from zero-crossings over the initial
/// attack window of a mono [`Samples`] buffer (useful for pitch-shift tests).
pub fn estimate_zero_crossing_hz(samples: &Samples) -> f32 {
    if samples.rate == 0 || samples.data.len() < 32 {
        return 0.0;
    }
    let window = samples.data.len().min((samples.rate / 10) as usize);
    let mut crossings = 0_u32;
    let mut prev = samples.data[0];
    for &s in &samples.data[1..window] {
        if (prev < 0 && s >= 0) || (prev > 0 && s <= 0) {
            crossings += 1;
        }
        prev = s;
    }
    let secs = window as f32 / samples.rate as f32;
    (crossings as f32 * 0.5) / secs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Audio, AudioCommand, AudioExpect, AudioFacts, AudioKind, Batch, BusId, Gain, Mixer, Pitch,
        Play, Rendered, SoundId, Source, PLAY,
    };
    use exact_game_core::{CueKey, Tick};

    #[test]
    fn all_five_materials_synthesize_cleanly_through_mixer() {
        for mat in [
            MaterialProfile::Terracotta,
            MaterialProfile::Wood,
            MaterialProfile::Stone,
            MaterialProfile::Glass,
            MaterialProfile::Metal,
        ] {
            let clip = synthesize_modal_impact(ModalImpact::new(mat, 1.0, 0.9));
            // Exact repeatability check.
            let clip2 = synthesize_modal_impact(ModalImpact::new(mat, 1.0, 0.9));
            assert_eq!(
                clip.data, clip2.data,
                "modal synthesis must be deterministic"
            );

            let bank = Audio::new().sound("hit", Source::Samples(clip));
            let mut mixer = Mixer::new(48_000, &bank);
            mixer
                .push(&Batch {
                    history: 1,
                    first: 0,
                    hz: 60,
                    rate: 48_000,
                    commands: vec![
                        AudioCommand::at(Tick(0), AudioKind::History),
                        AudioCommand::at(
                            Tick(0),
                            AudioKind::Play {
                                key: CueKey {
                                    tick: Tick(0),
                                    kind: PLAY.id,
                                    source: None,
                                    n: 0,
                                },
                                play: Play {
                                    sound: SoundId::named("hit"),
                                    bus: BusId::MASTER,
                                    gain: Gain::UNITY,
                                    pitch: Pitch::UNITY,
                                    place: None,
                                },
                            },
                        ),
                    ],
                })
                .unwrap();
            let mut rendered = Rendered::default();
            mixer.render(Tick(0)..Tick(8), 60, &mut rendered).unwrap();
            let facts = AudioFacts::from_rendered(&rendered);
            facts
                .check(&AudioExpect::clean_audible())
                .unwrap_or_else(|e| panic!("material {mat:?} failed AudioFacts: {e:?}"));
        }
    }

    #[test]
    fn cutting_object_in_half_raises_dominant_modal_pitch() {
        let full = synthesize_modal_impact(ModalImpact::new(MaterialProfile::Metal, 1.0, 0.9));
        let half = synthesize_modal_impact(ModalImpact::new(MaterialProfile::Metal, 0.5, 0.9));
        let hz_full = estimate_zero_crossing_hz(&full);
        let hz_half = estimate_zero_crossing_hz(&half);
        assert!(
            hz_half > hz_full * 1.5,
            "half-scale metal should ring substantially higher: full={hz_full} Hz, half={hz_half} Hz"
        );
    }
}
