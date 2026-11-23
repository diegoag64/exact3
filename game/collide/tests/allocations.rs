//! Queries allocate nothing of their own in a steady tick: after a warm-up,
//! 1,000 raycasts, 1,000 sweeps and 1,000 overlaps into kept lists allocate
//! exactly what the spatial index allocates when asked the same requests again,
//! one at a time, so this crate's share is zero. The index's share is not yet
//! zero, and is listed in `AWAITING`: the whole check must fail while it is.
//!
//! A binary of its own, for its allocator: it counts the allocations of the
//! thread that runs the check. A development build only: the crate records the
//! requests it asks in development builds alone.
#![cfg(debug_assertions)]

use exact_game_collide::{self as collide, Cast, Collider, Filter, Overlap, Probe, Ray, Shape};
use exact_game_core::engine::EngineKey;
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_spatial::Grid;
use std::alloc::{GlobalAlloc, Layout, System};
use std::any::Any;
use std::cell::Cell;

struct Counting;

thread_local! {
    static MADE: Cell<u64> = const { Cell::new(0) };
}

fn made() -> u64 {
    MADE.with(Cell::get)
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

/// What does not hold yet, and the change each waits on. The check passes only
/// with this list empty; while an entry is listed, the check must fail.
const AWAITING: &[&str] = &[
    "the spatial index allocates in every candidate lookup (its jobs map, its \
     lists of candidates by request); it waits on a form of \
     `View::candidates_each` that keeps its scratch between calls",
];

struct Two;
impl Grid for Two {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
}

struct Meter(EngineKey);
impl Capability for Meter {
    fn name(&self) -> &'static str {
        "allocation-test-meter"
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

/// A lattice of 2,000 balls and turned boxes, two units apart.
struct Lattice;

fn spot(i: u32) -> Vec3 {
    Vec3::new(
        (i % 20) as f32 * 2.0,
        (i / 20 % 10) as f32 * 2.0,
        (i / 200) as f32 * 2.0,
    )
}

impl Game for Lattice {
    type Args = ();
    fn registration() -> Registration {
        collide::register::<Two>(Registration::new()).capability(None, |key| Box::new(Meter(key)))
    }
    fn setup(w: &mut World, _: &()) {
        for i in 0..2_000 {
            let shape = match i % 2 {
                0 => Shape::Sphere { radius: 0.6 },
                _ => Shape::Box {
                    half: Vec3::new(0.7, 0.4, 0.5),
                },
            };
            let pose = Pose {
                translation: spot(i),
                rotation: Quat::from_axis_angle(Vec3::new(0.0, 0.6, 0.8), i as f32 * 0.3),
                ..Pose::IDENTITY
            };
            w.spawn((Transform(pose), Collider::new(shape)));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The thousand queries of each kind, into kept lists, counted.
fn queries(w: &mut World, overlaps: &mut [Vec<Overlap>]) -> u64 {
    let before = made();
    let view = collide::of(w);
    for i in 0..1_000u32 {
        let at = spot(i * 7 % 2_000) + Vec3::new(0.9, 1.1, 0.3);
        let ray = Ray {
            origin: at,
            direction: Vec3::new(1.0, 0.2, 0.1),
            max: 6.0,
            filter: Filter::ALL,
        };
        std::hint::black_box(view.raycast(&ray));
        let cast = Cast {
            shape: Shape::Sphere { radius: 0.3 },
            pose: Pose {
                translation: at,
                ..Pose::IDENTITY
            },
            motion: Vec3::new(0.0, 0.0, 3.0),
            filter: Filter::ALL,
        };
        std::hint::black_box(view.sweep(&cast));
        let probe = Probe {
            shape: Shape::Box {
                half: Vec3::splat(0.8),
            },
            pose: Pose {
                translation: at,
                ..Pose::IDENTITY
            },
            filter: Filter::ALL,
        };
        view.overlap_each(std::slice::from_ref(&probe), overlaps);
        std::hint::black_box(&overlaps[0]);
    }
    made() - before
}

/// The allocations of the thousand queries of each kind after a warm-up, and
/// how many of them the spatial index makes when asked the same again.
fn counted(seeds: &[collide::Seed]) -> (u64, u64) {
    let mut sim = Sim::new::<Lattice>((), 1, Identity::default()).unwrap();
    sim.edit(|w| {
        seeds.iter().for_each(|s| collide::inject(w, *s));
        w.propagate();
        let key = w.capability::<Meter>().0;
        let mut overlaps = vec![Vec::new()];
        collide::record(w, &key, true);
        queries(w, &mut overlaps);
        collide::record(w, &key, true);
        let all = queries(w, &mut overlaps);
        let before = made();
        let asked = collide::ask_again(w, &key);
        let index = made() - before;
        collide::record(w, &key, false);
        assert_eq!(asked, 3_000, "the queries asked the index {asked} times");
        (all, index)
    })
}

fn own_share(seeds: &[collide::Seed]) -> Result<(u64, u64), String> {
    let (all, index) = counted(seeds);
    eprintln!(
        "3,000 queries after a warm-up: {all} allocations, {index} of them the spatial index's"
    );
    match all == index {
        true => Ok((all, index)),
        false => Err(format!(
            "the queries allocated {all} times, and the index {index} of those: this crate \
             allocated {}",
            all as i64 - index as i64
        )),
    }
}

#[test]
fn queries_allocate_nothing_of_their_own_after_a_warm_up() {
    let (all, _) = own_share(&[]).unwrap();
    match (all == 0, AWAITING.is_empty()) {
        (true, true) | (false, false) => {}
        (true, false) => panic!(
            "the queries allocate nothing while the check lists {AWAITING:?}: take the entry off"
        ),
        (false, true) => panic!("the queries allocate {all} times"),
    }
}

#[test]
fn seeded_queries_that_ask_into_fresh_lists_are_refused() {
    match own_share(&[collide::Seed::FreshLists]) {
        Ok(found) => panic!("the seeded failure passed: {found:?}"),
        Err(why) => assert!(why.contains("this crate allocated"), "{why}"),
    }
}
