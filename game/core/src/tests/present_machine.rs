//! Present retries and bounded pending pose breaks through the simulation interface.
use crate::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Value(u32);
#[derive(Clone, Copy, Default, Data)]
struct Mode {
    value: u32,
    fail: bool,
}
#[derive(Clone, Copy, Debug)]
struct Compared(u32, bool);
impl PartialEq for Compared {
    fn eq(&self, other: &Self) -> bool {
        assert!(
            !(self.0 == 1 && other.0 == 2 && other.1),
            "comparison failure"
        );
        self.0 == other.0
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Timed(Track<f32>);
components! { saved: [Value], resources: [Mode], looks: [Compared], tracks: [Timed(0)], }
fn timed(value: u32) -> Timed {
    Timed(Track {
        ticks: value + 10,
        ..Track::constant(0.)
    })
}
fn entity(index: u32) -> Entity {
    Entity {
        index,
        generation: 0,
    }
}
struct Scene<const ROUTE: u8>;
impl<const R: u8> Game for Scene<R> {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Mode::default());
        w.spawn(Value(0));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let declare = |_: Entity, _: &Value, out: &mut Out<'_>| {
            let mode = *w.resource::<Mode>();
            out.instance("track").look(timed(mode.value));
            let _ = catch_unwind(AssertUnwindSafe(|| {
                if R == 1 {
                    out.instance("look").look(Compared(mode.value, mode.fail));
                } else {
                    out.look(Compared(mode.value, mode.fail));
                }
            }));
            // A later successful declaration must not erase the interrupted one.
            out.instance("sibling").look(Compared(7, false));
        };
        match R {
            0 | 1 => p.each::<Value>(w, declare),
            2 => p.each_always::<Value>(w, declare),
            _ => p.global(|out| {
                let mode = *w.resource::<Mode>();
                out.instance("track").look(timed(mode.value));
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    out.instance("look").look(Compared(mode.value, mode.fail));
                }));
                out.instance("sibling").look(Compared(7, false));
            }),
        }
    }
}
fn comparison<const R: u8>(full: bool, seed: bool) {
    let mut sim = Sim::new::<Scene<R>>((), 0, Identity::default()).unwrap();
    let present = |sim: &mut Sim| {
        if full {
            sim.present_all(&Settings::default()).unwrap();
        } else {
            sim.present(&Settings::default());
        }
    };
    for value in [0, 1] {
        sim.edit(|w| w.resource_mut::<Mode>().value = value);
        present(&mut sim);
    }
    let before = sim.looks().clone();
    let deadline = sim.looks_until();
    assert_eq!(deadline, Some(Tick(11)));
    let _ = seed;
    #[cfg(debug_assertions)]
    if seed {
        sim.inject_present(PresentFault::CatchClearsAbort);
    }
    sim.edit(|w| {
        *w.resource_mut::<Mode>() = Mode {
            value: 2,
            fail: true,
        };
        w.teleport(entity(0));
    });
    let pending = sim.world.breaks.borrow().clone();
    present(&mut sim);
    assert!(
        sim.looks().first_unlike(&before).is_none(),
        "interrupted declaration publishes nothing"
    );
    assert_eq!(*sim.world.breaks.borrow(), pending);
    assert_eq!(sim.looks_until(), deadline);
    sim.edit(|w| w.resource_mut::<Mode>().fail = false);
    present(&mut sim);
    let actual = if R == 0 || R == 2 {
        sim.looks().get::<Compared>(entity(0)).unwrap().0
    } else {
        sim.looks()
            .instances::<Compared>()
            .find(|(_, v)| v.0 != 7)
            .unwrap()
            .1
             .0
    };
    assert_eq!(actual, 2, "retry publishes current value");
    assert_eq!(sim.looks_until(), Some(Tick(12)));
    assert_eq!(sim.looks().breaks(), pending);
}
#[test]
fn caught_declaration_comparisons_publish_nothing_and_retry() {
    for full in [false, true] {
        comparison::<0>(full, false);
        comparison::<1>(full, false);
        comparison::<2>(full, false);
        comparison::<3>(full, false);
    }
}

