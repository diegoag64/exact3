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
//! | before | Earliest future threshold read by the scope |
//! | revision | Whole world's marking revision (columns, resources and life) |
//! | hz, dt, world_instance | Nothing: fixed for this world's lifetime |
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
use std::sync::Arc;

/// Which world a [`Read`] reads. Two are equal only when made by one world: a new
/// simulation, a load, an opened checkpoint and a fork each make another world.
/// A rig keeps one beside what it caches from a world, so a cache filled in one
/// world never answers for another whose tick and revision are equal. Holding
/// one keeps its allocation, so equality cannot match a later world. A world
/// makes its identity when a rig first reads it, so a world no rig reads
/// allocates none.
#[derive(Clone)]
pub struct WorldInstance(Arc<()>);

impl WorldInstance {
    pub(crate) fn new() -> WorldInstance {
        WorldInstance(Arc::new(()))
    }
}

impl PartialEq for WorldInstance {
    fn eq(&self, other: &WorldInstance) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for WorldInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WorldInstance")
    }
}

/// A world read without write access, including presentation's marks and epochs.
/// Queries accept only reading terms, and no method reaches a capability whose
/// interior mutability could change saved state. Capabilities publish readable
/// facts as derived components. Change saved state through `World` in a tick or
/// through `Sim::edit` between ticks.
///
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
            r.row(self.world.store.slot::<C>(), entity);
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

    /// Whether the clock is before `tick`. Its scope reruns when that answer changes.
    pub fn before(&self, tick: Tick) -> bool {
        let before = self.world.tick() < tick;
        if let Some(r) = self
            .recorder
            .filter(|r| before && !r.misses(PresentFault::MissTick))
        {
            let tick = tick_key(tick);
            r.wake.set(Some(crate::present::scopes::wake_due));
            let mut reads = if r.active.get() { &r.reads } else { &r.outside }.borrow_mut();
            if let Some(Dependency::Before(earliest)) = reads
                .other
                .iter_mut()
                .find(|dep| matches!(dep, Dependency::Before(_)))
            {
                *earliest = (*earliest).min(tick);
            } else {
                reads.other.push(Dependency::Before(tick));
            }
        }
        before
    }

    /// The world this reads, which no tick or edit changes.
    pub fn world_instance(&self) -> &'w WorldInstance {
        self.world.instance.get_or_init(WorldInstance::new)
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

    /// Rows of `C` marked after `since`, in entity order: index and current
    /// presence. Removed rows remain marked so consumers can remove their copies.
    pub fn marked<C: Stored>(&self, since: Revision) -> impl Iterator<Item = (u32, bool)> + 'w {
        self.column::<C>();
        self.world.store.marked_presence::<C>(since)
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

pub(crate) fn tick_key(tick: Tick) -> (u32, u32) {
    ((tick.0 >> 32) as u32, tick.0 as u32)
}

/// A dependency outside the owning entity's component mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[doc(hidden)]
pub enum Dependency {
    Row(usize, u32),
    Column(usize),
    Resource(usize),
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    Look(u64, u64),
    Life(u32),
    Lives,
    Epoch(u32),
    Tick,
    Revision,
    Reset,
    Before((u32, u32)),
}
impl Dependency {
    pub fn kind(self) -> usize {
        match self {
            Self::Row(..) => 0,
            Self::Column(_) => 1,
            Self::Resource(_) => 2,
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            Self::Look(..) => 2,
            Self::Life(_) => 3,
            Self::Lives => 4,
            Self::Epoch(_) => 5,
            Self::Tick => 6,
            Self::Revision => 7,
            Self::Reset => 8,
            Self::Before(_) => 6,
        }
    }
    pub fn column(self) -> Option<usize> {
        match self {
            Self::Row(c, _) | Self::Column(c) => Some(c),
            _ => None,
        }
    }
}
/// What one scope read: columns of its own entity, a bit each (the first 64 kept
/// inline), and every other dependency.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Dependencies {
    pub first: u64,
    pub own: Vec<u64>,
    pub other: Vec<Dependency>,
}
impl Dependencies {
    pub fn has(&self, slot: usize) -> bool {
        let word = match (slot / 64).checked_sub(1) {
            None => Some(self.first),
            Some(word) => self.own.get(word).copied(),
        };
        word.is_some_and(|w| w >> (slot % 64) & 1 != 0)
    }
    /// The own-column bits, a word for each 64 columns.
    pub fn words(&self) -> impl Iterator<Item = u64> + '_ {
        std::iter::once(self.first).chain(self.own.iter().copied())
    }
    fn mark(&mut self, slot: usize) {
        let Some(word) = (slot / 64).checked_sub(1) else {
            self.first |= 1 << slot;
            return;
        };
        let len = self.own.len().max(word + 1);
        self.own.resize(len, 0);
        self.own[word] |= 1 << (slot % 64);
    }
    pub fn contract(&mut self, own: usize, other: usize) {
        exact_game_store::contract(&mut self.own, own);
        exact_game_store::contract(&mut self.other, other);
    }
    pub fn clear(&mut self) {
        self.first = 0;
        self.own.clear();
        self.other.clear();
    }
}
pub(crate) struct Recorder<'w> {
    pub world: &'w World,
    pub active: Cell<bool>,
    pub wake: Cell<Option<crate::present::Wake>>,
    pub owner: Cell<Option<Entity>>,
    pub reads: RefCell<Dependencies>,
    #[cfg(debug_assertions)]
    pub faults: u64,
    pub outside: RefCell<Dependencies>,
    pub aborted: Cell<bool>,
}
impl Recorder<'_> {
    fn row(&self, slot: usize, entity: Entity) {
        if self.misses(PresentFault::MissRow) {
            return;
        }
        if self.active.get() && self.owner.get() == Some(entity) {
            self.reads.borrow_mut().mark(slot);
        } else {
            self.record(Dependency::Row(slot, entity.index));
        }
    }
    fn misses(&self, _fault: PresentFault) -> bool {
        #[cfg(debug_assertions)]
        return self.faults & (1 << _fault as u32) != 0;
        #[cfg(not(debug_assertions))]
        false
    }
    pub fn record(&self, dep: Dependency) {
        let fault = match dep {
            Dependency::Row(..) => PresentFault::MissRow,
            Dependency::Column(_) => PresentFault::MissColumn,
            Dependency::Resource(_) => PresentFault::MissResource,
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            Dependency::Look(..) => PresentFault::MissResource,
            Dependency::Life(_) | Dependency::Lives => PresentFault::MissLife,
            Dependency::Epoch(_) | Dependency::Reset => PresentFault::MissEpoch,
            Dependency::Tick | Dependency::Before(_) => PresentFault::MissTick,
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
