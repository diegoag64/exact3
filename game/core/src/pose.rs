//! The pose every drawn thing has (LLP 1183.000 F4): a saved [`Transform`], and the
//! [`WorldPose`] derived from it after each tick. These, the relation between
//! parents and children, and what a chain that shears derives, are the core's own
//! list.

use crate::hier::{InHierarchy, Links, WorldMatrix};
use crate::math::Pose;
use crate::{components, Data};

/// Where an entity is: a translation, a rotation and a scale, relative to its
/// parent, or to the world for an entity with none. Saved, and written by `tick`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Transform(pub Pose);

/// Where an entity is in the world: what a renderer reads. For an entity with a
/// parent it is derived after each tick from the chain above it; for a root it
/// reads `Transform` directly with no stored copy (LLP 1183.005 P2). It is
/// engine-owned: a game reads it and does not write it ([`crate::Writable`]).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(debug_assertions, derive(Data))]
pub struct WorldPose(pub Pose);

/// Binds `WorldPose` to read from `Transform` for entities with no own `WorldPose` row.
#[allow(unsafe_code)]
pub(crate) fn bind_fallback(store: &mut exact_game_store::Store) {
    // SAFETY: `Transform` and `WorldPose` are both `#[repr(transparent)]` over `Pose`,
    // so every initialized `Transform` has the exact layout and validity of a `WorldPose`.
    unsafe { store.set_fallback::<Transform, WorldPose>() };
}

components! {
    saved: [Transform],
    engine_saved: [Links],
    engine: [WorldPose, WorldMatrix, InHierarchy],
}
