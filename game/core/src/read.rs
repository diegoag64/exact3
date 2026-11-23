//! The world, read: what `present` and `view` are given, and what a simulation
//! shows between ticks.
//!
//! | Read method | What the running scope records |
//! |---|---|
//! | get, require, has | Component row: own column mask or other entity/column |
//! | query (iteration, reduction, with/without) | Whole term and filter columns |
//! | pages, changed, marked, changed_pages | Whole component column |
//! | resource | Resource slot |
//! | alive | Entity life |
//! | len, is_empty | Allocator life column |
//! | parent | Links row |
//! | children, descendants | Whole Links column |
//! | changed_subtrees | Whole WorldPose, InHierarchy and Links columns; allocator life |
//! | pose_epoch | Entity's break epoch and life |
//! | epochs_start_over | Restore lifecycle (every scope reruns on restore) |
//! | tick | Tick |
//! | revision | Whole world's marking revision (columns, resources and life) |
//! | hz, dt | Nothing: fixed for this world's lifetime |
//! `each<C>` also reads its supplied C row and membership.
//! Reads made with no running scope belong to the whole present, at acquisition.
//! A closure is a function of its handle reads and the reads before it. Values
//! carried between closures through a cell are not followed; the proof catches them.
//! Settings are an implicit input to every scope; a change runs every scope.

use crate::engine::marks;
use crate::hier::Epochs;
use crate::registry::Resource;
use crate::resources::Res;
use crate::world::World;
use crate::{PresentFault, Tick};
use exact_game_store::{Entity, Pages, Query, Reads, Ref, Revision, Stored};
use std::cell::{Cell, RefCell};
use std::ops::Range;

/// A world that can only be read. Nothing reached through it writes a row, a
/// resource or the outbox: there is no `get_mut`, and a query takes terms that
/// read (`&C`, `Option<&C>`), so a `&mut C` term does not compile. It also reads
/// what only presentation sees: the world's marks and pages, and the pose epochs
/// ([`Read::pose_epoch`]).
///
/// It reaches no capability. A capability may keep what it saves behind interior
/// mutability, which a shared reference would let `present` change, and the hash
/// with it. A capability that presentation reads publishes what it shows as
/// derived components, written where it steps; a `Read` reads those as it reads
/// any component (`get`, `query`, `changed`, `pages`).
///
/// Saved state is changed in `tick`, through `&mut World`; between ticks, a test or
/// a tool changes it through `Sim::edit`.
/// A game cannot replace the engine's query observer.
/// ```compile_fail
/// use exact_game_core::{Read, Transform};
/// fn replace(w: &Read, observer: &dyn exact_game_store::ReadObserver) {
///     let _ = w.query::<&Transform>().observe(observer);
/// }
/// ```
/// ```
/// use exact_game_core::{Read, Transform};
/// fn read(w: &Read) { w.query::<&Transform>().for_each(|_| {}); }
/// ```
#[derive(Clone, Copy)]
pub struct Read<'w> {
    pub(crate) world: &'w World,
    pub(crate) epochs: &'w Epochs,
    pub(crate) recorder: Option<&'w Recorder<'w>>,
}

impl<'w> Read<'w> {
    pub(crate) fn record(&self, dep: Dependency) {
        if let Some(r) = self.recorder {
            r.record(dep);
        }
    }
    pub(crate) fn column<C: Stored>(&self) {
        if self.recorder.is_some() {
            self.record(Dependency::Column(self.world.store.slot::<C>()));
        }
    }
    pub(crate) fn row<C: Stored>(&self, entity: Entity) {
        if let Some(r) = self.recorder {
            if r.misses(PresentFault::MissRow) {
                return;
            }
            let slot = self.world.store.slot::<C>();
            if r.active.get() && r.owner.get() == Some(entity) {
                let mut reads = r.reads.borrow_mut();
                let len = reads.own.len().max(slot / 64 + 1);
                reads.own.resize(len, 0);
                reads.own[slot / 64] |= 1 << (slot % 64);
            } else {
                r.record(Dependency::Row(slot, entity.index));
            }
        }
    }

