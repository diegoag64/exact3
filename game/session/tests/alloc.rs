//! A pointer's move allocates nothing once warm, from the device event to the
//! input the world queues (counted on this thread by the allocator).
mod script;

use exact_game_core::{data, Identity, PointerPhase};
use exact_game_drift::{Args, Drift, SEED};
use exact_game_session::{Origin, Seed, Session};
use script::{page, POINTS, SCALE, VIEW};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;
// Counted a thread: tests in this binary run on parallel threads, and one test's
// interval must not see another's allocations.
thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

fn count() {
    // `try_with`: an allocation while a thread's locals are torn down is not counted.
    let _ = ENABLED.try_with(|on| {
        if on.get() {
            let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        }
    });
}

// The system allocator remains the allocator; the wrapper only counts calls while
// a test has enabled its interval.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: `layout` is passed unchanged to the system allocator.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the pointer and layout came from the system allocator above.
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: the pointer and layout came from the system allocator above.
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Allocations during `n` moves of a contact, after a tick of as many.
fn moves(seed: Option<Seed>, n: usize) -> Result<usize, String> {
    let mut session = Session::new(1, 0);
    session.seed = seed;
    let args = data::encode(&Args::default());
    session.make(|| Ok(Origin::of::<Drift>(Identity::default(), args, SEED, |_| {})))?;
    session.attach(VIEW, POINTS, SCALE)?;
    session.devices(script::bindings())?;
    session.device(page([1.0, 1.0], PointerPhase::Down))?;
    let events: Vec<_> = (0..n)
        .map(|at| page([at as f64, 2.0], PointerPhase::Move))
        .collect();
    for event in events.iter().cloned() {
        session.device(event)?;
    }
    session.advance(1)?;
    let mut done = Ok(());
    ALLOCATIONS.with(|n| n.set(0));
    ENABLED.with(|on| on.set(true));
    for event in events {
        if let Err(refusal) = session.device(event) {
            done = Err(refusal);
            break;
        }
    }
    ENABLED.with(|on| on.set(false));
    done?;
    Ok(ALLOCATIONS.with(Cell::get))
}

fn check(seed: Option<Seed>) -> Result<(), String> {
    for n in [8, 64] {
        let counted = moves(seed, n)?;
        if counted != 0 {
            return Err(format!("{n} warm moves allocated {counted} times"));
        }
    }
    Ok(())
}

#[test]
fn a_pointers_move_allocates_nothing_once_warm() {
    check(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_move_that_makes_a_list_of_its_own_is_refused() {
    let error = check(Some(Seed::RawAllocates)).expect_err("not refused");
    assert!(error.contains("8 warm moves allocated 8"), "{error}");
}
