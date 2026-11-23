//! Steady all-moving ticks allocate nothing once warmed up (key and Y-ordered).
#![cfg(debug_assertions)]

mod common;

use exact_game_core::math::Vec3;
use exact_game_core::*;
use exact_game_render_core::RenderFault;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Mutex;

struct Counting;
thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}
static LOCK: Mutex<()> = Mutex::new(());

fn count() {
    let _ = ENABLED.try_with(|on| {
        if on.get() {
            let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: `layout` is forwarded unchanged to the system allocator.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: `pointer` and `layout` came from the system allocator above.
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: `pointer` and `layout` came from the system allocator above.
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn interval(call: impl FnOnce()) -> usize {
    ALLOCATIONS.with(|n| n.set(0));
    ENABLED.with(|on| on.set(true));
    call();
    ENABLED.with(|on| on.set(false));
    ALLOCATIONS.with(Cell::get)
}

fn all_moving_alloc_case(n: u32, y_order: bool, pose_fault: bool) -> Result<usize, String> {
    let _guard = LOCK.lock().unwrap();
    let mut sim = if y_order {
        Sim::new::<common::motion::Motion>(n, 1, Identity::default()).unwrap()
    } else {
        common::stage(n)
    };
    sim.edit(|w| {
        w.query::<&mut common::Actor>().for_each(|mut actor| {
            actor.step = Vec3::new(0.001, 0.0, 0.0);
            actor.until = u64::MAX;
        });
    });
    let mut view = common::view(256, 256);
    let mut renderer = common::renderer(None);
    for _ in 0..4 {
        renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        std::hint::black_box(renderer.frame(&sim, &view, 1.0, common::target(0, 1)));
    }
    if pose_fault {
        renderer.inject(RenderFault::AllocatingPoseSets);
    }
    let mut sync_allocs = 0;
    for _ in 0..16 {
        sim.step(1);
        sim.present(&Settings::default());
        sim.view(&mut view, &Settings::default());
        sync_allocs += interval(|| renderer.sync(&sim, &[&view]));
        std::hint::black_box(renderer.frame(&sim, &view, 1.0, common::target(0, 1)));
    }
    eprintln!("all-moving steady y_order={y_order} N={n}: sync_allocs={sync_allocs}");
    (sync_allocs == 0)
        .then_some(0)
        .ok_or_else(|| format!("all-moving sync allocated {sync_allocs} times"))
}

#[test]
fn all_moving_steady_sync_allocates_nothing_after_warmup() {
    for y_order in [false, true] {
        for n in [1_000, 8_000] {
            all_moving_alloc_case(n, y_order, false).unwrap();
        }
    }
}

#[test]
fn seeded_allocating_pose_sets_are_refused_in_all_moving_steady_sync() {
    let err = all_moving_alloc_case(1_000, false, true).unwrap_err();
    assert!(err.contains("allocated"), "{err}");
}
