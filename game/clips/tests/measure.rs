//! What sampling a cursor every tick costs, printed and not asserted:
//! `cargo test --release -p exact-game-clips --test measure -- --ignored --nocapture`.

use exact_game_clips::{Clip, Cursor, Key, Kind, Mode, ONE};
use exact_game_core::Tick;
use std::hint::black_box;
use std::time::Instant;

/// A clip of three `Number` channels over 90 ticks, keyed every 10.
fn clip() -> Clip {
    let keys = |k: f32| (0..=9).map(|i| Key::linear(i * 10, k * i as f32)).collect();
    Clip::build("measured", 90)
        .channel("x", Kind::Number, keys(1.0))
        .channel("y", Kind::Number, keys(-2.0))
        .channel("z", Kind::Number, keys(0.5))
        .finish()
        .unwrap()
}

#[test]
#[ignore = "a timing, read as pairs against another tree"]
fn a_cursor_sampled_every_tick() {
    let clip = clip();
    for (mode, rate) in [
        (Mode::Loop, ONE),
        (Mode::PingPong, 3 * ONE / 2),
        (Mode::Once, ONE),
    ] {
        let cursor = Cursor {
            start: Tick(1_000),
            rate,
            mode,
        };
        let ticks = 2_000_000u64;
        let mut best = f64::MAX;
        for _ in 0..5 {
            let began = Instant::now();
            let mut sum = 0.0f32;
            for t in 0..ticks {
                let sampled = cursor.sample(black_box(&clip), Tick(1_000 + t), black_box(0.5));
                sum += sampled.get::<f32>("y").unwrap_or(0.0);
            }
            black_box(sum);
            best = best.min(began.elapsed().as_nanos() as f64 / ticks as f64);
        }
        println!("cursor {mode:?}: {best:.2} ns a sample");
    }
}
