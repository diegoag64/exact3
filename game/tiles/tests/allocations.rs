//! A tile sweep and a walk against tiles allocate nothing once warm: 1,000
//! sweeps of a box across a floor and into a wall of tiles, and 1,000 walks of
//! a character over that floor and along that wall.
//!
//! A binary of its own, for its allocator: it counts the allocations of the
//! thread that runs the check.
#![cfg(debug_assertions)]

use exact_game_collide as collide;
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, Character};
use exact_game_spatial::Grid;
use exact_game_tiles::{Cell, Layer, Obstacles, Rect, SOLID};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell as Counter;

struct Counting;

thread_local! {
    static MADE: Counter<u64> = const { Counter::new(0) };
}

fn made() -> u64 {
    MADE.with(Counter::get)
}

// SAFETY: each call forwards its arguments unchanged to the system allocator,
// which upholds `GlobalAlloc`'s contract; the count is a thread-local `Cell`
// with a constant initializer and no destructor, so reading it allocates nothing
// and cannot reenter the allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MADE.with(|c| c.set(c.get() + 1));
        // SAFETY: the caller's layout, passed on.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        MADE.with(|c| c.set(c.get() + 1));
        // SAFETY: the caller's layout, passed on.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        MADE.with(|c| c.set(c.get() + 1));
        // SAFETY: a block this allocator gave, with its layout, passed on.
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: a block this allocator gave, with its layout, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// A floor of tiles from -20 to 20 at `y < 0`, and a wall at `x` 6 to 8.
fn layer() -> Layer {
    let solid = Cell {
        tile: 1,
        flags: SOLID,
    };
    let mut layer = Layer::default();
    layer.fill(
        Rect {
            min: [-20, -4],
            max: [20, 0],
        },
        solid,
    );
    layer.fill(
        Rect {
            min: [6, 0],
            max: [8, 6],
        },
        solid,
    );
    layer
}

fn sweeps(layer: &Layer, listed: bool) -> u64 {
    let mut found = 0;
    let before = made();
    for i in 0..1_000 {
        let at = Vec2::new((i % 10) as f32 * 0.5, 0.75);
        let motion = Vec2::new(4.0, -1.0);
        let hit = match listed {
            true => layer.seed_sweep_listed(at, Vec2::splat(0.25), motion),
            false => layer.sweep_box(at, Vec2::splat(0.25), motion),
        };
        found += u64::from(std::hint::black_box(hit).is_some());
    }
    assert_eq!(found, 1_000, "every sweep meets the floor or the wall");
    made() - before
}

#[test]
fn a_tile_sweep_allocates_nothing_once_warm() {
    let layer = layer();
    sweeps(&layer, false);
    let n = sweeps(&layer, false);
    eprintln!("1,000 tile sweeps after a warm-up: {n} allocations");
    assert_eq!(n, 0);
}

#[test]
fn seeded_a_sweep_that_lists_its_hits_afresh_is_refused() {
    let layer = layer();
    sweeps(&layer, true);
    assert!(
        sweeps(&layer, true) > 0,
        "the seeded sweep allocated nothing"
    );
}

struct Cells;
impl Grid for Cells {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 32;
}
struct Budget;
impl kinematic::Limits for Budget {
    const PAIRS: usize = 8;
}

/// The layer's owner, and a character standing on its floor, in the plane.
struct Yard;
impl Game for Yard {
    type Args = ();
    fn registration() -> Registration {
        let r = Registration::new()
            .list(exact_game_tiles::list())
            .paged::<Layer>()
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list());
        kinematic::register::<Budget>(collide::register::<Cells>(r))
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(layer());
        w.spawn((Transform(Pose::IDENTITY),));
        let at = Pose {
            translation: Vec3::new(0.0, 0.47, 0.0),
            ..Pose::IDENTITY
        };
        let character = Character::new(0.45, 0.9).in_plane(Vec3::Z);
        w.spawn((Transform(at), character));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The allocations of `n` walks, back and forth, into the wall and away.
fn walks(w: &mut World, from: u32, n: u32) -> u64 {
    let (owner, me) = (
        Entity {
            index: 0,
            generation: 0,
        },
        Entity {
            index: 1,
            generation: 0,
        },
    );
    let layer = w.resource::<Layer>().clone();
    let tiles = Obstacles {
        layer: &layer,
        entity: owner,
        on: 1,
    };
    let mut all = 0;
    for i in from..from + n {
        let x = if (i / 100) % 2 == 0 { 0.2 } else { -0.2 };
        w.propagate();
        let before = made();
        std::hint::black_box(kinematic::walk_against(
            w,
            me,
            Vec3::new(x, -0.1, 0.0),
            &tiles,
        ));
        all += made() - before;
    }
    all
}

#[test]
fn a_walk_against_tiles_allocates_nothing_once_warm() {
    let mut sim = Sim::new::<Yard>((), 1, Identity::default()).unwrap();
    let n = sim.edit(|w| {
        walks(w, 0, 1_000);
        walks(w, 1_000, 1_000)
    });
    eprintln!("1,000 walks against tiles after a warm-up: {n} allocations");
    assert_eq!(n, 0);
}

#[test]
fn seeded_walks_whose_queries_ask_into_fresh_lists_are_refused() {
    let mut sim = Sim::new::<Yard>((), 1, Identity::default()).unwrap();
    let n = sim.edit(|w| {
        collide::inject(w, collide::Seed::FreshLists);
        walks(w, 0, 1_000);
        walks(w, 1_000, 1_000)
    });
    assert!(n > 0, "the seeded walks allocated nothing");
}
