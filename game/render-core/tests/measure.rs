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
                sim.view(&mut view, &Settings::default());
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

fn all_moving_scene(n: u32, y_order: bool) -> Sim {
    let mut sim = if y_order {
        Sim::new::<motion::Motion>(n, 1, Identity::default()).unwrap()
    } else {
        stage(n)
    };
    if let Some(rows) = std::env::var("MEASURE_PAGE_ROWS")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
    {
        sim.edit(|w| {
            let mut removed = Vec::new();
            w.query::<&Transform>().for_each_entity(|e, _| {
                if e.index % 512 >= rows {
                    removed.push(e);
                }
            });
            for e in removed {
                w.despawn(e);
            }
        });
    }
    sim.edit(|w| {
        w.query::<&mut Actor>().for_each(|mut actor| {
            actor.step = exact_game_core::math::Vec3::new(0.001, 0.0, 0.0);
            actor.until = u64::MAX;
        });
    });
    sim
}

#[test]
#[ignore = "a measurement, not a check"]
fn the_time_of_a_sync_and_of_a_frame_with_every_entity_moving() {
    let settings = Settings::default();
    let loops = std::env::var("MEASURE_LOOPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    for (cell, y_order) in [("all", false), ("all/y-x", true)] {
        if std::env::var("MEASURE_CELL")
            .ok()
            .is_some_and(|v| v != cell)
        {
            continue;
        }
        for n in [1_000u32, 64_000, 128_000] {
            if std::env::var("MEASURE_N")
                .ok()
                .is_some_and(|v| v != n.to_string())
            {
                continue;
            }
            let (mut sim, mut view) = (all_moving_scene(n, y_order), view(256, 256));
            let mut renderer = renderer(None);
            renderer.advance(&mut sim, &mut [&mut view], 2, &settings);
            let first = Instant::now();
            let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
            let first = (first.elapsed(), written(&frame));
            let (mut syncs, mut frames, mut bytes, mut poses) = (Vec::new(), Vec::new(), 0, 0);
            for _ in 0..loops {
                sim.step(1);
                sim.present(&settings);
                let before = renderer.counters();
                let start = Instant::now();
                renderer.sync(&sim, &[]);
                syncs.push(start.elapsed());
                let after = renderer.counters();
                bytes = after.bytes_uploaded - before.bytes_uploaded;
                poses = after.poses_written - before.poses_written;
                sim.view(&mut view, &settings);
                renderer.sync(&sim, &[&view]);
                let start = Instant::now();
                let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
                frames.push(start.elapsed());
                std::hint::black_box(frame);
            }
            let (sync, frame) = (median(syncs), median(frames));
            let bar_us = match (cell, n) {
                ("all", 64_000) => Some(1_000u128),
                ("all", 128_000) => Some(2_200u128),
                _ => None,
            };
            let verdict = match bar_us {
                Some(bar) if sync.as_nanos() <= bar * 1_000 => "met",
                Some(_) => "MISSED",
                None => "no bar",
            };
            eprintln!("verdict N={n} cell={cell}: sync={verdict}");
            eprintln!(
                "cell={cell}, bar sync={bar_us:?}us: N = {n}, {n} moving: sync {:?} ({bytes} bytes marked, {poses} poses written), frame {:?}; the first frame {:?} ({} bytes written)",
                sync, frame, first.0, first.1
            );
        }
    }
}