    /// An entity's component. `None` when the entity is stale or lacks it.
    #[track_caller]
    pub fn get<C: Stored>(&self, entity: Entity) -> Option<Ref<'w, C>> {
        self.row::<C>(entity);
        self.world.store.get(entity)
    }

    /// As [`Read::get`], failing by naming the entity and the component.
    #[track_caller]
    pub fn require<C: Stored>(&self, entity: Entity) -> Ref<'w, C> {
        self.row::<C>(entity);
        self.world.store.require(entity)
    }

    /// A query over a tuple of `&C` and `Option<&C>`, in entity order.
    #[track_caller]
    pub fn query<Q: Reads>(&self) -> Query<'w, Q> {
        match self.recorder {
            Some(r) => self.world.store.observed_query(r),
            None => self.world.store.query(),
        }
    }

    /// A resource.
    #[track_caller]
    pub fn resource<R: Resource>(&self) -> Res<'w, R> {
        let value = self.world.resources.get();
        if let Some(r) = self.recorder {
            let slot = self
                .world
                .schema
                .resources
                .iter()
                .position(|r| r.id == R::ID)
                .unwrap();
            r.record(Dependency::Resource(slot));
        }
        value
    }

    /// The tick that runs next: the number of ticks run.
    pub fn tick(&self) -> Tick {
        self.record(Dependency::Tick);
        self.world.tick()
    }

    /// Ticks a second.
    pub fn hz(&self) -> u32 {
        self.world.hz()
    }

    /// One fixed step, in seconds.
    pub fn dt(&self) -> f32 {
        self.world.dt()
    }

    /// Whether the handle names an entity that is alive.
    pub fn alive(&self, entity: Entity) -> bool {
        self.record(Dependency::Life(entity.index));
        self.world.alive(entity)
    }

    /// Whether an entity has a component.
    pub fn has<C: Stored>(&self, entity: Entity) -> bool {
        self.row::<C>(entity);
        self.world.has::<C>(entity)
    }

    /// How many entities are alive.
    pub fn len(&self) -> usize {
        self.record(Dependency::Lives);
        self.world.len()
    }

    pub fn is_empty(&self) -> bool {
        self.record(Dependency::Lives);
        self.world.is_empty()
    }

    /// The world's history, which presentation reads and a tick does not: each as
    /// the [`Marks`](crate::engine::Marks) method of its name.
    pub fn revision(&self) -> Revision {
        self.record(Dependency::Revision);
        marks(self.world, &self.world.key).revision()
    }

    pub fn changed<C: Stored>(&self, since: Revision) -> impl Iterator<Item = Entity> + 'w {
        self.column::<C>();
        marks(self.world, &self.world.key).changed::<C>(since)
    }

    /// Each row of `C` marked after `since`, in entity order: its index, and
    /// whether it holds a value now. A row that was written and a row that was
    /// removed are both marked, so a consumer that keeps something for each row
    /// learns here that one is gone. It yields the marked rows and no other.
    pub fn marked<C: Stored>(&self, since: Revision) -> impl Iterator<Item = (u32, bool)> + 'w {
        self.column::<C>();
        let store = &self.world.store;
        let present = |index| store.at(index).is_some_and(|entity| store.has::<C>(entity));
        let marked = store.marked::<C>(since);
        marked.map(move |index| (index, present(index)))
    }

    /// Each page of `C` with a row marked after `since`: its number, and the rows
    /// from its first marked row to its last.
    pub fn changed_pages<C: Stored>(
        &self,
        since: Revision,
    ) -> impl Iterator<Item = (usize, Range<usize>)> + 'w {
        self.column::<C>();
        marks(self.world, &self.world.key).changed_pages::<C>(since)
    }

    pub fn changed_subtrees(&self, since: Revision) -> Vec<Entity> {
        self.column::<crate::WorldPose>();
        self.column::<crate::hier::InHierarchy>();
        self.column::<crate::hier::Links>();
        self.record(Dependency::Lives);
        marks(self.world, &self.world.key).changed_subtrees(since)
    }

    #[track_caller]
    pub fn pages<C: Stored>(&self) -> Pages<'w, C> {
        self.column::<C>();
        marks(self.world, &self.world.key).pages()
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "tests/read_lifecycle.rs"]
mod lifecycle_tests;

