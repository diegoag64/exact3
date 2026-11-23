//! `advance` allocates nothing in a steady tick: a counting allocator, in a binary of
//! its own so no other test allocates while it counts.

mod common;

use exact_game_clips::{advance, advance_into, Clip, Crossed, Library, Mode};
use exact_game_core::World;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};

struct Counting;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call is passed to the system allocator unchanged; the counter is
// an atomic and allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        System.realloc(ptr, layout, size)
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// How many times a tick of `advance` allocated, over 1,000 ticks of eight looping
/// runs that cross markers, after the first.
fn allocations(advance: &mut dyn FnMut(&World, &mut Vec<Crossed>)) -> Result<u64, String> {
    let clip = Clip::build("loop", 4)
        .marker(0, "a")
        .marker(2, "b")
        .finish();
    let library = Library::new(vec![clip.unwrap()], vec![]).unwrap();
    let mut sim = common::sim(common::Args {
        scene: common::Scene::Empty,
        ..Default::default()
    });
    sim.edit(|w| {
        w.insert_resource(library);
        for _ in 0..8 {
            w.spawn(common::playing(
                "loop",
                Mode::Loop,
                exact_game_clips::ONE * 3 / 2,
                0,
            ));
        }
    });
    let (mut counts, mut out, mut crossed) = (Vec::with_capacity(1_000), Vec::new(), 0);
    for _ in 0..1_000 {
        sim.edit(|w| {
            out.clear();
            let before = ALLOCATIONS.load(Ordering::Relaxed);
            advance(w, &mut out);
            counts.push(ALLOCATIONS.load(Ordering::Relaxed) - before);
            crossed += out.len();
        });
    }
    ensure!(crossed > 1_000, "{crossed} markers crossed");
    let after_first: u64 = counts[1..].iter().sum();
    ensure!(
        after_first == 0,
        "{after_first} allocations after the first tick"
    );
    Ok(after_first)
}

#[test]
fn a_steady_tick_of_advance_allocates_nothing() {
    allocations(&mut |w, out| advance_into(w, out)).unwrap();
    // The convenience that returns a vector of its own allocates it: refused.
    let refused = allocations(&mut |w, out| out.extend(advance(w))).unwrap_err();
    println!("refused: {refused}");
    assert!(
        refused.contains("allocations after the first tick"),
        "{refused}"
    );
}
