#![cfg(debug_assertions)]
mod common;

use exact_game_core::*;
use exact_game_render_core::Renderer;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Mutex;

struct Counting;
// Counted a thread: tests in this binary run on parallel threads, and one test's interval must
// not see another's allocations.
thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}
static LOCK: Mutex<()> = Mutex::new(());

fn count() {
    // `try_with`: an allocation while a thread's locals are being torn down is not counted.
    let _ = ENABLED.try_with(|on| {
        if on.get() {
            let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        }
    });
}

// The system allocator remains the allocator; the wrapper only observes calls
// while this test has enabled its session-local measurement interval.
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

fn interval(call: impl FnOnce()) -> usize {
    ALLOCATIONS.with(|n| n.set(0));
    ENABLED.with(|on| on.set(true));
    call();
    ENABLED.with(|on| on.set(false));
    ALLOCATIONS.with(Cell::get)
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Member;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Watcher;
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Pulse(u32);
components! { saved: [Member, Watcher], resources: [Pulse], }
struct ResourceDriven;
impl Game for ResourceDriven {
    type Args = u32;
    fn registration() -> Registration {
        common::Stage::registration().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        common::Stage::setup(w, n);
        w.insert_resource(Pulse(0));
        for i in (0..*n).step_by(100) {
            let e = w
                .query::<&common::Actor>()
                .iter()
                .find(|(e, _)| e.index == i)
                .unwrap()
                .0;
            w.insert(e, Watcher);
        }
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        let mut pulse = w.resource_mut::<Pulse>();
        pulse.0 = pulse.0.wrapping_add(1);
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        common::Stage::present(w, p, settings);
        p.each::<Watcher>(w, |_, _, out| {
            let _ = out.resource::<Pulse>(w).0;
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        common::Stage::view(w, v);
    }
}

struct Teleporting;
impl Game for Teleporting {
    type Args = u32;
    fn registration() -> Registration {
        common::Stage::registration().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        common::Stage::setup(w, n);
        for i in (0..*n).step_by(100) {
            let e = w
                .query::<&common::Actor>()
                .iter()
                .find(|(e, _)| e.index == i)
                .unwrap()
                .0;
            w.insert(e, Watcher);
        }
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        let mut ids = [None; 8];
        let mut count = 0;
        let mut q = w.query::<(&Watcher, &mut Transform)>();
        for (e, (_, mut t)) in q.iter() {
            if count < ids.len() {
                t.0.translation.x += 0.001;
                ids[count] = Some(e);
                count += 1;
            }
        }
        drop(q);
        for e in ids.into_iter().flatten() {
            w.teleport(e);
        }
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        common::Stage::present(w, p, settings);
    }
    fn view(w: &Read, v: &mut ViewTick) {
        common::Stage::view(w, v);
    }
}
struct Membership;
impl Game for Membership {
    type Args = u32;
    fn registration() -> Registration {
        common::Stage::registration().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        common::Stage::setup(w, n);
        for i in (0..*n).step_by(100) {
            let e = w
                .query::<&common::Actor>()
                .iter()
                .find(|(e, _)| e.index == i)
                .unwrap()
                .0;
            w.insert(e, Member);
        }
    }
    fn tick(w: &mut World, _: &Input, n: &u32) {
        for i in (0..*n).step_by(100) {
            let e = w
                .query::<&common::Actor>()
                .iter()
                .find(|(e, _)| e.index == i)
                .unwrap()
                .0;
            if w.has::<Member>(e) {
                w.remove::<Member>(e);
            } else {
                w.insert(e, Member);
            }
        }
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        common::motion::Motion::present(w, p, settings);
        p.each::<Member>(w, |_, _, _| {});
    }
    fn view(w: &Read, v: &mut ViewTick) {
        common::Stage::view(w, v);
    }
}

struct UnreadTransforms;
impl Game for UnreadTransforms {
    type Args = u32;
    fn registration() -> Registration {
        common::Stage::registration()
    }
    fn setup(w: &mut World, n: &u32) {
        common::Stage::setup(w, n);
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        w.query::<&mut Transform>()
            .for_each(|mut t| t.0.translation.x += 0.001);
    }
    fn present(w: &Read, p: &mut Present, s: &Settings) {
        common::Stage::present(w, p, s);
    }
    fn view(w: &Read, v: &mut ViewTick) {
        common::Stage::view(w, v);
    }
}
struct EqualDeclarations;
impl Game for EqualDeclarations {
    type Args = u32;
    fn registration() -> Registration {
        common::Stage::registration()
    }
    fn setup(w: &mut World, n: &u32) {
        common::Stage::setup(w, n);
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        w.query::<&mut common::Actor>().for_each(|mut a| {
            std::hint::black_box(&mut *a);
        });
    }
    fn present(w: &Read, p: &mut Present, s: &Settings) {
        common::Stage::present(w, p, s);
    }
    fn view(w: &Read, v: &mut ViewTick) {
        common::Stage::view(w, v);
    }
}

// Bound before the run: zero allocations in each phase of 32 warmed ticks,
// at 1,000 and 8,000 sprites. Frame construction is outside the interval.
fn allocation_case(
    n: u32,
    cell: &str,
    scratch_fault: bool,
    pose_fault: bool,
) -> Result<usize, String> {
    let _guard = LOCK.lock().unwrap();
    let mut sim = match cell {
        "moving y" | "parented y" => common::motion::scene(n, true, true),
        "equal declarations" => Sim::new::<EqualDeclarations>(n, 1, Identity::default()).unwrap(),
        "unread transforms" => Sim::new::<UnreadTransforms>(n, 1, Identity::default()).unwrap(),
        "membership" => Sim::new::<Membership>(n, 1, Identity::default()).unwrap(),
        "resource" | "resource sort" => {
            Sim::new::<ResourceDriven>(n, 1, Identity::default()).unwrap()
        }
        _ => common::stage(n),
    };
    if cell == "parented y" {
        let parent = common::actor(&sim, 1);
        for i in (0..n).step_by(100) {
            let child = common::actor(&sim, i);
            sim.edit(|w| w.set_parent(child, Some(parent)).unwrap());
        }
    }
    let mut view = common::view(256, 256);
    let mut renderer = common::renderer(None);
    for _ in 0..8 {
        renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        std::hint::black_box(renderer.frame(&sim, &view, 1., common::target(0, 1)));
    }
    if scratch_fault {
        if cell == "parented y" {
            sim.inject_hier(HierFault::AllocateMemo);
        } else if cell == "equal declarations" {
            sim.inject_present(PresentFault::AllocateDeclarations);
        } else if cell == "resource" {
            sim.inject_present(PresentFault::AllocateResourceWalk);
        } else if cell == "resource sort" {
            sim.inject_present(PresentFault::AllocateSort);
        } else {
            sim.inject_present(PresentFault::AllocateScratch);
        }
    }
    if pose_fault {
        renderer.inject(exact_game_render_core::RenderFault::AllocatingPoseSets);
    }
    let mut counts = [0; 4];
    for _ in 0..32 {
        counts[0] += interval(|| sim.step(1));
        counts[1] += interval(|| {
            sim.present(&Settings::default());
        });
        counts[2] += interval(|| {
            sim.view(&mut view, &Settings::default());
        });
        counts[3] += interval(|| renderer.sync(&sim, &[&view]));
        std::hint::black_box(renderer.frame(&sim, &view, 1., common::target(0, 1)));
    }
    eprintln!(
        "{cell} N={n}, 32 ticks: step={}, present={}, view={}, sync={}",
        counts[0], counts[1], counts[2], counts[3]
    );
    // In debug builds, `warn::after_tick` allocates a fresh Writer on consecutive
    // resource writes during `step`; `present`, `view` and `sync` allocate nothing.
    let allocations = if cell == "resource" || cell == "resource sort" {
        counts[1] + counts[2] + counts[3]
    } else {
        counts.iter().sum()
    };
    (allocations == 0)
        .then_some(allocations)
        .ok_or_else(|| format!("steady tick and sync allocated {allocations} times"))
}

fn break_sort_case(
    n: u32,
    hier_sort_fault: bool,
    render_sort_fault: bool,
) -> Result<usize, String> {
    let _guard = LOCK.lock().unwrap();
    let mut sim = Sim::new::<Teleporting>(n, 1, Identity::default()).unwrap();
    let mut view = common::view(256, 256);
    let mut renderer = common::renderer(None);
    // Warm renderer break sorting through full ticks.
    for _ in 0..8 {
        renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        std::hint::black_box(renderer.frame(&sim, &view, 1., common::target(0, 1)));
    }
    if render_sort_fault {
        renderer.inject(exact_game_render_core::RenderFault::AllocateSort);
    }
    let mut sync_allocs = 0;
    for _ in 0..16 {
        sim.step(1);
        sim.present(&Settings::default());
        sim.view(&mut view, &Settings::default());
        sync_allocs += interval(|| renderer.sync(&sim, &[&view]));
        std::hint::black_box(renderer.frame(&sim, &view, 1., common::target(0, 1)));
    }
    // Warm `hier::apply_breaks` sort and leave spare capacity in `world.breaks`.
    for _ in 0..35 {
        sim.step(1);
    }
    if hier_sort_fault {
        sim.inject_hier(HierFault::AllocateSort);
    }
    let mut step_allocs = 0;
    for _ in 0..16 {
        step_allocs += interval(|| sim.step(1));
    }
    eprintln!("break sorts N={n}: step={step_allocs}, sync={sync_allocs}");
    let total = step_allocs + sync_allocs;
    (total == 0)
        .then_some(0)
        .ok_or_else(|| format!("break sorts allocated {total} times"))
}

fn steady_case(pose_fault: bool, moving: bool) -> Result<usize, String> {
    for n in [1_000, 8_000] {
        allocation_case(
            n,
            if moving { "moving y" } else { "stationary" },
            false,
            pose_fault,
        )?;
    }
    Ok(0)
}

#[test]
fn fixture_tick_and_sync_allocate_nothing_after_warmup() {
    steady_case(false, false).unwrap();
}

#[test]
fn tick_and_sync_sorts_allocate_nothing_after_warmup() {
    for n in [1_000, 8_000] {
        allocation_case(n, "resource sort", false, false).unwrap();
        break_sort_case(n, false, false).unwrap();
    }
}

#[test]
fn seeded_allocating_present_sort_is_refused_by_the_same_acceptance() {
    for n in [1_000, 8_000] {
        let found = allocation_case(n, "resource sort", true, false).unwrap_err();
        assert!(found.contains("allocated"));
    }
}

#[test]
fn seeded_allocating_hier_sort_is_refused_by_the_same_acceptance() {
    for n in [1_000, 8_000] {
        let found = break_sort_case(n, true, false).unwrap_err();
        assert!(found.contains("allocated"));
    }
}

#[test]
fn seeded_allocating_renderer_sort_is_refused_by_the_same_acceptance() {
    for n in [1_000, 8_000] {
        let found = break_sort_case(n, false, true).unwrap_err();
        assert!(found.contains("allocated"));
    }
}

// Keep the public types used by the fixture path in this acceptance binary.
fn _interface(_: (&mut Sim, &mut View, &mut Renderer)) {}

#[test]
fn y_ordered_sprites_moving_in_y_allocate_nothing_after_warmup() {
    steady_case(false, true).unwrap();
}

#[test]
fn seeded_allocating_pose_sets_are_refused_by_the_moving_acceptance() {
    assert!(steady_case(true, true).unwrap_err().contains("allocated"));
}

#[test]
fn changing_scope_membership_allocates_nothing_after_warmup() {
    for n in [1_000, 8_000] {
        allocation_case(n, "membership", false, false).unwrap();
    }
}
#[test]
fn seeded_discarded_gather_scratch_is_refused_during_membership_changes() {
    for cell in ["membership"] {
        for n in [1_000, 8_000] {
            let found = allocation_case(n, cell, true, false).unwrap_err();
            assert!(found.contains("allocated"));
            eprintln!("refused {cell} N={n}: {found}");
        }
    }
}

#[test]
fn parented_movers_allocate_nothing_after_warmup() {
    for n in [1_000, 8_000] {
        allocation_case(n, "parented y", false, false).unwrap();
    }
}

#[test]
fn seeded_allocating_memo_and_equal_declarations_are_refused() {
    for cell in ["parented y", "equal declarations"] {
        let found = allocation_case(1_000, cell, true, false).unwrap_err();
        assert!(found.contains("allocated"));
        eprintln!("refused {cell}: {found}");
    }
}

#[test]
fn resource_driven_present_allocates_nothing_after_warmup() {
    for n in [1_000, 8_000] {
        allocation_case(n, "resource", false, false).unwrap();
    }
}

#[test]
fn seeded_allocating_resource_walk_is_refused() {
    for n in [1_000, 8_000] {
        let found = allocation_case(n, "resource", true, false).unwrap_err();
        assert!(found.contains("allocated"));
        eprintln!("refused resource walk N={n}: {found}");
    }
}

#[test]
fn every_transform_changes_without_presentation_allocations() {
    for n in [1_000, 8_000] {
        allocation_case(n, "unread transforms", false, false).unwrap();
    }
}

/// Allocations made by the first read of a world's identity and by a second, on
/// a world a rig has not read; with `eager`, the identity is read as the world
/// is made (the seeded mutation).
fn identity_allocations(eager: bool) -> (usize, usize) {
    let _guard = LOCK.lock().unwrap();
    let sim = common::stage(8);
    std::hint::black_box(sim.world().tick());
    if eager {
        std::hint::black_box(sim.world().world_instance());
    }
    let read = || {
        std::hint::black_box(sim.world().world_instance().clone());
    };
    (interval(read), interval(read))
}

#[test]
fn a_world_allocates_its_identity_only_when_a_rig_first_reads_it() {
    let (first, again) = identity_allocations(false);
    eprintln!("identity reads: first {first}, again {again} allocations");
    assert_eq!(
        (first, again),
        (1, 0),
        "a world must make its identity at the first read, not with the world"
    );
}

#[test]
fn seeded_an_identity_made_with_the_world_is_refused() {
    let (first, again) = identity_allocations(true);
    assert_ne!(
        (first, again),
        (1, 0),
        "an identity made with the world must fail the first-read check"
    );
}
