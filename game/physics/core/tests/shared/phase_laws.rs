//! Release-optimized work checks for fixed-size primitives. Larger sealed
//! shapes have their own distance, vertex and region counts in the corpus.
use super::*;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Seed {
    #[default]
    None,
    Broad,
    Narrow,
    Solver,
    Sweep,
    Retain,
}

#[path = "workload.rs"]
mod workload;
use workload::{edit, fixture, Load};

/// Order is broadphase visits, part-pair tests, scalar/body solver visits,
/// and sweep scheduling, searches, distance evaluations and plane probes.
fn bound(load: Load, n: u64) -> [u64; 4] {
    let height = (2 * n + 4).ilog2() as u64 + 1;
    match load {
        Load::Pile => [256 * n + 256, 12 * n + 16, 1536 * n + 256, 256],
        Load::Sleeper => [64 + 40 * height, 8, 384, 256],
        Load::Churn => [112 * n + 192, 4 * n + 8, 384 * n + 256, 256],
    }
}

fn work_law(load: Load, seed: Seed, with_sweep: bool) -> [[bool; 5]; 2] {
    let mut refused = [[false; 5]; 2];
    for (row, n) in refused.iter_mut().zip([8, 64]) {
        let (mut sim, probe, mut movers) = fixture(load, n, with_sweep);
        for _ in 0..64 {
            sim.edit(|w| edit(w, load, probe, &mut movers));
            sim.step(1);
        }
        let (_, before) = sim.edit(reading);
        sim.edit(|w| inject(w, seed));
        let mut peak = [0; 4];
        let mut retained = before;
        let mut time = std::time::Duration::ZERO;
        for _ in 0..8 {
            sim.edit(|w| edit(w, load, probe, &mut movers));
            let start = Instant::now();
            sim.step(1);
            time += start.elapsed();
            let (counts, bytes) = sim.edit(reading);
            assert!(
                counts[..3].iter().all(|&count| count > 0) && (counts[3] > 0) == with_sweep,
                "unexercised {load:?}: {counts:?}"
            );
            for i in 0..4 {
                peak[i] = peak[i].max(counts[i]);
            }
            retained = retained.max(bytes);
        }
        let limits = bound(load, n);
        println!("{load:?} n={n} sweep={with_sweep} seed={seed:?} work={peak:?} limits={limits:?} held={before}/{retained} eight ticks={time:?}");
        for i in 0..4 {
            row[i] = peak[i] > limits[i];
        }
        row[4] = retained > before;
    }
    refused
}

#[test]
#[ignore = "phase work laws run hourly"]
fn pile_work_follows_active_contacts() {
    for sweep in [false, true] {
        assert_eq!(work_law(Load::Pile, Seed::None, sweep), [[false; 5]; 2]);
    }
}

#[test]
#[ignore = "phase work laws run hourly"]
fn one_waker_follows_its_local_contacts() {
    for sweep in [false, true] {
        assert_eq!(work_law(Load::Sleeper, Seed::None, sweep), [[false; 5]; 2]);
    }
}

#[test]
#[ignore = "phase work laws run hourly"]
fn churn_work_follows_replaced_bodies() {
    for sweep in [false, true] {
        assert_eq!(work_law(Load::Churn, Seed::None, sweep), [[false; 5]; 2]);
    }
}

#[test]
#[ignore = "negative controls for the hourly phase work laws"]
fn seeded_excess_phase_work_and_retention_are_refused() {
    for (index, load, seed) in [
        (0, Load::Sleeper, Seed::Broad),
        (1, Load::Churn, Seed::Narrow),
        (2, Load::Pile, Seed::Solver),
        (3, Load::Pile, Seed::Sweep),
        (4, Load::Churn, Seed::Retain),
    ] {
        let mut expected = [false; 5];
        expected[index] = true;
        assert_eq!(work_law(load, seed, true), [expected; 2]);
    }
}

pub(crate) fn bytes<T>(v: &Vec<T>) -> usize {
    v.capacity() * std::mem::size_of::<T>()
}
