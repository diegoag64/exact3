//! How a registered sound is heard besides its source: the filter it plays through
//! and the model by which its distance attenuates it.
//!
//! Each check returns what it found wrong; a `seeded_` test breaks one behaviour
//! and requires the same check to refuse it, for the stated reason.

#[macro_use]
mod common;

use common::stream;
use common::*;
use exact_game_audio::Fault as AudioFault;
use exact_game_audio::*;
use exact_game_core::math::{sqrt, Quat, Vec3};
use exact_game_core::{CueKey, Tick, Track};

/// The digest of the fixed stream's two seconds through its filters and distance
/// models (`common/stream.rs`), the same on every architecture.
/// `scripts/three-architectures` reads it from here.
const PINNED_HEARD_DIGEST: u64 = 0x686a_4f37_5328_f7fb;

/// Plays one one-shot of `sound` at tick 0, at a place or none, and renders `ticks`.
fn one_shot(
    audio: &Audio,
    sound: &str,
    place: Option<Vec3>,
    ticks: u64,
    seed: Option<AudioFault>,
) -> Result<Vec<f32>, String> {
    let mut mixer = mixer_of(RATE, audio, seed);
    let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
    let key = CueKey {
        tick: Tick(0),
        kind: PLAY.id,
        source: None,
        n: 0,
    };
    let play = Play {
        sound: SoundId::named(sound),
        bus: BusId::MASTER,
        gain: Gain::new(0.5),
        pitch: Pitch::UNITY,
        place,
    };
    let command = AudioCommand::at(Tick(0), AudioKind::Play { key, play });
    mixer.push(&stream.batch([command])).map_err(text)?;
    Ok(rendered(&mut mixer, 0..ticks)?.samples)
}

/// A bank as a page's mixer has it: encoded, and decoded again.
fn sent(audio: Audio, seed: Option<AudioFault>) -> Result<Audio, String> {
    let bytes = audio.encode();
    match seed {
        #[cfg(debug_assertions)]
        Some(seed) => Audio::decode_seeded(&bytes, seed),
        _ => Audio::decode(&bytes),
    }
    .map_err(text)
}

fn sine(hz: f32) -> Source {
    Source::Oscillator(Oscillator {
        wave: Wave::Sine,
        hz,
        seconds: 1.0,
        envelope: Envelope::default(),
    })
}

/// The root mean square of the left channel over frames `from..to`.
fn rms(samples: &[f32], from: usize, to: usize) -> f64 {
    let left = samples[from * 2..to * 2].iter().step_by(2);
    let squares: f64 = left.map(|x| *x as f64 * *x as f64).sum();
    (squares / (to - from) as f64).sqrt()
}

/// The definition's gain at `hz`: the low-pass's and the high-pass's magnitudes, from
/// their coefficients as `Filter` states them.
fn defined(filter: Filter, hz: f64) -> f64 {
    let w = |cut: f32| std::f32::consts::TAU * cut / RATE as f32;
    let cos = (std::f64::consts::TAU * hz / RATE as f64).cos();
    let mut gain = 1.0;
    if filter.low_pass > 0.0 {
        let a = (w(filter.low_pass) / (1.0 + w(filter.low_pass))) as f64;
        gain *= a / (1.0 - 2.0 * (1.0 - a) * cos + (1.0 - a) * (1.0 - a)).sqrt();
    }
    if filter.high_pass > 0.0 {
        let b = (1.0 / (1.0 + w(filter.high_pass))) as f64;
        gain *= b * (2.0 - 2.0 * cos).sqrt() / (1.0 - 2.0 * b * cos + b * b).sqrt();
    }
    gain
}

// 1. A filter's response is its definition's: a sine at each stated frequency comes
// out at the gain the definition gives, within a thousandth, once at rest, from a
// bank that crossed the wire.

/// Each filter, and the frequencies its response is read at: a quarter of a cutoff,
/// the cutoff and four times it. Every frequency divides 48 kHz, so the window
/// holds whole periods.
fn filters() -> [(Filter, [f32; 3]); 3] {
    [
        (Filter::low_pass(1_000.0), [250.0, 1_000.0, 4_000.0]),
        (Filter::high_pass(1_000.0), [250.0, 1_000.0, 4_000.0]),
        (
            Filter {
                low_pass: 4_000.0,
                high_pass: 250.0,
            },
            [250.0, 1_000.0, 8_000.0],
        ),
    ]
}

