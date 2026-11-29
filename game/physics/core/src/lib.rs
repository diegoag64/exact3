//! Shared saved schemas and deterministic solver arithmetic (LLP 1188).
#![forbid(unsafe_code)]

#[cfg(test)]
#[path = "../tests/unit/arithmetic.rs"]
mod arithmetic_tests;

mod admission;
mod authoring;
mod batches;
#[doc(hidden)]
pub mod boundary;
pub mod lanes;
pub mod math;
mod owed;
mod profile;
pub mod query;
mod registration;
mod state;
mod types;
#[doc(hidden)]
pub mod wide;

pub use admission::*;
pub use authoring::*;
pub use batches::Batches;
pub use exact_game_collide::{Collider, Contact, Contacts, Phase};
pub use exact_game_core::Registration;
pub use math::*;
pub use owed::{
    initialised, read_saved, LayoutMigration, Owed, Tier, LAYOUT_MARK, LAYOUT_VERSION, MIGRATIONS,
};
#[cfg(physics_profile)]
pub use profile::Profile;
#[cfg(debug_assertions)]
pub use query::QueryWork;
pub use query::{Query, QueryFilter, QueryHit};
pub use registration::{register_2d, register_3d, rolling_list};
pub use state::*;
pub use types::*;

/// Logical work performed by one session since its counters were reset.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Work {
    pub active_gathers: u64,
    /// Stamp and slot buffer entries a step initialised.
    pub stamped_slots: u64,
    /// Joints a step's joint walk visited.
    pub joint_visits: u64,
    pub constraint_rows: u64,
    pub written_rows: u64,
    pub published_events: u64,
}

#[derive(Default)]
pub struct WorkCell(#[cfg(debug_assertions)] core::cell::Cell<Work>);

impl WorkCell {
    #[inline]
    pub fn bump(&self, _update: impl FnOnce(&mut Work)) {
        #[cfg(debug_assertions)]
        {
            let mut work = self.0.get();
            _update(&mut work);
            self.0.set(work);
        }
    }

    pub fn take(&self) -> Work {
        #[cfg(debug_assertions)]
        return self.0.take();
        #[cfg(not(debug_assertions))]
        Work::default()
    }
}
