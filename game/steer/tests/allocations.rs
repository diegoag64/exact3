//! A caller-kept school scratch makes no allocation after one warm call.
#![cfg(debug_assertions)]

use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_spatial::{self as spatial, Extent, Filter, Grid};
use exact_game_steer::{
    school_each, school_each_buffered, Fault, Limits, Plane, SchoolRule, SchoolScratch, Steer,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static MADE: Cell<u64> = const { Cell::new(0) };
}

// SAFETY: every operation forwards the allocation unchanged to `System`; the
// thread-local counter has a constant initializer and cannot allocate.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MADE.with(|count| count.set(count.get() + 1));
        // SAFETY: the caller's layout is forwarded unchanged.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        MADE.with(|count| count.set(count.get() + 1));
        // SAFETY: the caller's layout is forwarded unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        MADE.with(|count| count.set(count.get() + 1));
        // SAFETY: the block, its layout, and the new size are forwarded unchanged.
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the block and its layout are forwarded unchanged.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

struct Four;
impl Grid for Four {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 64;
}

struct School;
impl Game for School {
    type Args = u32;
    fn registration() -> Registration {
        spatial::register::<Four>(Registration::new())
    }
    fn setup(world: &mut World, &n: &u32) {
        let side = exact_game_core::math::sqrt(n as f32) as u32 + 1;
        for i in 0..n {
            let point = Vec3::new((i % side) as f32 * 2.0, (i / side) as f32 * 2.0, 0.0);
            world.spawn((
                Transform(Pose {
                    translation: point,
                    ..Pose::IDENTITY
                }),
                Extent { half: Vec3::ZERO },
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

fn allocations(n: usize, fault: Fault, buffered: bool) -> u64 {
    let mut sim = Sim::new::<School>(n as u32, 1, Identity::default()).unwrap();
    let movers: Vec<Entity> = sim
        .world()
        .query::<&Transform>()
        .iter()
        .map(|(entity, _)| entity)
        .collect();
    let mut out = vec![Steer::ZERO; n];
    let mut scratch = SchoolScratch::new();
    let rule = SchoolRule::new(
        3.2,
        16,
        Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy).seeded(fault),
    )
    .with_filter(Filter::ALL);
    sim.edit(|world| {
        let view = spatial::of(world);
        school_each_buffered(&view, &movers, &rule, &mut scratch, &mut out);
        let before = MADE.with(Cell::get);
        if buffered {
            school_each_buffered(&view, &movers, &rule, &mut scratch, &mut out);
        } else {
            school_each(&view, &movers, &rule, &mut out);
        }
        MADE.with(Cell::get) - before
    })
}

fn steady(fault: Fault) -> Result<(), String> {
    for n in [1_000, 16_000] {
        let made = allocations(n, fault, true);
        if made != 0 {
            return Err(format!(
                "school_each N={n} allocated {made} times after a warm-up"
            ));
        }
    }
    Ok(())
}

fn shrink_regrow(fault: Fault) -> Result<(), String> {
    for (large, small) in [(1_000, 100), (16_000, 1_000)] {
        let mut sim = Sim::new::<School>(large as u32, 1, Identity::default()).unwrap();
        let movers: Vec<Entity> = sim
            .world()
            .query::<&Transform>()
            .iter()
            .map(|(entity, _)| entity)
            .collect();
        let mut out = vec![Steer::ZERO; large];
        let mut scratch = SchoolScratch::new();
        let rule = SchoolRule::new(
            3.2,
            16,
            Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy).seeded(fault),
        );
        let made = sim.edit(|world| {
            let view = spatial::of(world);
            school_each_buffered(&view, &movers, &rule, &mut scratch, &mut out);
            school_each_buffered(
                &view,
                &movers[..small],
                &rule,
                &mut scratch,
                &mut out[..small],
            );
            let before = MADE.with(Cell::get);
            school_each_buffered(&view, &movers, &rule, &mut scratch, &mut out);
            MADE.with(Cell::get) - before
        });
        if made != 0 {
            return Err(format!(
                "school_each {large}->{small}->{large} allocated {made} times on regrowth"
            ));
        }
    }
    Ok(())
}

#[test]
fn compatibility_shell_allocation_reading() {
    for n in [1_000, 16_000] {
        let made = allocations(n, Fault::None, false);
        println!("school_each shell N={n}: {made} allocations");
        assert!(
            made > 0,
            "the allocating shell unexpectedly retained scratch"
        );
    }
}

#[test]
fn warm_school_tick_allocates_nothing_at_both_sizes() {
    steady(Fault::None).unwrap();
}

#[test]
fn shrinking_a_call_keeps_every_warm_neighbour_list() {
    shrink_regrow(Fault::None).unwrap();
}

#[test]
fn seeded_fresh_neighbour_list_per_mover_is_refused() {
    let why = steady(Fault::FreshNeighbourLists).expect_err("the seeded failure passed");
    assert!(why.contains("allocated"), "{why}");
}

#[test]
fn seeded_shrinking_neighbour_lists_is_refused() {
    let why = shrink_regrow(Fault::ShrinkNeighbourLists).expect_err("the seeded failure passed");
    assert!(why.contains("allocated"), "{why}");
}
