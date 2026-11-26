#![cfg(unix)]

#[path = "schema_cost/law.rs"]
mod law;
#[path = "schema_cost/matrix.rs"]
mod matrix;
#[allow(
    dead_code,
    reason = "The shared meter also supplies the collection reader's entry points"
)]
#[path = "schema_cost/meter.rs"]
mod meter;
#[path = "schema_cost/search.rs"]
mod search;
#[path = "schema_cost/sidecar.rs"]
mod sidecar;

use std::time::Instant;

const PAGE_SIZE: u64 = 4096;
const SMALL: usize = 100;
const LARGE: usize = 16 * 1024;
const WINDOW: usize = 64;
type Key = [u8; 24];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Order {
    Sequential,
    Permuted,
}

fn key(rank: usize) -> Key {
    let mut key = [0x3c; 24];
    key[8..16].copy_from_slice(&(rank as u64).to_be_bytes());
    key
}

fn body_key(row: usize) -> Key {
    key(256 * row)
}

fn value(length: usize, row: usize) -> Vec<u8> {
    vec![(row % 251) as u8 + 1; length]
}

fn key_order(rows: usize, order: Order) -> Vec<usize> {
    let mut ids: Vec<_> = (0..rows).collect();
    if matches!(order, Order::Permuted) {
        // Use the collection reading's fixed SplitMix64 permutation.
        let mut state = 0x6e33_90c2_75a1_de5b_u64;
        for index in (1..ids.len()).rev() {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mixed = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            let random = mixed ^ (mixed >> 31);
            ids.swap(index, (random % (index as u64 + 1)) as usize);
        }
    }
    ids
}

fn scattered(rows: usize) -> Vec<usize> {
    (0..WINDOW)
        .map(|i| {
            // One position in each equal-width stratum, half with large bodies.
            let stratum = (2 * i + 1) * rows / (2 * WINDOW);
            (stratum & !1) + (i % 2)
        })
        .collect()
}

// The shared read meter's collection entry points use this output record.
#[allow(dead_code)]
#[derive(Clone, Copy, Default)]
struct Io {
    calls: u64,
    bytes: u64,
    wal_calls: u64,
    wal_bytes: u64,
    lengths: u64,
    index: u64,
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}
