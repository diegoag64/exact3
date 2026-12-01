//! A fixed stream of commands over two seconds, and the sounds it plays: what the
//! digest pinned in `tests/audio.rs` is of, on every architecture. It uses every
//! kind of command and every kind of source.
#![allow(dead_code)]

use exact_game_audio::*;
use exact_game_core::math::{Quat, Vec3};
use exact_game_core::{CueKey, Curve, Entity, Tick, Track};

pub const RATE: u32 = 48_000;
pub const HZ: u32 = 60;
pub const TICKS: u64 = 120;

pub fn sounds() -> Audio {
    let envelope = Envelope {
        attack: 0.01,
        decay: 0.05,
        sustain: 0.6,
        release: 0.1,
    };
    let tone = |wave, hz, seconds| {
        Source::Oscillator(Oscillator {
            wave,
            hz,
            seconds,
            envelope,
        })
    };
    let wobble = |i: i32| ((i * 97) % 2001 - 1000) as i16 * 30;
    let mono: Vec<i16> = (0..1000).map(wobble).collect();
    let stereo: Vec<i16> = (0..4000).map(|i| wobble(i / 2 + (i % 2) * 300)).collect();
    Audio::new()
        .bus("music")
        .bus("effects")
        .sound("sine", tone(Wave::Sine, 330.0, 0.5))
        .sound("square", tone(Wave::Square, 220.0, 0.4))
        .sound("saw", tone(Wave::Saw, 523.25, 0.3))
        .sound("triangle", tone(Wave::Triangle, 196.0, 0.8))
        .sound(
            "noise",
            Source::Noise(Noise {
                seconds: 0.25,
                envelope,
            }),
        )
        .sound("mono", Source::Samples(Samples::mono(22_050, mono)))
        .sound("stereo", Source::Samples(Samples::stereo(44_100, stereo)))
}

/// The same sounds, each through a filter or heard by a distance model, or both.
pub fn heard_sounds() -> Audio {
    let linear = Distance::Linear {
        reference: 0.5,
        max: 6.0,
        rolloff: 0.9,
    };
    let steep = Distance::Exponential {
        reference: 1.0,
        rolloff: 1.7,
    };
    let near = Distance::Inverse {
        reference: 2.0,
        rolloff: 3.0,
    };
    let band = Filter {
        low_pass: 3_000.0,
        high_pass: 200.0,
    };
    sounds()
        .filter("sine", Filter::high_pass(500.0))
        .filter("square", Filter::low_pass(900.0))
        .distance("square", linear)
        .distance("saw", steep)
        .filter("triangle", band)
        .distance("triangle", near)
        .filter("noise", Filter::low_pass(650.0))
        .filter("mono", Filter::low_pass(2_500.0))
        .filter("stereo", band)
        .distance("stereo", linear)
}

fn track(value: f32, target: f32, start: u64, ticks: u32) -> Track<f32> {
    Track {
        value,
        target,
        start: Tick(start),
        phase: Default::default(),
        ticks,
        curve: Curve::EaseInOut,
    }
}

