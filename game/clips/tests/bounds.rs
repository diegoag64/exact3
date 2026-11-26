//! Clips, springs and cursors at their boundaries: the first and last key, a time
//! before a start, a distance past 2^64 sixty-fourths of a tick, and counts an `f32`
//! cannot tell apart.

use exact_game_clips::{
    sample, Clip, ClipId, Cursor, Fading, Key, Kind, Library, Mode, Playing, Spring, ONE,
};
use exact_game_core::{Curve, Tick};

/// A clip of one `Number` channel `x` rising linearly from 0 to its length.
fn ramp(name: &str, length: u32) -> Clip {
    let keys = vec![Key::linear(0, 0f32), Key::linear(length, length as f32)];
    Clip::build(name, length)
        .channel("x", Kind::Number, keys)
        .finish()
        .unwrap()
}

fn x(sampled: exact_game_clips::Sampled<'_>) -> f32 {
    sampled.get::<f32>("x").unwrap()
}

/// The one place `from` occurs in `bytes`, replaced by `to`.
fn patched(bytes: &[u8], from: [u8; 4], to: [u8; 4]) -> Vec<u8> {
    let at: Vec<usize> = (0..bytes.len() - 3)
        .filter(|&i| bytes[i..i + 4] == from)
        .collect();
    assert_eq!(at.len(), 1, "{from:?} occurs once in the encoding");
    let mut out = bytes.to_vec();
    out[at[0]..at[0] + 4].copy_from_slice(&to);
    out
}

// ---- A cubic key whose next key is not later ----

#[test]
fn a_cubic_key_before_an_earlier_one_is_refused() {
    let keys = vec![Key::cubic(1, 0f32, 0f32, 0f32), Key::linear(0, 1f32)];
    let refused = Clip::build("a", 2)
        .channel("x", Kind::Number, keys)
        .finish();
    let e = refused
        .expect_err("descending keys are refused")
        .to_string();
    assert!(e.contains("increasing ticks"), "{e}");
    let keys = vec![Key::cubic(1, 0f32, 0f32, 0f32), Key::linear(1, 1f32)];
    let refused = Clip::build("a", 2)
        .channel("x", Kind::Number, keys)
        .finish();
    let e = refused.expect_err("equal keys are refused").to_string();
    assert!(e.contains("increasing ticks"), "{e}");
}

#[test]
fn a_decoded_cubic_key_before_an_earlier_one_is_refused() {
    let keys = vec![
        Key::cubic(0x1234, 0f32, 0f32, 0f32),
        Key::linear(0x5678, 1f32),
    ];
    let clip = Clip::build("a", 0x7000)
        .channel("x", Kind::Number, keys)
        .finish()
        .unwrap();
    let (later, earlier) = (0x5678u32.to_le_bytes(), 0x1000u32.to_le_bytes());
    let bytes = exact_game_core::data::encode(&clip);
    let broken = patched(&bytes, later, earlier);
    assert!(exact_game_core::data::decode::<Clip>(&broken).is_err());
    let library = Library::new(vec![clip], vec![]).unwrap();
    let bytes = exact_game_core::data::encode(&library);
    let broken = patched(&bytes, later, earlier);
    assert!(exact_game_core::data::decode::<Library>(&broken).is_err());
}

// ---- A spring before and at its anchor ----

const SPRING: Spring = Spring {
    value: 1.0,
    velocity: 0.0,
    target: 0.0,
    start: Tick(10),
    phase: 0.0,
    stiffness: 1.0,
    damping: 0.0,
    mass: 1.0,
};