fn response(seed: Option<AudioFault>) -> Check {
    // From 0.2 s to 0.4 s: past the onset's fade and every pole's settling.
    let (from, to) = (9_600, 19_200);
    for (filter, frequencies) in filters() {
        for hz in frequencies {
            let audio = Audio::new()
                .sound("dry", sine(hz))
                .sound("wet", sine(hz))
                .filter("wet", filter);
            let audio = sent(audio, seed)?;
            let dry = one_shot(&audio, "dry", None, 30, seed)?;
            let wet = one_shot(&audio, "wet", None, 30, seed)?;
            let heard = rms(&wet, from, to) / rms(&dry, from, to);
            let wanted = defined(filter, hz as f64);
            ensure!(
                (heard / wanted - 1.0).abs() <= 1e-3,
                "{filter:?} passes {hz} Hz at {heard:.5}, where its definition gives {wanted:.5}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_filters_response_is_its_definition() {
    response(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_linear_coefficient_is_refused() {
    refused(
        response(Some(AudioFault::FilterLinear)),
        "where its definition gives",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_decoded_filter_dropped_is_refused() {
    refused(
        response(Some(AudioFault::DecodeDropsHeard)),
        "where its definition gives",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_skipped_filter_is_refused() {
    refused(
        response(Some(AudioFault::FilterSkipped)),
        "where its definition gives",
    );
}

// 2. A filter's state is the sound's: a range rendered in one call and tick by
// tick are the same bits, and each channel of two is filtered alone.

/// A filtered noise voice's first 30 ticks, rendered `step` ticks at a time.
fn noise_voice(audio: &Audio, step: u64, seed: Option<AudioFault>) -> Result<Vec<f32>, String> {
    let mut mixer = mixer_of(RATE, audio, seed);
    let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
    let voice = VoiceState {
        sound: SoundId::named("wind"),
        bus: BusId::MASTER,
        gain: Track::constant(0.5),
        pitch: Track::constant(1.0),
        place: None,
    };
    let start = AudioKind::Start {
        key: VoiceKey::Instance(1),
        voice,
    };
    mixer
        .push(&stream.batch([AudioCommand::at(Tick(0), start)]))
        .map_err(text)?;
    let mut heard = Vec::new();
    for t in (0..30).step_by(step as usize) {
        heard.extend(rendered(&mut mixer, t..t + step)?.samples);
    }
    Ok(heard)
}

fn kept(seed: Option<AudioFault>) -> Check {
    let wind = Source::Noise(Noise {
        seconds: 2.0,
        envelope: Envelope::default(),
    });
    let audio = Audio::new()
        .sound("wind", wind)
        .filter("wind", Filter::low_pass(380.0));
    let whole = noise_voice(&audio, 30, seed)?;
    let apart = noise_voice(&audio, 1, seed)?;
    ensure!(
        same_bits(&whole, &apart),
        "a filtered voice rendered tick by tick is not the voice rendered at once"
    );
    // A stereo sample whose right is silent stays silent on the right, and its left
    // is the left a mono sample of it gives.
    let period: Vec<i16> = (0..48)
        .map(|i| ((i * 1365) % 32_767 - 16_000) as i16)
        .collect();
    let left: Vec<i16> = period.iter().cycle().take(4_800).copied().collect();
    let pairs: Vec<i16> = left.iter().flat_map(|x| [*x, 0]).collect();
    let filter = Filter::low_pass(2_000.0);
    let audio = Audio::new()
        .sound("pair", Source::Samples(Samples::stereo(RATE, pairs)))
        .sound("one", Source::Samples(Samples::mono(RATE, left)))
        .filter("pair", filter)
        .filter("one", filter);
    let pair = one_shot(&audio, "pair", None, 6, seed)?;
    let one = one_shot(&audio, "one", None, 6, seed)?;
    let right_silent = pair.iter().skip(1).step_by(2).all(|x| *x == 0.0);
    let lefts = |s: &[f32]| s.iter().step_by(2).map(|x| x.to_bits()).collect::<Vec<_>>();
    ensure!(
        right_silent && lefts(&pair) == lefts(&one),
        "a stereo sample's channels are not filtered apart"
    );
    Ok(())
}

#[test]
fn a_filters_state_is_the_sounds() {
    kept(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_forgotten_state_is_refused() {
    refused(
        kept(Some(AudioFault::FilterForgets)),
        "tick by tick is not the voice rendered at once",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_channels_filtered_as_one_are_refused() {
    refused(
        kept(Some(AudioFault::FilterMonoStereo)),
        "channels are not filtered apart",
    );
}

// 3. A distance model's gain is its formula's bits, at stated distances, and the
// mixer attenuates a placed sound by its own sound's model, from a bank that crossed
// the wire.

/// Each model's formula, written apart from the crate's, in the order its
/// documentation states: the inverse and the linear to the bit, and the exponential
/// as the true power, which its gain is within 10^−6 of.
fn formula(model: Distance, d: f32) -> (f32, f32) {
    match model {
        Distance::Inverse { reference, rolloff } => {
            let gain = reference / (reference + rolloff * (d.max(reference) - reference));
            (gain, 0.0)
        }
        Distance::Linear {
            reference,
            max,
            rolloff,
        } => {
            let gain = 1.0 - rolloff * (d.max(reference).min(max) - reference) / (max - reference);
            (gain, 0.0)
        }
        Distance::Exponential { reference, rolloff } => {
            let x = d.max(reference) as f64 / reference as f64;
            (x.powf(-rolloff as f64) as f32, 1e-6)
        }
    }
}

/// Whether a gain is its formula's: the same bits, or within its stated bound, or
/// silent where the formula is about 2^−126 or less.
fn agrees(gain: f32, (formula, bound): (f32, f32)) -> bool {
    match bound {
        0.0 => gain.to_bits() == formula.to_bits(),
        _ if gain == 0.0 => formula < 2.0 * f32::MIN_POSITIVE,
        _ => (gain as f64 / formula as f64 - 1.0).abs() <= bound as f64,
    }
}

fn models() -> [Distance; 4] {
    [
        Distance::default(),
        Distance::Inverse {
            reference: 2.0,
            rolloff: 1.5,
        },
        Distance::Linear {
            reference: 1.0,
            max: 20.0,
            rolloff: 0.8,
        },
        Distance::Exponential {
            reference: 1.5,
            rolloff: 2.0,
        },
    ]
}

const DISTANCES: [f32; 8] = [0.0, 0.5, 1.0, 2.0, 3.7, 10.0, 25.0, 100.0];

/// What a sound at full level heard by a model straight ahead of the listener, at the
/// origin facing −z, renders at a distance: no pan, so each side is the gain at √½,
/// and the sample a half of it at 0.5. Returns what it renders and what its gain
/// gives at the distance the mixer measures.
fn rendered_at(model: Distance, d: f32, seed: Option<AudioFault>) -> Result<(f32, f32), String> {
    let level = Source::Samples(Samples::mono(RATE, vec![16_384; 4_800]));
    let audio = Audio::new().sound("level", level).distance("level", model);
    let audio = sent(audio, seed)?;
    let place = Vec3::new(0.0, 0.0, -d);
    let heard = one_shot(&audio, "level", Some(place), 2, seed)?;
    Ok((
        heard[200 * 2],
        0.5 * (0.5 * (model.gain(place.length()) * sqrt(0.5))),
    ))
}

fn distance(seed: Option<AudioFault>) -> Check {
    // A far distance over a tiny reference: a ratio past `f32`'s range.
    let tiny = Distance::Exponential {
        reference: 1.0e-30,
        rolloff: 0.01,
    };
    let (gain, far) = (tiny.gain(1.0e10), formula(tiny, 1.0e10));
    ensure!(
        agrees(gain, far),
        "{tiny:?} gives {gain} at 10^10, not within 10^-6 of {far:?}"
    );
    let (at, wanted) = rendered_at(tiny, 1.0e10, seed)?;
    ensure!(
        at.to_bits() == wanted.to_bits(),
        "a sound heard by {tiny:?} at 10^10 renders {at}, not {wanted}"
    );
    for model in models() {
        for d in DISTANCES {
            let gain = model.gain(d);
            ensure!(
                agrees(gain, formula(model, d)),
                "{model:?} gives {gain} at {d}, not its formula's {:?}",
                formula(model, d)
            );
            let (at, wanted) = rendered_at(model, d, seed)?;
            ensure!(
                at.to_bits() == wanted.to_bits(),
                "a sound heard by {model:?} at {d} renders {at}, not {wanted}"
            );
        }
    }
    // The exponential holds its bound for steep and shallow rolloffs, far and near.
    for rolloff in [0.0, 0.3, 1.0, 2.5, 7.0] {
        let model = Distance::Exponential {
            reference: 0.75,
            rolloff,
        };
        let mut d = 0.5f32;
        while d < 1.0e6 {
            let gain = model.gain(d);
            ensure!(
                agrees(gain, formula(model, d)),
                "{model:?} gives {gain} at {d}, not within 10^-6 of {:?}",
                formula(model, d)
            );
            d = d * 1.01 + 0.013;
        }
    }
    // The default is one over the distance from one unit, as the mixer was before it
    // had models, at every finite distance: eight of each exponent's mantissas, and
    // each value within 64 steps of 2^24, where a sum of one and the rest rounds.
    let (step, wide) = (1u32 << 23, 16_777_216f32.to_bits());
    let every = (0..255 << 23).step_by(step as usize / 8);
    for bits in every.chain(wide - 64..wide + 64) {
        let d = f32::from_bits(bits);
        let gain = Distance::default().gain(d);
        ensure!(
            gain.to_bits() == (1.0 / d.max(1.0)).to_bits(),
            "the default model gives {gain} at {d}, not 1 / max(d, 1)"
        );
    }
    for d in [16_777_215.0, 16_777_218.0, 16_777_222.0, 1.0e10] {
        let (at, wanted) = rendered_at(Distance::default(), d, seed)?;
        ensure!(
            at.to_bits() == wanted.to_bits(),
            "a sound heard by the default model at {d} renders {at}, not {wanted}"
        );
    }
    Ok(())
}

#[test]
fn a_distance_models_gain_is_its_formulas() {
    distance(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_model_unread_is_refused() {
    refused(distance(Some(AudioFault::DistanceDefault)), "renders");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_decoded_model_dropped_is_refused() {
    refused(distance(Some(AudioFault::DecodeDropsHeard)), "renders");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_linear_past_its_max_is_refused() {
    refused(distance(Some(AudioFault::LinearUnclamped)), "renders");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_default_by_the_inverses_formula_is_refused() {
    refused(
        distance(Some(AudioFault::DefaultByFormula)),
        "the default model at 16777218 renders",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_exponential_ratio_in_single_is_refused() {
    refused(
        distance(Some(AudioFault::RatioInSingle)),
        "rolloff: 0.01 } at 10^10 renders",
    );
}

// 4. A registration says its filters and models on the wire, and one with none
// says what it said before it could. That what it says is played is checks 1 and 3.

fn wire() -> Check {
    let heard = stream::heard_sounds();
    let bytes = heard.encode();
    let back = Audio::decode(&bytes).map_err(text)?;
    ensure!(
        back.encode() == bytes,
        "a heard registration does not decode to its bytes"
    );
    let plain = stream::sounds().encode();
    let digest = exact_game_core::data::fnv1a(&plain);
    ensure!(
        digest == PLAIN_BYTES,
        "the fixed registration's bytes hash to {digest:#018x}, not {PLAIN_BYTES:#018x}"
    );
    // A prefix twice, out of order, or of no model is refused, as is a cutoff past
    // its range: each by the decode, never by a panic.
    let one = Audio::new().sound("one", sine(440.0));
    let at = one.encode().len() - 25;
    let filtered = |low: f32| {
        let mut b = one.encode();
        let mut prefix = vec![6];
        prefix.extend(low.to_le_bytes());
        prefix.extend(0f32.to_le_bytes());
        b.splice(at..at, prefix);
        b
    };
    let twice = filtered(100.0);
    let twice = [&twice[..at + 9], &twice[at..]].concat();
    let plain = one.encode();
    let model = |n: u8| [&plain[..at], &[7, n], &1f32.to_le_bytes()[..], &[0; 8]].concat();
    let swapped = [&model(0)[..], &twice[at..at + 9], &plain[at..]].concat();
    for (bytes, why) in [
        (filtered(f32::NAN), "a filter's cutoffs"),
        (filtered(2.0e6), "a filter's cutoffs"),
        (twice, "the sounds' bytes are refused"),
        (
            [&model(3)[..], &plain[at..]].concat(),
            "the sounds' bytes are refused",
        ),
        (swapped, "the sounds' bytes are refused"),
    ] {
        let refused = Audio::decode(&bytes).err().map(|r| r.to_string());
        ensure!(
            refused.as_ref().is_some_and(|r| r.contains(why)),
            "hostile sounds' bytes are refused for {refused:?}, not {why}"
        );
    }
    Ok(())
}

/// The fnv1a hash of the fixed registration's bytes, as the crate wrote them before
/// it had filters or models.
const PLAIN_BYTES: u64 = 0xc1ee_0350_6448_ea2b;

#[test]
fn a_registration_says_how_its_sounds_are_heard() {
    wire().unwrap();
}

// 5. The fixed stream through its filters and models has one digest, and the same
// samples rendered tick by tick, across its rebuild.

#[test]
fn the_heard_digest_is_pinned() {
    assert_eq!(
        stream::heard_digest(),
        PINNED_HEARD_DIGEST,
        "the heard stream's digest is {:#018x}",
        stream::heard_digest()
    );
    let audio = stream::heard_sounds();
    let (mut whole, mut by_tick) = (mixer_of(RATE, &audio, None), mixer_of(RATE, &audio, None));
    whole.push(&stream::batch()).unwrap();
    by_tick.push(&stream::batch()).unwrap();
    let once = rendered(&mut whole, 0..stream::TICKS).unwrap().samples;
    let mut ticks = Vec::new();
    for t in 0..stream::TICKS {
        ticks.extend(rendered(&mut by_tick, t..t + 1).unwrap().samples);
    }
    assert!(
        same_bits(&once, &ticks),
        "rendered tick by tick, the heard stream differs from one render of it"
    );
}

/// A listener that is turned hears the same model by the same distance.
#[test]
fn a_turned_listener_hears_by_distance_alone() {
    let audio = Audio::new()
        .sound(
            "level",
            Source::Samples(Samples::mono(RATE, vec![16_384; 4_800])),
        )
        .distance("level", models()[3]);
    let mut mixer = mixer_of(RATE, &audio, None);
    let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
    let listener = AudioKind::Listener {
        position: Vec3::new(1.0, 0.0, 0.0),
        rotation: Quat::from_axis_angle(Vec3::Y, 1.0),
    };
    let key = CueKey {
        tick: Tick(0),
        kind: PLAY.id,
        source: None,
        n: 0,
    };
    let play = Play {
        sound: SoundId::named("level"),
        bus: BusId::MASTER,
        gain: Gain::UNITY,
        pitch: Pitch::UNITY,
        place: Some(Vec3::new(1.0, 0.0, -6.0)),
    };
    let commands = [
        AudioCommand::at(Tick(0), listener),
        AudioCommand::at(Tick(0), AudioKind::Play { key, play }),
    ];
    mixer.push(&stream.batch(commands)).unwrap();
    let heard = rendered(&mut mixer, 0..2).unwrap().samples;
    let gain = models()[3].gain(6.0);
    let power = heard[400] * heard[400] + heard[401] * heard[401];
    let wanted = 0.25 * gain * gain;
    assert!(
        (power / wanted - 1.0).abs() < 1e-5,
        "a turned listener hears power {power}, not {wanted}"
    );
}

// 6. Nothing is rewound. A voice that continues across a rollback goes on from the
// samples already rendered, its phase and its filter's memory as they left them, so
// it renders as the voice that was heard does. A load starts every voice again from
// rest: its phase from zero and its filter's memory empty.

/// A 1,500 Hz voice, through a 1,000 Hz low-pass when `wet`.
fn tone(wet: bool) -> Audio {
    let audio = Audio::new().sound("tone", sine(1_500.0));
    match wet {
        true => audio.filter("tone", Filter::low_pass(1_000.0)),
        false => audio,
    }
}

/// The tone's voice at a pitch, as a start or a change at a tick.
fn at_pitch(tick: u64, pitch: f32, change: bool) -> AudioCommand {
    let (key, voice) = (
        VoiceKey::Instance(1),
        VoiceState {
            sound: SoundId::named("tone"),
            bus: BusId::MASTER,
            gain: Track::constant(0.5),
            pitch: Track::constant(pitch),
            place: None,
        },
    );
    let kind = match change {
        true => AudioKind::Change { key, voice },
        false => AudioKind::Start { key, voice },
    };
    AudioCommand::at(Tick(tick), kind)
}

/// Ticks 0 to 20 of one history, each batch pushed before the tick it is given with.
fn played(
    audio: &Audio,
    batches: Vec<(u64, Vec<AudioCommand>)>,
    seed: Option<AudioFault>,
) -> Result<Vec<f32>, String> {
    let mut mixer = mixer_of(RATE, audio, seed);
    let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
    let (mut heard, mut t) = (Vec::new(), 0);
    for (before, commands) in batches {
        if before > t {
            heard.extend(rendered(&mut mixer, t..before)?.samples);
        }
        mixer.push(&stream.batch(commands)).map_err(text)?;
        t = before;
    }
    heard.extend(rendered(&mut mixer, t..20)?.samples);
    Ok(heard)
}

fn nothing_rewound(seed: Option<AudioFault>) -> Check {
    let after = (11 * TICK * 2) as usize;
    for (pitch, wet) in [(2.0, true), (2.0, false), (1.5, true), (1.5, false)] {
        let audio = tone(wet);
        // Tick 10 is rendered at a speculative pitch, and a restore to it restates
        // the voice at its own: the restated voice is late, at tick 11's first sample.
        let rolled = vec![
            (0, vec![at_pitch(0, 1.0, false)]),
            (10, vec![at_pitch(10, pitch, true)]),
            (
                11,
                vec![
                    AudioCommand::at(Tick(9), AudioKind::Rebuild),
                    at_pitch(9, 1.0, false),
                ],
            ),
        ];
        let rolled = played(&audio, rolled, seed)?;
        let heard = vec![
            (0, vec![at_pitch(0, 1.0, false)]),
            (10, vec![at_pitch(10, pitch, true)]),
            (11, vec![at_pitch(11, 1.0, true)]),
        ];
        let heard = played(&audio, heard, seed)?;
        let unbroken = played(&audio, vec![(0, vec![at_pitch(0, 1.0, false)])], seed)?;
        ensure!(
            same_bits(&rolled, &heard),
            "a voice continued across a rollback (pitch {pitch}, filtered {wet}) is not the \
             voice its rendered samples left"
        );
        // At twice the pitch the speculative tick holds whole periods, so the phase is
        // an unbroken run's; the filter's memory is not.
        let unchanged = same_bits(&rolled[after..], &unbroken[after..]);
        ensure!(
            unchanged == (pitch == 2.0 && !wet),
            "after a rollback at pitch {pitch}, filtered {wet}, the voice is {} an unbroken \
             run's",
            if unchanged { "still" } else { "not" }
        );
    }
    // A load in the middle of a tone and of a noise: once the voices before fade out,
    // those the new history starts are voices started from rest. The last tick before
    // the load plays the tone at one and a half times its pitch, 37.5 periods, so its
    // phase is half a period then and not zero; the noise's word has moved 8,000
    // times from its key's first. The tone is heard on the left alone and the noise
    // on the right alone, so each is compared by itself.
    for wet in [false, true] {
        let hiss = Source::Noise(Noise {
            seconds: 1.0,
            envelope: Envelope::default(),
        });
        let audio = tone(wet).sound("hiss", hiss);
        let voice = |key, sound, x, tick, pitch, change| {
            let (key, voice) = (
                VoiceKey::Instance(key),
                VoiceState {
                    sound: SoundId::named(sound),
                    bus: BusId::MASTER,
                    gain: Track::constant(0.5),
                    pitch: Track::constant(pitch),
                    place: Some(Vec3::new(x, 0.0, 0.0)),
                },
            );
            let kind = match change {
                true => AudioKind::Change { key, voice },
                false => AudioKind::Start { key, voice },
            };
            AudioCommand::at(Tick(tick), kind)
        };
        let tone = |tick, pitch, change| voice(1, "tone", -1.0, tick, pitch, change);
        let hiss = |tick| voice(2, "hiss", 1.0, tick, 1.0, false);
        let mut loaded = mixer_of(RATE, &audio, seed);
        let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
        let before = [tone(0, 1.0, false), hiss(0), tone(9, 1.5, true)];
        loaded.push(&stream.batch(before)).map_err(text)?;
        rendered(&mut loaded, 0..10)?;
        let mut fresh = mixer_of(RATE, &audio, seed);
        for mixer in [&mut loaded, &mut fresh] {
            let mut stream = Stream::begin(2, Tick(10), RATE, HZ);
            let batch = stream.batch([tone(10, 1.0, false), hiss(10)]);
            mixer.push(&batch).map_err(text)?;
        }
        let loaded = rendered(&mut loaded, 10..20)?.samples;
        let fresh = rendered(&mut fresh, 10..20)?.samples;
        let side = |samples: &[f32], channel: usize| -> Vec<f32> {
            let frames = samples[(FADE * 2) as usize..].chunks(2);
            frames.map(|frame| frame[channel]).collect()
        };
        ensure!(
            side(&fresh, 0).iter().any(|x| *x != 0.0) && side(&fresh, 1).iter().any(|x| *x != 0.0),
            "the tone or the noise a load starts is silent"
        );
        ensure!(
            same_bits(&side(&loaded, 0), &side(&fresh, 0)),
            "a tone a load starts again (filtered {wet}) is not the tone started from rest"
        );
        ensure!(
            same_bits(&side(&loaded, 1), &side(&fresh, 1)),
            "a noise a load starts again is not the noise started from rest"
        );
    }
    Ok(())
}

#[test]
fn nothing_is_rewound_and_a_load_starts_from_rest() {
    nothing_rewound(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rollback_that_rests_the_filter_is_refused() {
    refused(
        nothing_rewound(Some(AudioFault::RebuildRestsFilter)),
        "(pitch 2, filtered true) is not the voice its rendered samples left",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_load_that_keeps_the_filter_is_refused() {
    refused(
        nothing_rewound(Some(AudioFault::FilterOutlivesHistory)),
        "a tone a load starts again (filtered true) is not the tone started from rest",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_load_that_keeps_the_phase_is_refused() {
    refused(
        nothing_rewound(Some(AudioFault::PhaseOutlivesHistory)),
        "a tone a load starts again (filtered false) is not the tone started from rest",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_load_that_keeps_the_noise_word_is_refused() {
    refused(
        nothing_rewound(Some(AudioFault::NoiseOutlivesHistory)),
        "a noise a load starts again is not the noise started from rest",
    );
}

// 7. A bank that sets no filter and no distance model plays through the plain mixer,
// which links neither, to the bits the full one renders; one that sets either is
// refused by it.

#[test]
fn a_plain_bank_plays_the_same_through_the_plain_mixer() {
    let bytes = stream::sounds().encode();
    let plain = Audio::decode_plain(&bytes).unwrap();
    assert!(
        plain.encode() == bytes,
        "a plain bank decodes plainly to other bytes"
    );
    let mut mixer = Mixer::plain(RATE, &plain);
    mixer.push(&stream::batch()).unwrap();
    let digest = rendered(&mut mixer, 0..stream::TICKS).unwrap().digest();
    assert_eq!(
        digest,
        stream::digest(),
        "the plain mixer renders the stream to {digest:#018x}"
    );
    let refused = Audio::decode_plain(&stream::heard_sounds().encode()).err();
    let refused = refused.map(|r| r.to_string());
    assert!(
        refused
            .as_ref()
            .is_some_and(|r| r.contains("sets a filter or a distance model")),
        "a plain decode of a heard bank gives {refused:?}"
    );
}

#[test]
#[should_panic(expected = "sets a filter or a distance model, and this mixer plays neither")]
fn the_plain_mixer_refuses_a_bank_that_sets_either() {
    Mixer::plain(RATE, &stream::heard_sounds());
}
