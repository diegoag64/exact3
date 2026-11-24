//! Entities made from rows in bytes (LLP 1183.004 K22), as one transaction: a
//! staging borrows its world from the first row to the commit, so nothing can
//! spawn, despawn, restore, load or fork between them. Each row is read apart
//! from the world, as a load reads its columns, for an entity named by its
//! ordinal in the batch; the commit spawns the batch and installs every row,
//! where nothing can refuse.
//!
//! The world cannot change while a staging is open:
//!
//! ```compile_fail,E0499
//! fn stale(w: &mut exact_game_core::World, e: exact_game_core::Entity) {
//!     let staging = w.staging(1).unwrap();
//!     w.despawn(e);
//!     staging.commit();
//! }
//! ```
//!
//! ```compile_fail,E0499
//! fn two(w: &mut exact_game_core::World) {
//!     let one = w.staging(1).unwrap();
//!     let other = w.staging(1).unwrap();
//!     one.commit();
//! }
//! ```

use crate::data::DecodeError;
use crate::world::World;
use exact_game_store::{Entity, Staged};

/// Why a row was not staged. The world is not written either way, and the
/// staging is as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unstaged {
    /// No saved column the game writes has this id: none is registered, or it
    /// is derived, or the engine writes it.
    Column(u64),
    /// The column's reader refused the bytes, or they hold more than one value.
    Row(DecodeError),
}

/// Rows read for the next entities of a world, which it holds until they are
/// committed ([`World::staging`]). Dropped without a commit, it writes nothing
/// and drops its rows.
#[must_use = "a staging writes nothing until it is committed"]
pub struct Staging<'w> {
    world: &'w mut World,
    staged: Staged,
}

impl World {
    /// A staging for the next `n` entities this world gives; none when the
    /// entity space has no room for them.
    pub fn staging(&mut self, n: u32) -> Option<Staging<'_>> {
        let staged = self.store.staging(n)?;
        Some(Staging {
            world: self,
            staged,
        })
    }
}

impl Staging<'_> {
    /// The handle the batch's `k`-th entity takes.
    ///
    /// # Panics
    /// When `k` is past the batch.
    pub fn entity(&self, k: u32) -> Entity {
        self.staged.entity(k)
    }

    /// The world, to read while staging.
    pub fn world(&self) -> &World {
        self.world
    }

    /// Reads one row of the saved column `id` from exactly `bytes`, its
    /// canonical encoding in this build's layout, for the batch's `k`-th
    /// entity. Refused, with nothing staged: a column that is not saved and
    /// written by the game (named by its id), and bytes its reader refuses or
    /// that hold more than its one value.
    ///
    /// # Panics
    /// When `k` is past the batch.
    #[track_caller]
    pub fn stage(&mut self, id: u64, k: u32, bytes: &[u8]) -> Result<(), Unstaged> {
        let schema = &self.world.schema;
        let found = schema
            .saved
            .binary_search_by_key(&id, |&i| schema.columns[i].id)
            .map(|at| schema.saved[at])
            .ok()
            .filter(|&slot| schema.columns[slot].writer == crate::registry::By::Game);
        let slot = found.ok_or(Unstaged::Column(id))?;
        let store = &self.world.store;
        store
            .stage(&mut self.staged, slot, k, bytes)
            .map_err(Unstaged::Row)
    }

    /// Spawns the batch's entities, in order, each a break as a spawn is, and
    /// installs every staged row, by entity and then by column. Gives the
    /// entities.
    pub fn commit(self) -> Vec<Entity> {
        let made = self.world.store.commit(self.staged);
        self.world.hier.breaks.get_mut().extend(&made);
        made
    }
}
