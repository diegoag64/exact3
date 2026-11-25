//! What the example costs the CPU a tick and a frame at 1,000 and 8,000 solids,
//! all moving and all still. A reading, not a bound:
//! `cargo test --release -p exact-game-3d --test measure -- --ignored --nocapture`.
#![cfg(not(target_arch = "wasm32"))]
mod scene;

use exact_game_core::Settings;
use scene::{draw, prepare, Args};
use std::time::Instant;

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

#[test]
#[ignore]
fn the_example_costs() {
    for count in [1_000, 8_000] {
        for moving in [false, true] {
            let (mut sim, mut view, mut renderer) = prepare(Args { count, moving });
            draw(&sim, &view, &mut renderer, 1.0, true);
            let (mut ticks, mut frames) = (Vec::new(), Vec::new());
            for _ in 0..200 {
                let start = Instant::now();
                renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
                ticks.push(start.elapsed().as_secs_f64() * 1e6);
                let start = Instant::now();
                std::hint::black_box(draw(&sim, &view, &mut renderer, 0.5, false));
                frames.push(start.elapsed().as_secs_f64() * 1e6);
            }
            println!(
                "{count} solids, {}: advance {:.1} µs, frame {:.1} µs",
                if moving { "moving" } else { "still" },
                median(ticks),
                median(frames)
            );
        }
    }
}
