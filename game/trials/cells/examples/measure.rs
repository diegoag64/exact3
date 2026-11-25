//! Times the step alone, a checkpoint held, natively or as wasm32-wasip1 under Bun.
//! `measure [ticks]`: every workload at 64, 128, 512 and 2,048 awake chunks, then a
//! capture and a fork among 1,024 and 8,192 chunks with eight awake.

use exact_game_cells_trial::{Workload, World};
use std::time::Instant;

fn tick_reading(workload: Workload, chunks: i32, ticks: u32) {
    let mut world = workload.build(chunks);
    for _ in 0..workload.warm() {
        world.step();
    }
    let (mut step, mut capture, mut fork) = (0u128, 0u128, 0u128);
    let mut awake = 0;
    let first = world.awake_chunks();
    for _ in 0..ticks {
        awake += world.awake_chunks();
        let start = Instant::now();
        let held = world.checkpoint();
        capture += start.elapsed().as_nanos();
        let start = Instant::now();
        world.step();
        step += start.elapsed().as_nanos();
        let start = Instant::now();
        let forked = World::fork(&held);
        fork += start.elapsed().as_nanos();
        drop(forked);
        drop(held);
    }
    let n = u128::from(ticks);
    println!(
        "tick {} chunks={chunks} awake_mean={} awake_first={first} awake_last={} step_ns={} capture_ns={} fork_ns={} rows={} save_bytes={}",
        workload.name(),
        awake / ticks as usize,
        world.awake_chunks(),
        step / n,
        capture / n,
        fork / n,
        world.committed_rows(),
        world.save().len(),
    );
}

fn resident(chunks: i32) {
    let mut world = World::new(exact_game_cells_trial::Generator::flat(
        9,
        exact_game_cells_trial::Bounds::new([0, 0], [128, chunks / 128]),
    ))
    .unwrap();
    for n in 0..chunks {
        world.set(
            [(n % 128) * 16, (n / 128) * 16],
            exact_game_cells_trial::Cell::STONE,
        );
    }
    world.set_awake_chunks(&(0..8).map(|x| [x, 0]).collect::<Vec<_>>());
    let (mut capture, mut fork) = (Vec::new(), Vec::new());
    for _ in 0..64 {
        let start = Instant::now();
        let held = world.checkpoint();
        capture.push(start.elapsed().as_nanos());
        let start = Instant::now();
        let forked = World::fork(&held);
        fork.push(start.elapsed().as_nanos());
        drop(forked);
    }
    capture.sort_unstable();
    fork.sort_unstable();
    println!(
        "resident chunks={chunks} awake=8 capture_ns={} fork_ns={} save_bytes={}",
        capture[32],
        fork[32],
        world.save().len()
    );
}

fn main() {
    let ticks = std::env::args()
        .nth(1)
        .map_or(64, |t| t.parse().expect("ticks"));
    let only = std::env::args().nth(2);
    let mut warm = Workload::Dense.build(512);
    for _ in 0..32 {
        let _held = warm.checkpoint();
        warm.step();
    }
    for workload in Workload::ALL {
        if only.as_deref().is_some_and(|o| o != workload.name()) {
            continue;
        }
        for chunks in [64, 128, 512, 2_048] {
            tick_reading(workload, chunks, ticks);
        }
    }
    for chunks in [1_024, 8_192] {
        resident(chunks);
    }
}
