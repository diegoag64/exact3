//! `advance` allocates nothing in a steady tick: a counting allocator, in a binary of
//! its own so no other test allocates while it counts.

mod common;

#[cfg(debug_assertions)]
#[path = "common/indexed.rs"]
mod indexed_fixture;

use exact_game_clips::{advance, advance_into, Crossed, Mode};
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
    let mut sim = common::sim(common::Args {
        scene: common::Scene::Empty,
        ..Default::default()
    });
    sim.edit(|w| {
        for _ in 0..8 {
            w.spawn(common::playing(
                "idle",
                Mode::Loop,
                exact_game_clips::ONE * 40,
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
    #[cfg(debug_assertions)]
    {
        use exact_game_asset::animation::AnimatedModel;
        use exact_game_asset::skeleton::{compose, Matrix};
        use exact_game_clips_indexed::{sample_nodes, InPlay};
        use exact_game_core::math::Pose;
        let bytes = indexed_fixture::small_record();
        let measure = |seed: bool| {
            let before = ALLOCATIONS.load(Ordering::Relaxed);
            let model = AnimatedModel::read(&bytes).unwrap();
            let entries = [InPlay {
                clip: model.clip(0).unwrap(),
                position: 32768,
                weight: 1.0,
            }];
            let mut poses = [Pose::IDENTITY; 64];
            let mut worlds = [Matrix::IDENTITY; 64];
            let mut palette = worlds;
            for _ in 0..8 {
                if seed {
                    std::hint::black_box(poses.to_vec());
                }
                sample_nodes(model, &entries, 0, &mut poses).unwrap();
                compose(model, &poses, &mut worlds, &mut palette).unwrap();
            }
            ALLOCATIONS.load(Ordering::Relaxed) - before
        };
        assert_eq!(measure(false), 0);
        assert!(
            measure(true) > 0,
            "the allocating pose seed must be refused"
        );
    }

    // The convenience that returns a vector of its own allocates it: refused.
    let refused = allocations(&mut |w, out| out.extend(advance(w))).unwrap_err();
    println!("refused: {refused}");
    assert!(
        refused.contains("allocations after the first tick"),
        "{refused}"
    );
}