/// A dependency outside the owning entity's component mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[doc(hidden)]
pub enum Dependency {
    Row(usize, u32),
    Column(usize),
    Resource(usize),
    Life(u32),
    Lives,
    Epoch(u32),
    Tick,
    Revision,
    Reset,
}
impl Dependency {
    pub fn kind(self) -> usize {
        match self {
            Self::Row(..) => 0,
            Self::Column(_) => 1,
            Self::Resource(_) => 2,
            Self::Life(_) => 3,
            Self::Lives => 4,
            Self::Epoch(_) => 5,
            Self::Tick => 6,
            Self::Revision => 7,
            Self::Reset => 8,
        }
    }
    pub fn column(self) -> Option<usize> {
        match self {
            Self::Row(c, _) | Self::Column(c) => Some(c),
            _ => None,
        }
    }
}
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Dependencies {
    pub own: Vec<u64>,
    pub other: Vec<Dependency>,
}
impl Dependencies {
    pub fn has(&self, slot: usize) -> bool {
        self.own
            .get(slot / 64)
            .is_some_and(|w| w >> (slot % 64) & 1 != 0)
    }
    pub fn contract(&mut self, own: usize, other: usize) {
        exact_game_store::contract(&mut self.own, own);
        exact_game_store::contract(&mut self.other, other);
    }
    pub fn clear(&mut self) {
        self.own.fill(0);
        self.other.clear();
    }
}
pub(crate) struct Recorder<'w> {
    pub world: &'w World,
    pub active: Cell<bool>,
    pub owner: Cell<Option<Entity>>,
    pub reads: RefCell<Dependencies>,
    pub faults: u64,
    pub outside: RefCell<Dependencies>,
    pub aborted: Cell<bool>,
}
impl Recorder<'_> {
    fn misses(&self, fault: PresentFault) -> bool {
        cfg!(debug_assertions) && self.faults & (1 << fault as u32) != 0
    }
    pub fn record(&self, dep: Dependency) {
        let fault = match dep {
            Dependency::Row(..) => PresentFault::MissRow,
            Dependency::Column(_) => PresentFault::MissColumn,
            Dependency::Resource(_) => PresentFault::MissResource,
            Dependency::Life(_) | Dependency::Lives => PresentFault::MissLife,
            Dependency::Epoch(_) | Dependency::Reset => PresentFault::MissEpoch,
            Dependency::Tick => PresentFault::MissTick,
            Dependency::Revision => PresentFault::MissRevision,
        };
        if !self.misses(fault) {
            let mut reads = if self.active.get() {
                &self.reads
            } else {
                &self.outside
            }
            .borrow_mut();
            if !reads.other.contains(&dep) {
                reads.other.push(dep);
            }
        }
    }
}
impl exact_game_store::ReadObserver for Recorder<'_> {
    fn column(&self, id: u64) {
        let slot = self
            .world
            .schema
            .columns
            .iter()
            .position(|c| c.id == id)
            .unwrap();
        self.record(Dependency::Column(slot));
    }
}

#[cfg(test)]
#[path = "tests/read_routes.rs"]
mod route_tests;

/// Restores recording even when a game catches the scope's unwind.
pub(crate) struct Recording<'a, 'w>(pub &'a Recorder<'w>);
impl Drop for Recording<'_, '_> {
    fn drop(&mut self) {
        self.0.active.set(false);
        if std::thread::panicking() {
            self.0.aborted.set(true);
        }
    }
}
