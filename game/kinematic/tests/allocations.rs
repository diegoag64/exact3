//! A walk allocates nothing after a warm-up: 1,000 walks of a character over
//! tiles, into walls and along them, make no allocation, the walk's or the
//! spatial index's; the index's share is read apart, by asking it the walks'
//! requests again one at a time, and the pose step before each walk is counted
//! apart, as the core's.
//!
//! A binary of its own, for its allocator: it counts the allocations of the
//! thread that runs the check. A development build only: the collide crate
//! records the requests it asks in development builds alone.
#![cfg(debug_assertions)]

use exact_game_collide::{self as collide, Collider, Shape};
use exact_game_core::engine::EngineKey;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, walk, Character, Limits, Seed};
use exact_game_spatial::{self as spatial, Grid};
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

struct Two;
impl Grid for Two {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
}

struct Few;
impl Limits for Few {
    const PAIRS: usize = 64;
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

/// A floor of unit tiles inside four walls, and a character.
struct Yard;

impl Game for Yard {
    type Args = ();
    fn registration() -> Registration {
        let r = collide::register::<Two>(Registration::new());
        kinematic::register::<Few>(r).capability(None, |key| Box::new(Meter(key)))
    }
    fn setup(w: &mut World, _: &()) {
        let tile = Collider::new(Shape::Box {
            half: Vec3::splat(0.5),
        });
        for i in 0..400 {
            let at = Vec3::new((i % 20) as f32 - 10.0, -0.5, (i / 20) as f32 - 10.0);
            w.spawn((
                Transform(Pose {
                    translation: at,
                    ..Pose::IDENTITY
                }),
                tile,
            ));
        }
        for (half, at) in [
            (Vec3::new(0.5, 2.0, 10.0), Vec3::new(6.0, 2.0, 0.0)),
            (Vec3::new(0.5, 2.0, 10.0), Vec3::new(-6.0, 2.0, 0.0)),
            (Vec3::new(10.0, 2.0, 0.5), Vec3::new(0.0, 2.0, 6.0)),
            (Vec3::new(10.0, 2.0, 0.5), Vec3::new(0.0, 2.0, -6.0)),
        ] {
            w.spawn((
                Transform(Pose {
                    translation: at,
                    ..Pose::IDENTITY
                }),
                Collider::new(Shape::Box { half }),
            ));
        }
        w.spawn((
            Transform(Pose {
                translation: Vec3::new(0.0, 1.01, 0.0),
                ..Pose::IDENTITY
            }),
            Character::new(0.5, 2.0),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The `i`th walk's motion: around the yard, into its walls and along them.
fn motion(i: u32) -> Vec3 {
    let turn = (i / 40) % 4;
    let (x, z) = [(0.3, 0.1), (-0.1, 0.3), (-0.3, -0.1), (0.1, -0.3)][turn as usize];
    Vec3::new(x, -0.1, z)
}

/// The allocations of `n` walks, of the pose steps before them, and of the
/// spatial index asked their requests again.
fn walks(w: &mut World, key: &EngineKey, from: u32, n: u32) -> (u64, u64, u64) {
    let e = w
        .query::<&Character>()
        .iter()
        .map(|r| r.0)
        .last()
        .expect("a character");
    collide::record(w, key, true);
    let (mut all, mut poses) = (0, 0);
    for i in from..from + n {
        let before = made();
        w.propagate();
        poses += made() - before;
        let before = made();
        std::hint::black_box(walk(w, e, motion(i)));
        all += made() - before;
    }
    let before = made();
    collide::ask_again(w, key);
    let index = made() - before;
    collide::record(w, key, false);
    (all, poses, index)
}

fn own_share(
    seeds: &[collide::Seed],
    walking: &[Seed],
    index: &[spatial::Seed],
) -> Result<(u64, u64, u64), String> {
    let mut sim = Sim::new::<Yard>((), 1, Identity::default()).unwrap();
    let (all, poses, index) = sim.edit(|w| {
        seeds.iter().for_each(|s| collide::inject(w, *s));
        walking.iter().for_each(|s| kinematic::inject(w, *s));
        index.iter().for_each(|s| spatial::inject(w, *s));
        let key = w.capability::<Meter>().0;
        // As many walks to warm up as are counted, so the record of what the
        // index is asked has grown to hold them.
        walks(w, &key, 0, 1_000);
        walks(w, &key, 1_000, 1_000)
    });
    eprintln!(
        "1,000 walks after a warm-up: {all} allocations, {index} of them the spatial index's; \
         the pose steps before them, {poses}"
    );
    match all == index {
        true => Ok((all, poses, index)),
        false => Err(format!(
            "the walks allocated {all} times, and the index {index} of those: the walk \
             allocated {}",
            all as i64 - index as i64
        )),
    }
}

/// The whole check: no allocation, the walk's, the index's or the pose step's.
fn steady(index: &[spatial::Seed]) -> Result<(), String> {
    let (all, poses, index) = own_share(&[], &[], index)?;
    match (all, poses, index) {
        (0, 0, 0) => Ok(()),
        _ => Err(format!(
            "the walks allocate {all} times, the index {index} of those; the pose steps \
             before them {poses}"
        )),
    }
}

#[test]
fn a_walk_allocates_nothing_after_a_warm_up() {
    steady(&[]).unwrap();
}

#[test]
fn seeded_an_index_that_works_in_fresh_scratch_is_refused() {
    let why = steady(&[spatial::Seed::FreshScratch]).expect_err("the seeded failure passed");
    assert!(why.contains("the index"), "{why}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_walks_whose_queries_ask_into_fresh_lists_are_refused() {
    match own_share(&[collide::Seed::FreshLists], &[], &[]) {
        Ok(found) => panic!("the seeded failure passed: {found:?}"),
        Err(why) => assert!(why.contains("the walk allocated"), "{why}"),
    }
}

/// A slab under every sensor, as a source that never changes.
struct Slab;
impl collide::Source for Slab {
    fn owner(&self) -> Entity {
        Entity {
            index: 0,
            generation: 0,
        }
    }
    fn on(&self) -> u32 {
        1
    }
    fn sweep(
        &self,
        shape: &collide::Placed,
        motion: Vec3,
        hit: &mut dyn FnMut(collide::Part, collide::Touch),
    ) {
        if let Some(t) = collide::sweep(shape, motion, &slab()) {
            hit(collide::Part::index(0), t);
        }
    }
    fn overlaps(&self, shape: &collide::Placed) -> bool {
        collide::overlaps(shape, &slab())
    }
}
impl collide::Changes for Slab {
    fn changes(
        &self,
        seen: &mut Option<std::rc::Rc<dyn Any>>,
        _: &mut dyn FnMut(collide::Part, Vec3, Vec3),
    ) -> bool {
        let held = seen.is_some();
        seen.get_or_insert_with(|| std::rc::Rc::new(()));
        held
    }
}

fn slab() -> collide::Placed {
    let half = Vec3::new(100.0, 0.5, 100.0);
    let pose = Pose {
        translation: Vec3::new(0.0, -0.5, 0.0),
        ..Pose::IDENTITY
    };
    collide::Placed::new(&Shape::Box { half }, Vec3::ZERO, &pose).expect("a slab")
}

struct Many;
impl Limits for Many {
    const PAIRS: usize = 256;
}

/// Sixty-four sensors on the slab, each with a ball resting inside.
struct Rest;
impl Game for Rest {
    type Args = ();
    fn registration() -> Registration {
        let r = collide::register::<Two>(Registration::new());
        kinematic::register::<Many>(r)
    }
    fn setup(w: &mut World, _: &()) {
        kinematic::touching::begin(w);
        w.spawn((Transform(Pose::IDENTITY),));
        for k in 0..64 {
            let at = Transform(Pose {
                translation: Vec3::new((k % 8) as f32 * 3.0, 0.25, (k / 8) as f32 * 3.0),
                ..Pose::IDENTITY
            });
            w.spawn((at, Collider::sensor(Shape::Sphere { radius: 0.5 })));
            w.spawn((at, Collider::new(Shape::Sphere { radius: 0.2 })));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The allocations of 100 updates of the resting pairs, after ten.
fn resting(seeds: &[Seed]) -> u64 {
    let mut sim = Sim::new::<Rest>((), 1, Identity::default()).unwrap();
    sim.edit(|w| {
        seeds.iter().for_each(|s| kinematic::inject(w, *s));
        let heard = kinematic::touching::update_with(w, &[&Slab]).len();
        assert_eq!(heard, 128, "each sensor touches its ball and the slab");
        for _ in 0..10 {
            kinematic::touching::update_with(w, &[&Slab]);
        }
        let before = made();
        for _ in 0..100 {
            std::hint::black_box(kinematic::touching::update_with(w, &[&Slab]));
        }
        made() - before
    })
}

#[test]
fn a_tick_of_resting_pairs_allocates_nothing() {
    let n = resting(&[]);
    eprintln!("100 updates of 128 resting pairs after a warm-up: {n} allocations");
    assert_eq!(n, 0);
}

#[test]
fn seeded_pairs_by_higher_entity_built_each_update_are_refused() {
    assert!(resting(&[Seed::TouchingOutsideSaved]) > 0);
}
