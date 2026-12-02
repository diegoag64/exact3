//! Counts the net bytes held by an ordinary release tick after warm-up, and by a
//! rollback window of the packed pile.
use super::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::VecDeque;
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

/// The bytes of the packed pile and its rollback window (LLP 1188 D6 step 5, D8):
/// 32 inputs keep 33 checkpoints. Every allocation live on this thread is counted
/// once, whichever of the live image and the checkpoints reach it: a page they share
/// is charged once, and a replaced page for as long as a checkpoint holds it.
struct Window {
    /// After warm-up, before the first checkpoint.
    live: i64,
    /// When the window first holds 33 checkpoints.
    full: i64,
    /// After 32 more inputs.
    later: i64,
    /// The most held at any checkpoint of the run, and the tick of that checkpoint.
    most: (i64, usize),
}

/// What a window holds that it should not.
#[derive(Clone, Copy, PartialEq)]
enum Seed {
    None,
    /// Every checkpoint: none is released.
    Unreleased,
    /// The tier's ceiling in bytes, across the one checkpoint at tick `SPIKE` and
    /// released before the next.
    Spike,
}

/// A checkpoint after the window is first full and before it has slid 32 inputs.
const SPIKE: usize = 160;

fn window(seed: Seed) -> Window {
    let mut read = Window {
        live: 0,
        full: 0,
        later: 0,
        most: (0, 0),
    };
    let held = || TICK_BYTES.with(|bytes| bytes.get()).unwrap();
    retained(|| {
        let mut sim = scene();
        let floor = sim.edit(packed_pile);
        sim.hold_confirmation();
        let mut kept = VecDeque::new();
        for tick in 0..=120 + 64 {
            if tick == 120 {
                read.live = held();
            }
            let spike =
                (seed == Seed::Spike && tick == SPIKE).then(|| vec![0u8; WINDOW_BAR as usize]);
            if tick >= 120 {
                kept.push_back(sim.checkpoint());
                if seed != Seed::Unreleased && kept.len() > 33 {
                    kept.pop_front();
                }
                if held() > read.most.0 {
                    read.most = (held(), tick);
                }
            }
            match tick {
                152 => read.full = held(),
                184 => read.later = held(),
                _ => {}
            }
            drop(std::hint::black_box(spike));
            sim.edit(|w| pile_floor(w, floor, tick));
            sim.step(1);
        }
    });
    println!(
        "live {} B, full window {} B ({} B a tick), 32 inputs later {} B, most {} B at tick {}",
        read.live,
        read.full,
        (read.full - read.live) / 32,
        read.later,
        read.most.0,
        read.most.1
    );
    read
}

/// The window is within the tier's bar at every checkpoint of the run, and one slid
/// 32 inputs on holds at most a tick's copies more: it released what it replaced.
fn window_law(read: &Window) -> bool {
    read.most.0 <= WINDOW_BAR && read.later - read.full <= TICK_BAR
}

#[test]
#[cfg_attr(debug_assertions, ignore = "release fixture")]
fn a_rollback_window_of_the_packed_pile_stays_within_its_bar() {
    let read = window(Seed::None);
    assert!(window_law(&read));
    // The count sees the window: 33 checkpoints hold more than the live image.
    assert!(read.full > read.live);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "release fixture")]
fn seeded_unreleased_rollback_window_is_refused() {
    assert!(!window_law(&window(Seed::Unreleased)));
}

/// Both ends of the slide read as the unseeded window's: only a reading at the
/// checkpoint between them sees the bytes.
#[test]
#[cfg_attr(debug_assertions, ignore = "release fixture")]
fn seeded_bytes_held_across_one_checkpoint_of_the_slide_are_refused() {
    let (read, clean) = (window(Seed::Spike), window(Seed::None));
    assert_eq!((read.full, read.later), (clean.full, clean.later));
    assert!(!window_law(&read));
    assert_eq!(read.most.1, SPIKE);
}

/// The scattered fixture (LLP 1188 D6 steps 4 and 5): 4,096 densely allocated impulse
/// slots on eight hot pages, `spread` impulses changed on each page at every input,
/// and a window of 33 snapshots. Returns the bytes the window holds above the live map.
/// The ceilings are the optimized build's: a development page carries its counters.
fn scattered(spread: u32, rebuild: bool) -> i64 {
    let key = |slot| ManifoldKey {
        high: EntityKey {
            index: 1,
            generation: 0,
        },
        low_subshape: slot,
        ..Default::default()
    };
    let held = || TICK_BYTES.with(|bytes| bytes.get()).unwrap();
    let mut above = 0;
    retained(|| {
        let mut map = exact_game_core::PagedMap::new();
        for slot in 0..4096 {
            map.insert(key(slot), hot(0.));
        }
        let live = held();
        let mut kept = VecDeque::new();
        for input in 1..=64 {
            kept.push_back(map.clone());
            if kept.len() > 33 {
                kept.pop_front();
            }
            if rebuild {
                // Seed: a handful of replacements rebuilds the whole map.
                let mut fresh = exact_game_core::PagedMap::new();
                for (key, value) in map.iter() {
                    fresh.insert(*key, *value);
                }
                map = fresh;
            }
            for page in 0..8 {
                for row in 0..spread {
                    map.insert(key(page * 512 + row * 8), hot(input as f32));
                }
            }
        }
        above = held() - live;
    });
    println!("scattered spread={spread} rebuild={rebuild}: {above} B above the live map");
    above
}

#[test]
#[cfg_attr(debug_assertions, ignore = "release fixture")]
fn a_window_of_scattered_impulses_retains_its_eight_hot_pages_an_input() {
    let one = scattered(1, false);
    assert!(0 < one && one <= SCATTERED_BAR, "{one}");
    // 64 impulses over the same eight pages copy the same eight pages.
    assert_eq!(scattered(8, false), one);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "release fixture")]
fn seeded_map_rebuild_exceeds_the_scattered_bar() {
    assert!(scattered(1, true) > SCATTERED_BAR);
}
