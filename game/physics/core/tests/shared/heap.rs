//! Counts the net bytes held by an ordinary release tick after warm-up.
use super::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

#[path = "workload.rs"]
mod workload;
use workload::{edit, fixture, Load};

struct Meter;

thread_local! {
    static TICK_BYTES: Cell<Option<i64>> = const { Cell::new(None) };
}

fn charge(delta: i64) {
    let _ = TICK_BYTES.try_with(|cell| {
        if let Some(bytes) = cell.get() {
            cell.set(Some(bytes + delta));
        }
    });
}

// Every operation retains System's layout, ownership and failure semantics.
// The meter stores no state outside the thread observing its own tick.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // Safety: the allocator receives the caller's valid allocation layout.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            charge(layout.size() as i64);
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // Safety: System receives the same valid layout and provides the zeroing.
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            charge(layout.size() as i64);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // Safety: the caller's pointer and layout are still those returned by System.
        unsafe { System.dealloc(p, layout) };
        charge(-(layout.size() as i64));
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // Safety: forward the original allocation and the new requested size intact.
        let next = unsafe { System.realloc(p, layout, size) };
        if !next.is_null() {
            charge(size as i64 - layout.size() as i64);
        }
        next
    }
}

#[global_allocator]
static HEAP: Meter = Meter;

fn retained(tick: impl FnOnce()) -> (i64, Duration) {
    assert_eq!(TICK_BYTES.with(|bytes| bytes.replace(Some(0))), None);
    let start = Instant::now();
    tick();
    let bytes = TICK_BYTES.with(|bytes| bytes.replace(None)).unwrap();
    (bytes, start.elapsed())
}

fn allocation_law(seed: bool) -> bool {
    let mut agrees = true;
    for load in [Load::Pile, Load::Sleeper, Load::Churn] {
        for (n, sweep) in [(8, false), (8, true), (64, false), (64, true)] {
            let (mut sim, probe, mut movers) = fixture(load, n, sweep);
            for _ in 0..64 {
                sim.edit(|w| edit(w, load, probe, &mut movers));
                sim.step(1);
            }
            let mut peak = i64::MIN;
            let mut time = Duration::ZERO;
            for _ in 0..8 {
                sim.edit(|w| edit(w, load, probe, &mut movers));
                let mut held = None;
                let (bytes, elapsed) = retained(|| {
                    sim.step(1);
                    if seed {
                        held = Some(vec![0u8; 4096]);
                    }
                });
                std::hint::black_box(&held);
                peak = peak.max(bytes);
                time += elapsed;
            }
            agrees &= (peak > 0) == seed;
            println!("{load:?} n={n} sweep={sweep} seed={seed} peak net bytes={peak} eight ticks={time:?}");
        }
    }
    agrees
}

#[test]
fn a_warm_tick_retains_no_additional_allocation() {
    assert!(allocation_law(false));
}

#[test]
fn seeded_retention_is_refused_by_the_allocator() {
    assert!(allocation_law(true));
}