struct Headless<const ROUTE: u8>;
impl<const R: u8> Game for Headless<R> {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(());
        w.spawn(());
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        match R {
            0 => w.teleport(entity(1)),
            1 => {
                w.set_parent(
                    entity(1),
                    (w.tick().0.is_multiple_of(2)).then_some(entity(0)),
                )
                .unwrap();
            }
            _ => {
                let e = w.store.at(1).unwrap();
                w.despawn(e);
                w.spawn(());
            }
        }
    }
}
fn headless<const R: u8>(ticks: u64, seed: bool) {
    let mut sim = Sim::new::<Headless<R>>((), 0, Identity::default()).unwrap();
    let mut peak = 0;
    for _ in 0..ticks {
        sim.step(1);
        if seed {
            sim.world.breaks.borrow_mut().push(entity(1));
        }
        peak = peak.max(sim.world.breaks.borrow().len());
    }
    assert!(
        peak <= 2,
        "pending breaks bounded by entity indices: {peak}"
    );
    println!(
        "headless route={R} ticks={ticks} pending={} bound=2",
        sim.world.breaks.borrow().len()
    );
    sim.present(&Settings::default());
    assert!(sim.looks().breaks().iter().all(|e| sim.world().alive(*e)));
    sim.step(1);
    sim.present(&Settings::default());
    assert_eq!(
        sim.looks().breaks().len(),
        1,
        "drained queue accepts the next break"
    );
}
#[test]
fn headless_breaks_are_bounded_and_keep_the_latest_generation() {
    for n in [8, 64] {
        headless::<0>(n, false);
        headless::<1>(n, false);
        headless::<2>(n, false);
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_duplicate_pending_breaks_are_refused() {
    for n in [8, 64] {
        assert!(catch_unwind(|| headless::<0>(n, true)).is_err());
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_caught_declaration_publication_is_refused() {
    for full in [false, true] {
        assert!(catch_unwind(|| comparison::<0>(full, true)).is_err());
        assert!(catch_unwind(|| comparison::<1>(full, true)).is_err());
        assert!(catch_unwind(|| comparison::<2>(full, true)).is_err());
        assert!(catch_unwind(|| comparison::<3>(full, true)).is_err());
    }
}

#[derive(Debug, Default)]
struct CleanupTrace {
    panic: std::cell::Cell<bool>,
    next: std::cell::Cell<usize>,
    dropped: std::cell::RefCell<Vec<usize>>,
}
#[derive(Debug)]
struct Allocated {
    allocation: std::rc::Rc<()>,
    trace: std::rc::Rc<CleanupTrace>,
    copy: usize,
}
impl Clone for Allocated {
    fn clone(&self) -> Self {
        let copy = self.trace.next.get() + 1;
        self.trace.next.set(copy);
        Self {
            allocation: self.allocation.clone(),
            trace: self.trace.clone(),
            copy,
        }
    }
}
impl PartialEq for Allocated {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Drop for Allocated {
    fn drop(&mut self) {
        self.trace.dropped.borrow_mut().push(self.copy);
        assert!(!self.trace.panic.replace(false), "cleanup failure");
    }
}
mod allocating {
    use super::*;
    components! { looks: [Allocated], }
    pub struct Scene<const N: u32>;
    impl<const N: u32> Game for Scene<N> {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(super::list()).list(list())
        }
        fn setup(w: &mut World, _: &()) {
            for i in 0..N {
                w.spawn(Value(i));
            }
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(w: &Read, p: &mut Present, _: &Settings) {
            p.each::<Value>(w, |_, v, out| {
                let trace = std::rc::Rc::new(CleanupTrace::default());
                trace.panic.set(v.0 == 0);
                out.look(Allocated {
                    allocation: std::rc::Rc::new(()),
                    trace,
                    copy: 0,
                });
            });
        }
    }
}
fn cleanup_retry<const N: u32>(changed: bool, again: bool, seed: u8) {
    let mut sim = Sim::new::<allocating::Scene<N>>((), 0, Identity::default()).unwrap();
    let present = |sim: &mut Sim| sim.present(&Settings::default());
    assert!(catch_unwind(AssertUnwindSafe(|| present(&mut sim))).is_err());
    assert!(!sim.scopes.unfinished, "publication is complete");
    assert!(sim.world.breaks.borrow().is_empty());
    let observed: Vec<_> = (0..N)
        .map(|i| {
            let held = sim.looks().get::<Allocated>(entity(i)).unwrap();
            (std::rc::Rc::downgrade(&held.allocation), held.trace.clone())
        })
        .collect();
    assert_eq!(observed[1].0.strong_count(), 2, "cleanup was interrupted");
    let _ = seed;
    #[cfg(debug_assertions)]
    match seed {
        1 => sim.scopes.active.clear(),
        2 => {
            let held = sim.looks().get::<Allocated>(entity(0)).unwrap();
            // Requeue the value whose destructor already panicked, without an unsafe double drop.
            let duplicate = Allocated {
                allocation: held.allocation.clone(),
                trace: held.trace.clone(),
                copy: 0,
            };
            sim.scopes.staging[0].rows[0].1 = crate::looks::boxed(duplicate);
        }
        _ => {}
    }
    if again {
        observed[1].1.panic.set(true);
        assert!(catch_unwind(AssertUnwindSafe(|| present(&mut sim))).is_err());
        assert!(
            !sim.scopes.unfinished,
            "a cleanup retry does not begin publication"
        );
        assert_eq!(observed[1].0.strong_count(), 1);
        if N > 2 {
            assert_eq!(observed[2].0.strong_count(), 2, "the rest remains pending");
        }
    }
    if changed {
        sim.edit(|w| {
            for i in 0..N {
                w.get_mut::<Value>(entity(i)).unwrap().0 += N;
            }
        });
    }
    present(&mut sim);
    for (allocation, trace) in &observed {
        println!("cleanup retained={} expected=1", allocation.strong_count());
        assert_eq!(
            *trace.dropped.borrow(),
            [0],
            "each staged destructor runs once"
        );
        assert_eq!(
            allocation.strong_count(),
            1,
            "retry releases the staged allocation"
        );
    }
    present(&mut sim);
    assert!(observed
        .iter()
        .all(|(_, trace)| *trace.dropped.borrow() == [0]));
    drop(sim);
    for (allocation, trace) in &observed {
        assert_eq!(
            allocation.strong_count(),
            0,
            "world end releases every allocation"
        );
        assert_eq!(
            *trace.dropped.borrow(),
            [0, 1],
            "each value is dropped once"
        );
    }
    println!(
        "cleanup scopes={N} changed={changed} again={again}: retained=1, after world=0, drops=once"
    );
}
#[test]
fn cleanup_retry_releases_sleeping_scopes() {
    for changed in [false, true] {
        for again in [false, true] {
            cleanup_retry::<2>(changed, again, 0);
            cleanup_retry::<16>(changed, again, 0);
        }
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_forgotten_cleanup_is_refused() {
    assert!(catch_unwind(|| cleanup_retry::<2>(false, false, 1)).is_err());
}
#[cfg(debug_assertions)]
#[test]
fn seeded_repeated_destructor_is_refused() {
    assert!(catch_unwind(|| cleanup_retry::<2>(false, false, 2)).is_err());
}

#[path = "present_retirement.rs"]
mod retirement;
