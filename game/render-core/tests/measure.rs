//! The CPU time of a sync and of a frame, read beside the counts the acceptance
//! check bounds. The printed sync bars apply at 64,000 records; frame is 17.5 µs.
//! Run it in a release build, with nothing else
//! building:
//!
//! `cargo test --release -p exact-game-render-core --test measure -- --ignored --nocapture`

mod common;

use common::*;
use exact_game_core::*;
use std::time::{Duration, Instant};

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

#[test]
#[ignore = "a measurement, not a check"]
fn the_time_of_a_sync_and_of_a_frame_with_one_in_a_hundred_moving() {
    let settings = Settings::default();
    for (cell, y_order, y_motion, bar) in [
        ("key", false, false, 67),
        ("y/x", true, false, 90),
        ("y/y", true, true, 160),
    ] {
        if std::env::var("MEASURE_CELL")
            .ok()
            .is_some_and(|v| v != cell)
        {
            continue;
        }
        for n in [1_000u32, 64_000] {
            if std::env::var("MEASURE_N")
                .ok()
                .is_some_and(|v| v != n.to_string())
            {
                continue;
            }
            let (mut sim, mut view) = (motion::scene(n, y_order, y_motion), view(256, 256));
            let mut renderer = renderer(None);
            renderer.advance(&mut sim, &mut [&mut view], 2, &settings);
            let first = Instant::now();
            let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
            let first = (first.elapsed(), written(&frame));
            let (mut syncs, mut frames, mut bytes) = (Vec::new(), Vec::new(), 0);
            for _ in 0..std::env::var("MEASURE_LOOPS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(30)
            {
                sim.step(1);
                sim.present(&settings);
                let before = renderer.counters().bytes_uploaded;
                let start = Instant::now();
                renderer.sync(&sim, &[]);
                syncs.push(start.elapsed());
                bytes = renderer.counters().bytes_uploaded - before;
                sim.view(&mut view);
                renderer.sync(&sim, &[&view]);
                let start = Instant::now();
                let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
                frames.push(start.elapsed());
                std::hint::black_box(frame);
            }
            let (sync, frame) = (median(syncs), median(frames));
            eprintln!(
                "verdict N={n} cell={cell}: sync={} frame={}",
                if n != 64000 {
                    "no bar"
                } else if sync.as_nanos() <= bar * 1000 {
                    "met"
                } else {
                    "MISSED"
                },
                if frame.as_nanos() <= 17500 {
                    "met"
                } else {
                    "MISSED"
                }
            );
            eprintln!(
            "cell={cell}, bar sync={bar}us at 64000, frame=17.5us: N = {n}, {} moving: sync {:?} ({bytes} bytes marked), frame {:?}; the first \
             frame {:?} ({} bytes written)",
            n / 100,
            sync,
            frame,
            first.0,
            first.1
        );
        }
    }
}
