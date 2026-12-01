//! Drift in a page with sound: the web fixture's world, heard. Every 600 ticks it
//! plays the same script: a blip a second, a bell at 300, a click from a moving
//! source every two seconds, a hum that starts at 60, changes pitch at 240 and stops
//! at 420, a buzz on a source that circles the listener, and a hiss at 500. The gust
//! action plays a tap. Every sound but the hiss is a smooth wave, so a click in the
//! output is the clock's. `paused` is the world's pause (LLP 1183.000 F8). Each blip
//! leaves beside a message and a cue that is not a sound, for the shell's other readers.
#![forbid(unsafe_code)]
use exact_game_audio::{self as audio, *};
use exact_game_core::math::{sin_cos, Pose, Vec3};
use exact_game_core::*;
use exact_game_drift::{Body, Drift as Base, PROPS};
use exact_game_web::{Renderer, WebGame};

#[derive(Clone, Copy, Debug, Default, Data)]
pub struct Args {
    pub bodies: u32,
    pub rest: bool,
    pub panic_at: u64,
    pub paused: bool,
}

/// The entity that hears, the hum's source and the circling source.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Ears;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Hum {
    pub pitch: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Orbit;
/// A cue that is not a sound: a flash, with each blip.
pub const FLASH: CueKind = CueKind::named("sounding.flash");
components! { saved: [Ears, Hum, Orbit], cues: [FLASH], }

pub const PERIOD: u64 = 600;
const BLIP: SoundId = SoundId::named("blip");
const BELL: SoundId = SoundId::named("bell");
const CLICK: SoundId = SoundId::named("click");
const TAP: SoundId = SoundId::named("tap");
const HUM: SoundId = SoundId::named("hum");
const BUZZ: SoundId = SoundId::named("buzz");
const HISS: SoundId = SoundId::named("hiss");

/// The sounds: oscillators, noise and a short generated sample.
pub fn sounds() -> Audio {
    let envelope = |attack, release| Envelope {
        attack,
        decay: 0.05,
        sustain: 0.7,
        release,
    };
    let tone = |wave, hz, seconds, release| {
        let envelope = envelope(0.005, release);
        Source::Oscillator(Oscillator {
            wave,
            hz,
            seconds,
            envelope,
        })
    };
    let click: Vec<i16> = (0..480)
        .map(|i| ((480 - i) * ((i * 37) % 64 - 32) * 20) as i16)
        .collect();
    Audio::new()
        .bus("effects")
        .sound("blip", tone(Wave::Sine, 880.0, 0.08, 0.02))
        .sound("bell", tone(Wave::Triangle, 440.0, 1.0, 0.5))
        .sound("tap", tone(Wave::Sine, 660.0, 0.06, 0.02))
        .sound("hum", tone(Wave::Triangle, 110.0, 1.0, 0.1))
        .sound("buzz", tone(Wave::Triangle, 220.0, 1.0, 0.1))
        .sound("click", Source::Samples(Samples::mono(24_000, click)))
        .sound(
            "hiss",
            Source::Noise(Noise {
                seconds: 0.1,
                envelope: envelope(0.01, 0.05),
            }),
        )
}

