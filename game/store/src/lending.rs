//! One writer at a time, with copies of the other rows from the live page table.
use crate::{Column, Entity, Mut, Store, Stored};
use std::marker::PhantomData;

/// Copies other rows during a lending traversal. The current row is refused:
/// read it through the writer. Non-`Copy` components use the guarded APIs.
pub struct OtherRows<'a, C> {
    store: &'a Store,
    column: &'a Column,
    current: Entity,
    marker: PhantomData<&'a C>,
}
impl<C: Stored + Copy> OtherRows<'_, C> {
    /// Copies a present row with the requested generation; stale or absent rows
    /// return `None`. Reading the current row is refused even before its write.
    pub fn get(&self, entity: Entity) -> Option<C> {
        if !self.store.alive(entity) || !self.column.has(entity.index) {
            return None;
        }
        if entity == self.current && !self.store.work().fault(crate::Fault::ReadCurrentRow) {
            current_row();
        }
        // SAFETY: the traversal holds every present row exclusively and lends
        // one writer at a time. This row is present, of C, and not that writer's.
        // Copy runs no user code, and the live table observes earlier COW writes.
        Some(unsafe { self.column.row(entity.index).cast::<C>().read() })
    }

    /// Walks the other present rows in entity order, copying their current values.
    pub fn iter(&self) -> impl Iterator<Item = (Entity, C)> + '_ {
        (0..self.store.len).filter_map(|index| {
            let entity = self.store.at(index)?;
            if entity == self.current {
                return None;
            }
            self.get(entity).map(|value| (entity, value))
        })
    }
}
impl Store {
    /// Lends one writer and an other-row reader to each callback, in entity order.
    /// The column stays exclusive throughout; neither handle can escape its call.
    ///
    /// ```compile_fail,E0521
    /// use exact_game_store::{Store, Stored};
    /// fn escape<C: Stored + Copy>(s: &Store) {
    ///     let mut held = None;
    ///     s.for_each_with::<C>(|_, writer, _| held = Some(writer));
    /// }
    /// ```
    #[track_caller]
    pub fn for_each_with<C: Stored + Copy>(
        &self,
        mut each: impl for<'a> FnMut(Entity, Mut<'a, C>, OtherRows<'a, C>),
    ) {
        let column = self.column::<C>();
        self.query::<&mut C>().for_each_entity(|entity, writer| {
            each(
                entity,
                writer,
                OtherRows {
                    store: self,
                    column,
                    current: entity,
                    marker: PhantomData,
                },
            );
        });
    }
}
macro_rules! refusals {
    ($name:ident() = $code:literal: $message:literal;) => {
        #[cold]
        fn $name() -> ! {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            panic!($message);
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            exact_game_data::refusal::raise_refusal(exact_game_data::refusal::Refusal {
                code: $code,
                arguments: Vec::new(),
            });
        }
    };
}
refusals! {
    current_row() = "E0461": "the reader cannot copy the current row; read it through the writer";
}
