//! The two measurements of the engine's storage (LLP 1183 §8): what a join costs
//! against packed arrays, and what a tick's page copies cost when a capture is held.
//!
//! Each prints counts beside times. The counts are the laws (LLP 1177.010 W10):
//! what the workload must cost, computed from the workload itself, and held equal to
//! the engine's counters by this crate's tests at both sizes. A release build has no
//! counters, so its table prints the law's side. The times are read on one machine.

pub mod copies;
pub mod hier;
pub mod joins;

/// The sizes both measurements run at.
pub const SIZES: [u32; 2] = [25_000, 200_000];

/// A fixed scramble of an index: which rows match, or move, "at random".
pub fn scramble(i: u32) -> u32 {
    let mut x = (i as u64 ^ 0x9e37_79b9_7f4a_7c15).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 29;
    (x.wrapping_mul(0x94d0_49bb_1331_11eb) >> 32) as u32
}

/// The least time of several runs of `run`, in nanoseconds.
#[cfg(not(target_arch = "wasm32"))]
pub fn least(runs: u32, mut run: impl FnMut()) -> f64 {
    let once = |run: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        run();
        start.elapsed().as_nanos() as f64
    };
    (0..runs)
        .map(|_| once(&mut run))
        .fold(f64::INFINITY, f64::min)
}
