//! The paths through a simulation that reach the store's `unsafe`, small enough to
//! run under Miri (`scripts/miri`): a checkpoint, writes through guards, a restore,
//! forks dropped before and after their parent, a `Ref` held across a write to
//! another row of its page, and the safe calls that would break the store if it
//! let them (`store/tests/sound.rs` makes the same calls on the store alone).
//! What a panic in a component leaves is in `tests/poison.rs`.

use exact_game_core::*;
use exact_game_drift::{Args, Body, Drift};
use std::mem::ManuallyDrop;
use std::panic::{catch_unwind, AssertUnwindSafe};

mod games;
use games::{started, Narrow};

fn said(panic: Box<dyn std::any::Any + Send>) -> String {
    let text = panic.downcast_ref::<String>().cloned();
    text.or(panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

fn bodies(sim: &Sim) -> Vec<Entity> {
    let mut entities = Vec::new();
    sim.world()
        .query::<&Body>()
        .for_each_entity(|entity, _| entities.push(entity));
    entities
}

#[test]
fn a_checkpoint_guards_a_restore_and_forks_dropped_in_either_order() {
    // Pages of 64 rows: 150 bodies fill three.
    let mut sim = started::<Narrow>(Args {
        bodies: 150,
        movers: 2,
        ..Args::default()
    });
    sim.hold_confirmation();
    sim.step(2);
    let (checkpoint, before, entities) = (sim.checkpoint(), sim.hash(), bodies(&sim));
    sim.edit(|w| {
        // The write copies the page the checkpoint shares; the reader taken before
        // it still reads its row, in the page that is the store's now.
        let held = w.require::<Body>(entities[0]);
        let (at, value): (*const Body, Body) = (&*held, *held);
        w.require_mut::<Body>(entities[1]).position.x += 1.0;
        assert_eq!(*held, value);
        assert_ne!(at, &*held as *const Body);
        drop(held);
        w.query::<(&mut Body, Option<&exact_game_drift::Drifter>)>()
            .for_each(|(mut body, drifter)| {
                if drifter.is_none() {
                    body.position.y += 1.0;
                }
            });
        for (_, mut body) in w.query::<&mut Body>().iter().take(70) {
            body.velocity.x = 0.5;
        }
    });
    sim.step(1);
    assert_ne!(sim.hash(), before);
    assert_eq!(sim.hash(), sim.hash_uncached());
    let budget = ForkBudget { ticks: 2, bytes: 0 };
    let (mut early, mut late) = (sim.fork(budget).unwrap(), sim.fork(budget).unwrap());
    early.step(2);
    late.step(1);
    // A fork dropped before its parent.
    drop(early);
    sim.step(1);
    sim.present(&Settings::default());
    sim.restore(&checkpoint).unwrap();
    assert_eq!((sim.hash(), sim.hash_uncached()), (before, before));
    // A save written in pages of 64 rows, loaded in pages of 512.
    let mut wide = Sim::load::<Drift>(&sim.save()).unwrap();
    assert_eq!(wide.hash(), before);
    wide.step(1);
    sim.step(1);
    assert_eq!(wide.hash(), sim.hash());
    // The parent and its checkpoint dropped before a fork.
    drop((sim, checkpoint));
    late.step(1);
    assert_eq!(late.hash(), late.hash_uncached());
}

mod owning {
    use super::*;

    /// What the two caches below say they read.
    #[derive(Clone, Copy, Data)]
    pub struct Anchor(pub u32);

    /// A row with no drop glue that owns an allocation.
    #[derive(Clone)]
    pub struct Loose(pub ManuallyDrop<String>);

    /// A row that owns an allocation and has drop glue.
    #[derive(Clone)]
    pub struct Fragile(pub String);

    macro_rules! reads_anchor {
        ($($ty:ty),*) => {$(
            impl Rebuild for $ty {
                const READS: &'static [u64] = &[Anchor::ID];
                fn rebuild(_: &mut World, _: Cleared<'_>) {}
            }
        )*};
    }
    reads_anchor!(Loose, Fragile);

    components! {
        saved: [Anchor],
        derived: [Loose, Fragile],
    }

    pub struct Owning;

    impl Game for Owning {
        type Args = ();
        fn registration() -> Registration {
            let door = super::games::Door::made;
            Registration::new()
                .list(list())
                .page_rows(64)
                .capability(None, door)
        }
        fn setup(w: &mut World, _: &()) {
            for i in 0..5 {
                let (loose, fragile) = (format!("loose {i}"), format!("fragile {i}"));
                w.spawn((Anchor(i), Loose(ManuallyDrop::new(loose)), Fragile(fragile)));
            }
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}
use owning::{Anchor, Fragile, Loose, Owning};

fn owning() -> (Sim, Vec<Entity>) {
    let sim = Sim::new::<Owning>((), 1, Identity::default()).unwrap();
    let mut entities = Vec::new();
    sim.world()
        .query::<&Anchor>()
        .for_each_entity(|entity, _| entities.push(entity));
    (sim, entities)
}

/// Frees what the rows of `Loose` own, which the store never drops.
fn free(sim: &mut Sim, entities: &[Entity]) {
    sim.edit(|w| {
        for entity in entities {
            drop(ManuallyDrop::into_inner(
                w.remove::<Loose>(*entity).unwrap().0,
            ));
        }
    });
}

#[test]
fn a_held_row_refuses_a_page_read_and_a_refused_query_is_refused_again() {
    let (mut sim, entities) = owning();
    sim.edit(|w| {
        // A row held for writing refuses a reader of its whole column.
        let key = w.capability::<games::Door>().0;
        let mut held = w.require_mut::<Anchor>(entities[0]);
        held.0 = 9;
        let refused = catch_unwind(AssertUnwindSafe(|| {
            drop(engine::marks(w, &key).pages::<Anchor>())
        }));
        let why = said(refused.expect_err("a held row's column was read by pages"));
        assert!(why.contains("`Anchor` is written by the borrow"), "{why}");
        held.0 = 10;
        drop(held);
        // A query that failed to take its holds takes none.
        let mut both = w.query::<(&mut Anchor, &mut Anchor)>();
        for _ in 0..2 {
            let refused = catch_unwind(AssertUnwindSafe(|| both.for_each(|(mut a, b)| a.0 = b.0)));
            assert!(
                refused.is_err(),
                "two mutable terms over one column iterated"
            );
        }
        drop(both);
        assert_eq!(w.require::<Anchor>(entities[0]).0, 10);
    });
    assert_eq!(sim.hash(), sim.hash_uncached());
    free(&mut sim, &entities);
}

#[test]
fn a_component_that_is_not_copy_is_cloned_for_a_fork_and_dropped_once() {
    let (mut sim, entities) = owning();
    // `components!` gives a component that is not `Copy` the kind that clones.
    let mut fork = sim.fork(ForkBudget { ticks: 1, bytes: 0 }).unwrap();
    fork.edit(|w| w.require_mut::<Loose>(entities[1]).0.push('!'));
    let ours = sim.world().require::<Loose>(entities[0]).0.as_ptr();
    let theirs = fork.world().require::<Loose>(entities[0]).0.as_ptr();
    assert_ne!(ours, theirs, "a fork's page copy duplicated a row's bytes");
    free(&mut sim, &entities);
    free(&mut fork, &entities);
    // A despawn drops its rows, and a restore the rows of the pages it replaces.
    let (checkpoint, before) = (sim.checkpoint(), sim.hash());
    sim.edit(|w| {
        w.despawn(entities[2]);
        w.spawn((Anchor(9), Fragile("late".to_string())));
        w.require_mut::<Fragile>(entities[0]).0.push('!');
    });
    sim.restore(&checkpoint).unwrap();
    let w = sim.world();
    assert_eq!((w.len(), w.query::<&Anchor>().iter().count()), (5, 5));
    assert_eq!(w.require::<Fragile>(entities[0]).0, "fragile 0");
    assert_eq!(fork.world().require::<Fragile>(entities[2]).0, "fragile 2");
    assert_eq!((sim.hash(), sim.hash_uncached()), (before, before));
}

#[path = "lending.rs"]
mod lending;

#[test]
fn small_paged_map_splits_removes_and_preserves_forks() {
    let mut map = exact_game_core::PagedMap::<u32, u32>::new();
    for i in 0..34 {
        map.insert(i, i);
    }
    let old = map.clone();
    for i in (0..34).rev() {
        assert_eq!(map.remove(&i), Some(i));
    }
    assert!(map.is_empty());
    assert_eq!(old.iter().count(), 34);
    map.insert(7, 9);
    let checkpoint = map.clone();
    map.remove(&7);
    assert_eq!(checkpoint.get(&7), Some(&9));
}