pub fn commands() -> Vec<AudioCommand> {
    let at = |tick, offset, kind| AudioCommand {
        at: Tick(tick),
        offset,
        kind,
    };
    let play = |tick, n, sound, bus, gain, pitch, place| {
        let key = CueKey {
            tick: Tick(tick),
            kind: PLAY.id,
            source: None,
            n,
        };
        let play = Play {
            sound: SoundId::named(sound),
            bus: BusId::named(bus),
            gain: Gain::new(gain),
            pitch: Pitch::new(pitch),
            place,
        };
        AudioKind::Play { key, play }
    };
    let voice = |sound, bus, gain, pitch, place| VoiceState {
        sound: SoundId::named(sound),
        bus: BusId::named(bus),
        gain,
        pitch,
        place,
    };
    let entity = |index| {
        VoiceKey::Entity(Entity {
            index,
            generation: 0,
        })
    };
    let constant = Track::constant;
    let triangle = voice(
        "triangle",
        "music",
        track(0.0, 0.8, 5, 20),
        constant(1.0),
        Some(Vec3::new(1.0, 0.0, -1.0)),
    );
    let stereo = voice(
        "stereo",
        "music",
        constant(0.5),
        track(1.0, 1.3, 30, 30),
        None,
    );
    let turned = Quat::from_axis_angle(Vec3::Y, 0.3);
    let listener = |x, rotation| AudioKind::Listener {
        position: Vec3::new(x, 0.0, 0.0),
        rotation,
    };
    let left = Some(Vec3::new(-3.0, 0.0, -1.0));
    vec![
        at(0, 0, listener(0.0, turned)),
        at(2, 0, play(2, 0, "sine", "effects", 0.5, 1.0, None)),
        at(
            5,
            0,
            AudioKind::Start {
                key: entity(1),
                voice: triangle,
            },
        ),
        at(10, 0, play(10, 0, "square", "effects", 0.4, 1.0, left)),
        at(
            10,
            0,
            play(
                10,
                1,
                "saw",
                "music",
                0.3,
                1.5,
                Some(Vec3::new(2.0, 1.0, -2.0)),
            ),
        ),
        at(20, 0, play(20, 0, "noise", "effects", 0.6, 1.0, None)),
        at(25, 123, play(25, 0, "mono", "effects", 0.9, 0.75, None)),
        at(
            30,
            400,
            AudioKind::Start {
                key: VoiceKey::Instance(7),
                voice: stereo,
            },
        ),
        at(
            40,
            0,
            AudioKind::BusGain {
                bus: BusId::named("music"),
                gain: Gain::new(0.7),
            },
        ),
        at(
            50,
            0,
            AudioKind::Change {
                key: entity(1),
                voice: VoiceState {
                    pitch: constant(1.25),
                    place: Some(Vec3::new(3.0, 0.0, 0.0)),
                    ..triangle
                },
            },
        ),
        at(60, 0, listener(1.0, Quat::IDENTITY)),
        at(64, 0, play(64, 0, "stereo", "effects", 1.0, 1.0, left)),
        at(70, 0, AudioKind::Stop { key: entity(1) }),
        at(80, 0, AudioKind::Rebuild),
        at(
            80,
            0,
            AudioKind::Start {
                key: VoiceKey::Instance(7),
                voice: stereo,
            },
        ),
        at(
            85,
            0,
            AudioKind::Start {
                key: entity(2),
                voice: voice("sine", "music", constant(0.4), constant(1.0), None),
            },
        ),
        at(
            90,
            0,
            AudioKind::BusGain {
                bus: BusId::MASTER,
                gain: Gain::new(0.8),
            },
        ),
        at(95, 0, play(95, 0, "square", "music", 1.0, 2.0, None)),
        at(110, 0, AudioKind::Silence),
        at(112, 0, play(112, 0, "saw", "effects", 0.5, 0.5, None)),
    ]
}

/// The stream as the one batch of history 1, which begins at tick 0.
pub fn batch() -> Batch {
    Stream::begin(1, Tick(0), RATE, HZ).batch(commands())
}

/// The digest of the stream's two seconds, rendered in one call.
pub fn digest() -> u64 {
    digest_of(&sounds())
}

/// The digest of the stream's two seconds through its filters and distance models.
pub fn heard_digest() -> u64 {
    digest_of(&heard_sounds())
}

fn digest_of(sounds: &Audio) -> u64 {
    let mut mixer = Mixer::new(RATE, sounds);
    mixer.push(&batch()).expect("the fixed stream is taken");
    let mut out = Rendered::default();
    let rendered = mixer.render(Tick(0)..Tick(TICKS), HZ, &mut out);
    rendered.expect("the fixed stream renders");
    out.digest()
}
