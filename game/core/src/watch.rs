//! A watch on named rows (LLP 1183.003 T8): why a value is what it is.
//!
//! A watch is its host's, and exists in development builds only: it is in no
//! save, no hash and no checkpoint, and a simulation opened from a checkpoint has
//! none. A restore keeps a watch, and is an entry of its record.

use crate::sim::Sim;
use std::panic::Location;

#[cfg(all(debug_assertions, not(doctest)))]
pub(crate) use dev::Tools;
#[cfg(all(debug_assertions, not(doctest)))]
pub use dev::{RowChange, WatchId};

/// A row's canonical bytes, or `None` where it is absent.
type Bytes = Option<Vec<u8>>;

/// What a simulation tells its presentation readers and development tools.
impl Sim {
    /// Notes where the world's revision stands as a tick begins. A poisoned
    /// store is left for the tick to refuse.
    #[inline]
    pub(crate) fn begin(&mut self) {
        #[cfg(all(debug_assertions, not(doctest)))]
        if self.world.store.poisoned().is_none() {
            self.tools.began = crate::engine::marks(&self.world, &self.world.key).revision();
        }
    }

    /// Gathers what the tools saw of a tick (`ticked`) or of an edit: the changes
    /// to watched rows, and after a tick what its warnings read.
    #[inline]
    pub(crate) fn noted(&mut self, _ticked: bool) {
        #[cfg(all(debug_assertions, not(doctest)))]
        self.gather(_ticked);
    }

    /// What each watched row holds, as a restore begins.
    #[inline]
    #[track_caller]
    pub(crate) fn before_restore(&self) -> Vec<Bytes> {
        #[cfg(all(debug_assertions, not(doctest)))]
        return self.watched_rows(Location::caller());
        #[cfg(not(debug_assertions))]
        Vec::new()
    }

    /// Enters a restore in each watch's record, with what its row held before
    /// and holds now, at the line that asked for the restore.
    #[inline]
    pub(crate) fn restored(&mut self, _before: Vec<Bytes>, _at: &'static Location<'static>) {
        self.looks()
            .restarts
            .borrow_mut()
            .event(crate::restarts::Event::Restored(self.tick()));
        #[cfg(all(debug_assertions, not(doctest)))]
        self.enter_restore(_before, _at);
    }
}

#[cfg(all(debug_assertions, not(doctest)))]
mod dev {
    use super::{Bytes, Sim};
    use crate::data::{Reader, Shape};
    use crate::{Component, Lifetime, Tick};
    use exact_game_store::{Entity, Fault, How, Revision, Stored};
    use std::panic::Location;

    /// Names one watch of one simulation.
    #[derive(Clone, Debug, PartialEq)]
    pub struct WatchId(Lifetime, u32);
    impl Eq for WatchId {}