pub struct Sounding;
impl Game for Sounding {
    type Args = Args;
    fn registration() -> Registration {
        let registration = Base::registration().list(audio::list()).list(list());
        registration.pause("paused")
    }
    fn setup(w: &mut World, args: &Args) {
        let bodies = args.bodies;
        let movers = if args.rest { 0 } else { 2 };
        let base = exact_game_drift::Args {
            bodies,
            movers,
            ..Default::default()
        };
        Base::setup(w, &base);
        let bodies: Vec<_> = w
            .query::<&Body>()
            .iter()
            .map(|(e, b)| (e, b.position))
            .collect();
        for (e, p) in bodies {
            w.insert(e, Transform(at(Vec3::new(p.x, p.y, 0.))));
        }
        for [x, y] in PROPS.0 {
            w.spawn(Transform(at(Vec3::new(x, y, PROPS.1))));
        }
        w.spawn((Ears, Transform(Pose::IDENTITY)));
        w.spawn((Orbit, Transform(at(Vec3::new(4., 0., 0.)))));
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        if args.panic_at != 0 && w.tick().0 + 1 == args.panic_at {
            panic!("fixture panic at tick {}", args.panic_at);
        }
        Base::tick(w, input, &exact_game_drift::Args::default());
        let t = w.tick().0 % PERIOD;
        let orbit = w.query::<&Orbit>().iter().next().map(|(e, _)| e);
        let orbit = orbit.expect("the circling source is spawned at setup");
        let (s, c) = sin_cos(t as f32 * std::f32::consts::TAU / 120.0);
        *w.require_mut::<Transform>(orbit) = Transform(at(Vec3::new(4. * c, 0., 4. * s)));
        if t % 60 == 30 {
            audio::play(w, BLIP)
                .bus(BusId::named("effects"))
                .gain(Gain::new(0.6));
            w.emit("blip", t);
            w.cue(FLASH, None, t);
        }
        if t == 300 {
            audio::play(w, BELL).gain(Gain::new(0.5));
        }
        if t == 500 {
            audio::play(w, HISS).gain(Gain::new(0.3));
        }
        if t.is_multiple_of(120) {
            audio::play(w, CLICK).at(orbit).gain(Gain::new(0.7));
        }
        if input.player(Player(0)).pressed("gust") {
            audio::play(w, TAP).gain(Gain::new(0.6));
        }
        let hum = w.query::<&Hum>().iter().next().map(|(e, _)| e);
        match (t, hum) {
            (60, None) => drop(w.spawn((Hum { pitch: 1.0 },))),
            (240, Some(hum)) => w.require_mut::<Hum>(hum).pitch = 1.5,
            (420, Some(hum)) => drop(w.despawn(hum)),
            _ => {}
        }
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        Base::present(w, p, settings);
        p.each::<Ears>(w, |_, _, out| {
            out.look(Listener);
        });
        p.each::<Hum>(w, |_, hum, out| {
            out.look(Voice::new(HUM).gain(0.15).pitch(hum.pitch));
        });
        p.each::<Orbit>(w, |_, _, out| {
            out.look(Voice::new(BUZZ).gain(0.1));
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        Base::view(w, v);
    }
}
fn at(translation: Vec3) -> Pose {
    Pose {
        translation,
        ..Pose::IDENTITY
    }
}
/// The game's identity (LLP 1183.000 F7), which its saves carry and a load checks:
/// the number of its logic, which changes when a change makes an older save mean
/// something else. It reads no simulation content. Its page and its window give
/// this one.
pub const IDENTITY: Identity = Identity {
    logic: 0x736f_756e_6401,
    content: 0,
};
impl WebGame for Sounding {
    fn producers(r: &mut Renderer) {
        r.add(exact_game_drift::sprites());
        r.add(exact_game_drift::meshes());
    }
    fn identity() -> Identity {
        IDENTITY
    }
}
/// The sounds a game ships as bytes and decodes, from their hexadecimal text: the bank
/// check's pages export one of `tests/bank-*.hex` (`game/web/tests/banks.mjs`).
#[cfg(any(exact_sound_seed = "bank-filter", exact_sound_seed = "bank-distance"))]
fn banked(hex: &str) -> Audio {
    let digits: Vec<u8> = hex.bytes().filter(u8::is_ascii_hexdigit).collect();
    let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    let bytes: Vec<u8> = digits.chunks(2).map(byte).collect();
    Audio::decode(&bytes).expect("the bank decodes")
}
exact_game_web::export!(Sounding);
#[cfg(not(any(
    exact_sound_seed = "unhooked",
    exact_sound_seed = "bank-filter",
    exact_sound_seed = "bank-distance"
)))]
exact_game_web_sound::export!(sounds());
#[cfg(exact_sound_seed = "bank-filter")]
exact_game_web_sound::export!(banked(include_str!("../tests/bank-filter.hex")));
#[cfg(exact_sound_seed = "bank-distance")]
exact_game_web_sound::export!(banked(include_str!("../tests/bank-distance.hex")));
// The seed: a delivery that exports a test's rollback; the page build refuses it.
#[cfg(exact_sound_seed = "rollback")]
exact_game_web_sound::rollback!();