#[test]
fn a_spring_before_its_start_is_its_start() {
    assert_eq!(SPRING.at(Tick(9), 0.5, 1), (1.0, 0.0));
    assert_eq!(SPRING.at(Tick(0), 0.99, 1), (1.0, 0.0));
    let later = Spring {
        phase: 0.5,
        ..SPRING
    };
    assert_eq!(later.at(Tick(9), 0.75, 1), (1.0, 0.0));
    assert_eq!(later.at(Tick(10), 0.25, 1), (1.0, 0.0));
    let moving = Spring {
        velocity: -3.0,
        damping: 0.5,
        ..SPRING
    };
    assert_eq!(moving.at(Tick(9), 0.5, 60), (1.0, -3.0));
    // After its start it moves.
    assert_ne!(SPRING.at(Tick(10), 0.5, 1), (1.0, 0.0));
}

#[test]
fn a_spring_at_its_anchor_holds_its_value_whatever_its_target() {
    for target in [1e20f32, -3e30, 0.0, 7.5] {
        let far = Spring { target, ..SPRING };
        far.check(1).unwrap();
        assert_eq!(far.at(Tick(10), 0.0, 1), (1.0, 0.0), "target {target}");
        let phased = Spring { phase: 0.5, ..far };
        assert_eq!(phased.at(Tick(10), 0.5, 1), (1.0, 0.0), "target {target}");
    }
}

#[test]
fn a_cursor_before_its_start_shows_its_start() {
    let clip = ramp("a", 10);
    let cursor = Cursor::new(Tick(10));
    assert_eq!(x(cursor.sample(&clip, Tick(9), 0.5)), 0.0);
    assert_eq!(x(cursor.sample(&clip, Tick(0), 0.99)), 0.0);
    let back = Cursor {
        rate: -ONE,
        ..cursor
    };
    assert_eq!(x(back.sample(&clip, Tick(9), 0.5)), 10.0);
    // From its start it moves.
    assert_eq!(x(cursor.sample(&clip, Tick(10), 0.5)), 0.5);
}

// ---- A cursor's distance past 2^64 ----

/// A tick whose distance from zero, in 16.16 fixed point, is 2^64.
const FAR: Tick = Tick(1 << 48);

#[test]
fn a_once_cursor_far_past_its_end_shows_its_end() {
    let clip = ramp("a", 1);
    let once = Cursor {
        start: Tick(0),
        rate: ONE,
        mode: Mode::Once,
    };
    assert_eq!(x(once.sample(&clip, FAR, 0.0)), 1.0);
    assert_eq!(x(once.sample(&clip, Tick(u64::MAX), 0.5)), 1.0);
    let fast = Cursor {
        rate: i32::MAX,
        ..once
    };
    assert_eq!(x(fast.sample(&clip, Tick(1 << 40), 0.0)), 1.0);
    let back = Cursor { rate: -ONE, ..once };
    assert_eq!(x(back.sample(&clip, FAR, 0.0)), 0.0);
}

/// A loop and a ping-pong far along are where the same run is at a nearby tick of
/// the same place in its period.
#[test]
fn a_looping_cursor_far_along_is_where_its_period_puts_it() {
    let clip = ramp("a", 3);
    // 2^48 is 1 more than a multiple of 3, and 4 more than a multiple of 6.
    for (mode, near) in [(Mode::Loop, 4), (Mode::PingPong, 4)] {
        let cursor = Cursor {
            start: Tick(0),
            rate: ONE,
            mode,
        };
        for (far, near) in [(FAR, Tick(near)), (Tick(FAR.0 + 1), Tick(near + 1))] {
            let (a, b) = (
                cursor.sample(&clip, far, 0.25),
                cursor.sample(&clip, near, 0.25),
            );
            assert_eq!(x(a), x(b), "{mode:?} at {far:?}");
        }
    }
}