    /// One change to a watched row.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct RowChange {
        /// The tick that made the change. For one made between ticks (an edit, a
        /// restore), the tick that runs next.
        pub tick: Tick,
        pub how: How,
        /// The row's value before and after, rendered by the shape a save gives
        /// the component. `None` where the row was absent.
        pub before: Option<String>,
        pub after: Option<String>,
        /// The line that took the guard, or made the call.
        pub at: &'static Location<'static>,
    }

    /// What a simulation keeps for the tools that tell why.
    #[derive(Default)]
    pub(crate) struct Tools {
        watches: Vec<Watch>,
        next: u32,
        /// The world's revision when the last tick began.
        pub began: Revision,
        pub streaks: Vec<bool>,
        pub resource_bytes: crate::data::Writer,
        pub warnings: Vec<crate::warn::Warning>,
    }

    struct Watch {
        id: WatchId,
        /// The component's column, its id, and its optional fallback column.
        slot: usize,
        component: u64,
        fallback: Option<(usize, u64)>,
        index: u32,
        shape: Shape,
        changes: Vec<RowChange>,
    }

    impl Watch {
        fn enter(&mut self, tick: Tick, how: How, values: (Bytes, Bytes), at: &'static Location) {
            let render = |bytes: Bytes| {
                let mut text = String::new();
                let rendered = self.shape.render(&mut Reader::new(&bytes?), &mut text);
                rendered.expect("a row's own encoding is read by its shape");
                Some(text)
            };
            let (before, after) = (render(values.0), render(values.1));
            self.changes.push(RowChange {
                tick,
                how,
                before,
                after,
                at,
            });
        }
    }

    impl Sim {
        pub(super) fn gather(&mut self, ticked: bool) {
            let tick = Tick(self.world.tick - ticked as u64);
            if !self.tools.watches.is_empty() {
                for wrote in self.world.store.wrote() {
                    let row = (wrote.component, wrote.index);
                    for watch in self.tools.watches.iter_mut() {
                        let direct = (watch.component, watch.index) == row;
                        let via_fallback = !direct
                            && watch
                                .fallback
                                .is_some_and(|(_, id)| (id, watch.index) == row)
                            && !self.world.store.own_has_slot(watch.slot, watch.index);
                        if direct || via_fallback {
                            let values = (wrote.before.clone(), wrote.after.clone());
                            watch.enter(tick, wrote.how, values, wrote.at);
                        }
                    }
                }
            }
            crate::warn::gather(self);
            if ticked {
                crate::warn::after_tick(self, tick);
            }
        }

        pub(super) fn watched_rows(&self, at: &'static Location<'static>) -> Vec<Bytes> {
            let row = |watch: &Watch| self.world.store.column_encoded(watch.slot, watch.index, at);
            self.tools.watches.iter().map(row).collect()
        }

        pub(super) fn enter_restore(&mut self, before: Vec<Bytes>, at: &'static Location<'static>) {
            let (tick, store) = (self.tick(), &self.world.store);
            if store.work().fault(Fault::WatchForgetsRestore) {
                return;
            }
            self.tools.streaks.clear();
            self.tools.began = crate::engine::marks(&self.world, &self.world.key).revision();
            store.work().ties();
            for (watch, before) in self.tools.watches.iter_mut().zip(before) {
                let after = store.column_encoded(watch.slot, watch.index, at);
                watch.enter(tick, How::Restored, (before, after), at);
            }
        }

        /// Watches a saved row or a core pose across writes and restores.
        /// Refuses dead entities, unregistered types and derived rows without a codec.
        pub fn watch<C: Stored>(&mut self, entity: Entity) -> WatchId {
            self.whole();
            let name = std::any::type_name::<C>();
            assert!(
                self.world.alive(entity),
                "entity {entity} is not alive, so it has no row of `{name}` to watch: watch \
                 an entity that is"
            );
            let columns = self.world.store.columns();
            let slot = columns.iter().position(|c| c.kind().id() == C::ID);
            let slot = slot.unwrap_or_else(|| {
                panic!(
                    "`{name}` belongs to a list this game does not register; add its crate's \
                     `list()` to the game's registration"
                )
            });
            let shape = columns[slot].kind().shape().unwrap_or_else(|| match C::ID {
                crate::WorldPose::ID => columns[slot].watch_as::<crate::WorldPose>(),
                crate::WorldMatrix::ID => columns[slot].watch_as::<crate::WorldMatrix>(),
                _ => panic!("`{name}` has no watch codec: watch the saved component it reads"),
            });
            let fallback = self
                .world
                .store
                .fallback(slot)
                .map(|fb| (fb, columns[fb].kind().id()));
            columns[slot].watch(entity.index);
            if let Some((fb, _)) = fallback {
                columns[fb].watch(entity.index);
            }
            let id = WatchId(self.lifetime().clone(), self.tools.next);
            self.tools.next += 1;
            self.tools.watches.push(Watch {
                id: id.clone(),
                slot,
                component: C::ID,
                fallback,
                index: entity.index,
                shape,
                changes: Vec::new(),
            });
            id
        }

        fn watch_at(&self, id: &WatchId) -> usize {
            self.whole();
            let foreign = self.world.store.work().fault(Fault::WatchOtherHistory);
            assert!(
                foreign || &id.0 == self.lifetime(),
                "watch belongs to another simulation: use its simulation's watch ID"
            );
            let found = self
                .tools
                .watches
                .iter()
                .position(|watch| watch.id.1 == id.1);
            found.unwrap_or_else(|| {
                panic!("{id:?} is no watch of this simulation: it was ended, or is another's")
            })
        }

        /// Ends a watch and drops its record.
        ///
        /// # Panics
        /// When the watch was ended already, or is another simulation's.
        pub fn unwatch(&mut self, id: &WatchId) {
            let watch = self.tools.watches.remove(self.watch_at(id));
            let columns = self.world.store.columns();
            columns[watch.slot].unwatch(watch.index);
            if let Some((fb, _)) = watch.fallback {
                columns[fb].unwatch(watch.index);
            }
        }

        /// A watch's record: each change to its row since the watch began, in
        /// order.
        ///
        /// # Panics
        /// When the watch was ended, or is another simulation's.
        pub fn watched(&self, id: &WatchId) -> &[RowChange] {
            &self.tools.watches[self.watch_at(id)].changes
        }
    }
}
