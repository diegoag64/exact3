#![cfg(debug_assertions)]
use exact_game_core::engine::EngineKey;
use exact_game_core::*;
use exact_game_lantern_field::{start, Args, LanternField};
use exact_game_spatial as spatial;
use std::alloc::{GlobalAlloc, Layout, System};
use std::any::Any;
use std::cell::Cell;
thread_local! {
    static COUNT: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}
struct Meter;
fn counted() {
    let _ = COUNT.try_with(|c| c.set(c.get().map(|(n, g)| (n + 1, g))));
}
// SAFETY: every allocation and release is forwarded unchanged to System.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        counted();
        // SAFETY: the allocator's caller supplies a valid layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller supplies the allocation and its original layout.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        counted();
        // SAFETY: the caller supplies the allocation, layout and valid new size.
        unsafe { System.realloc(ptr, layout, size) }
    }
}
#[global_allocator]
static ALLOCATOR: Meter = Meter;

fn acceptance(fresh: bool, warmed_script: bool) -> Result<(), usize> {
    let mut sim = start(
        Args {
            moths: 200,
            ..Args::default()
        },
        0x1a17_3f13,
    );
    if warmed_script {
        sim.hold_confirmation();
        let start = sim.checkpoint();
        sim.step(600);
        sim.restore(&start).unwrap();
    }
    sim.step(512);
    if fresh {
        sim.inject(exact_game_core::Fault::FreshScratch);
    }
    let mut max = 0;
    for _ in 512..600 {
        COUNT.with(|c| c.set(Some((0, 0))));
        sim.step(1);
        let count = COUNT.with(|c| c.replace(None).unwrap().0);
        max = max.max(count);
    }
    eprintln!("digest script, ticks 512..600: maximum allocations/tick={max}");
    if max == 0 {
        Ok(())
    } else {
        Err(max)
    }
}
#[test]
fn steady_ticks_allocate_nothing() {
    assert_eq!(
        acceptance(false, true),
        Ok(()),
        "warm tick allocation maximum must be zero"
    );
}

#[test]
fn seeded_discarded_scratch_capacity_is_refused() {
    let count = acceptance(true, true).unwrap_err();
    assert!(
        count > 6,
        "fresh scratch seed must exceed six allocations, measured {count}"
    );
}

struct GrowthMeter(EngineKey);
impl Capability for GrowthMeter {
    fn name(&self) -> &'static str {
        "allocation-growth-meter"
    }
    fn checkpoint(&self) -> Box<dyn Any> {
        Box::new(())
    }
    fn restore(&mut self, _: &dyn Any) {}
    fn save(&self, _: &mut data::Writer) {}
    fn load(&mut self, _: &mut data::Reader) -> Result<(), data::DecodeError> {
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Bytes(0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
struct Measured;
impl Game for Measured {
    type Args = Args;
    fn registration() -> Registration {
        LanternField::registration().capability(None, |key| Box::new(GrowthMeter(key)))
    }
    fn setup(w: &mut World, args: &Args) {
        LanternField::setup(w, args);
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        let growths = |w: &World| {
            spatial::work(w, &w.capability::<GrowthMeter>().0).capacity_growths as usize
        };
        let before = growths(w);
        LanternField::tick(w, input, args);
        let grew = growths(w) - before;
        COUNT.with(|c| c.set(c.get().map(|(n, _)| (n, grew))));
    }
}
// A buffer that reaches a new maximum needs new storage; one that is dropped and remade
// allocates every tick. On the first pass the script's ticks 512..600 read 22 allocations:
// 13 growths of the spatial index's cells, which the index counts, and 9 of the game's own
// result buffers. The bounds leave room for a script that peaks a little later.
const FIRST_PASS_BOUND: usize = 32;
const TICK_BOUND: usize = 4;
fn first_pass(fresh: bool) -> Result<usize, String> {
    let mut sim = Sim::new::<Measured>(
        Args {
            moths: 200,
            ..Args::default()
        },
        0x1a17_3f13,
        Identity::default(),
    )
    .unwrap();
    sim.step(512);
    if fresh {
        sim.inject(Fault::FreshScratch);
    }
    let (mut total, mut growth_total, mut mismatch) = (0, 0, None);
    for tick in 512..600 {
        COUNT.with(|c| c.set(Some((0, 0))));
        sim.step(1);
        let (allocations, grew) = COUNT.with(|c| c.replace(None).unwrap());
        if mismatch.is_none() && grew > allocations {
            mismatch = Some(format!(
                "tick {tick}: {grew} capacity growths with {allocations} allocations"
            ));
        }
        if mismatch.is_none() && allocations > TICK_BOUND {
            mismatch = Some(format!(
                "tick {tick}: {allocations} allocations exceed {TICK_BOUND} a tick"
            ));
        }
        total += allocations;
        growth_total += grew;
    }
    eprintln!("first pass ticks 512..600: {total} allocations, {growth_total} counted growths; bound {FIRST_PASS_BOUND}");
    if let Some(mismatch) = mismatch {
        return Err(mismatch);
    }
    if total > FIRST_PASS_BOUND {
        return Err(format!("{total} allocations exceed {FIRST_PASS_BOUND}"));
    }
    Ok(total)
}
#[test]
fn first_pass_allocations_are_bounded_growths() {
    first_pass(false).unwrap();
}
#[test]
fn seeded_remade_buffer_exceeds_the_first_pass_bounds() {
    assert!(first_pass(true).unwrap_err().contains("exceed"));
}
