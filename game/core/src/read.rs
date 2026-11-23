//! The world, read: what `present` and `view` are given, and what a simulation
//! shows between ticks.

use crate::engine::marks;
use crate::hier::Epochs;
use crate::registry::Resource;
use crate::resources::Res;
use crate::world::World;
use crate::Tick;
use exact_game_store::{Entity, Pages, Query, Reads, Ref, Revision, Stored};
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
#[derive(Clone, Copy)]
pub struct Read<'w> {
    pub(crate) world: &'w World,
    pub(crate) epochs: &'w Epochs,
}

impl<'w> Read<'w> {
    /// An entity's component. `None` when the entity is stale or lacks it.
    #[track_caller]
    pub fn get<C: Stored>(&self, entity: Entity) -> Option<Ref<'w, C>> {
        self.world.store.get(entity)
    }

    /// As [`Read::get`], failing by naming the entity and the component.
    #[track_caller]
    pub fn require<C: Stored>(&self, entity: Entity) -> Ref<'w, C> {
        self.world.store.require(entity)
    }

    /// A query over a tuple of `&C` and `Option<&C>`, in entity order.
    #[track_caller]
    pub fn query<Q: Reads>(&self) -> Query<'w, Q> {
        self.world.store.query()
    }

    /// A resource.
    #[track_caller]
    pub fn resource<R: Resource>(&self) -> Res<'w, R> {
        self.world.resources.get()
    }

    /// The tick that runs next: the number of ticks run.
    pub fn tick(&self) -> Tick {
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
        self.world.alive(entity)
    }

    /// Whether an entity has a component.
    pub fn has<C: Stored>(&self, entity: Entity) -> bool {
        self.world.has::<C>(entity)
    }

    /// How many entities are alive.
    pub fn len(&self) -> usize {
        self.world.len()
    }

    pub fn is_empty(&self) -> bool {
        self.world.is_empty()
    }

    /// The world's history, which presentation reads and a tick does not: each as
    /// the [`Marks`](crate::engine::Marks) method of its name.
    pub fn revision(&self) -> Revision {
        marks(self.world, &self.world.key).revision()
    }

    pub fn changed<C: Stored>(&self, since: Revision) -> impl Iterator<Item = Entity> + 'w {
        marks(self.world, &self.world.key).changed::<C>(since)
    }

    /// Each row of `C` marked after `since`, in entity order: its index, and
    /// whether it holds a value now. A row that was written and a row that was
    /// removed are both marked, so a consumer that keeps something for each row
    /// learns here that one is gone. It yields the marked rows and no other.
    pub fn marked<C: Stored>(&self, since: Revision) -> impl Iterator<Item = (u32, bool)> + 'w {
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
        marks(self.world, &self.world.key).changed_pages::<C>(since)
    }

    pub fn changed_subtrees(&self, since: Revision) -> Vec<Entity> {
        marks(self.world, &self.world.key).changed_subtrees(since)
    }

    #[track_caller]
    pub fn pages<C: Stored>(&self) -> Pages<'w, C> {
        marks(self.world, &self.world.key).pages()
    }
}