/// Either side of the tick where a cursor's distance leaves 64 bits (2^48 ticks at
/// one tick a tick, 2^47 at two), it is where its period puts it, as near its start.
#[test]
fn a_cursor_is_where_its_period_puts_it_either_side_of_64_bits() {
    let length = 5u64;
    let clip = ramp("a", length as u32);
    for mode in [Mode::Loop, Mode::PingPong, Mode::Once] {
        for (rate, edge) in [(ONE, 1u64 << 48), (2 * ONE, 1 << 47)] {
            let cursor = Cursor {
                start: Tick(0),
                rate,
                mode,
            };
            for far in [edge - 1, edge, edge + 1] {
                let near = far % (2 * length) + 2 * length;
                let near = match mode {
                    Mode::Once => 4 * length,
                    _ => near,
                };
                let (a, b) = (
                    cursor.sample(&clip, Tick(far), 0.25),
                    cursor.sample(&clip, Tick(near), 0.25),
                );
                assert_eq!(x(a), x(b), "{mode:?} at {rate} a tick, tick {far}");
            }
        }
    }
}

#[test]
fn a_cursor_far_along_crosses_the_markers_it_crosses_near_its_start() {
    let clip = Clip::build("m", 3)
        .channel("x", Kind::Number, vec![Key::linear(0, 0f32)])
        .marker(1, "one")
        .marker(2, "two")
        .finish()
        .unwrap();
    for mode in [Mode::Loop, Mode::PingPong, Mode::Once] {
        let cursor = Cursor {
            start: Tick(0),
            rate: ONE,
            mode,
        };
        let crossed = |from: Tick, to: Tick| {
            let mut out = Vec::new();
            cursor.markers(&clip, (from, 0.0), (to, 0.0), &mut out);
            out
        };
        let far = crossed(Tick(FAR.0 - 1), Tick(FAR.0 + 1));
        let near = match mode {
            Mode::Once => vec![],
            _ => crossed(Tick(3), Tick(5)),
        };
        assert_eq!(far, near, "{mode:?}");
        assert_eq!(far.is_empty(), mode == Mode::Once, "{mode:?}: {far:?}");
    }
}

// ---- A step fade before its integer deadline ----

fn fading(elapsed: u32, ticks: u32, ease: Curve) -> Fading {
    let from = Playing::new(ClipId::of("a"), Mode::Loop);
    Fading {
        from,
        elapsed,
        ticks,
        ease,
    }
}

#[test]
fn a_step_fade_holds_its_first_run_until_its_last_tick() {
    let fade = fading(16_777_216, 16_777_217, Curve::Step);
    assert!(!fade.done());
    assert_eq!(fade.weights(), [1.0, 0.0]);
    assert_eq!(
        fading(16_777_217, 16_777_217, Curve::Step).weights(),
        [0.0, 1.0]
    );
    assert_eq!(
        fading(u32::MAX - 1, u32::MAX, Curve::Step).weights(),
        [1.0, 0.0]
    );
}

#[test]
fn a_step_fade_sampled_just_before_its_end_holds_its_first_run() {
    let library = Library::new(vec![ramp("a", 10), ramp("b", 10)], vec![]).unwrap();
    let to = Playing::new(ClipId::of("b"), Mode::Loop);
    let fade = Fading {
        from: Playing::new(ClipId::of("a"), Mode::Loop),
        elapsed: 9,
        ticks: 10,
        ease: Curve::Step,
    };
    let below_one = 1.0 - f32::EPSILON / 2.0;
    assert_eq!(9.0 + below_one, 10.0, "the sum rounds to the deadline");
    let weights: Vec<f32> = fade
        .sample(&library, &to, below_one)
        .entries()
        .map(|e| e.2)
        .collect();
    assert_eq!(weights, vec![1.0, 0.0]);
    // A linear fade there is still mixed by its fraction.
    let linear = Fading {
        ease: Curve::Linear,
        ..fade
    };
    let mixed: Vec<f32> = linear
        .sample(&library, &to, 0.5)
        .entries()
        .map(|e| e.2)
        .collect();
    assert_eq!(mixed, vec![1.0 - 0.95, 0.95]);
}

/// `sample` itself is unchanged at the ends a cursor now clamps.
#[test]
fn sample_holds_its_ends() {
    let clip = ramp("a", 10);
    assert_eq!(x(sample(&clip, u32::MAX, 0.99)), 10.0);
    assert_eq!(x(sample(&clip, 0, 0.0)), 0.0);
}
