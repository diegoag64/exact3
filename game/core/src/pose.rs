//! The pose every drawn thing has (LLP 1183.000 F4): a saved [`Transform`], and the
//! [`WorldPose`] derived from it after each tick. These, the relation between
//! parents and children, and what a chain that shears derives, are the core's own
//! list.

use crate::hier::{InHierarchy, Links, WorldMatrix};
use crate::math::Pose;
use crate::{components, Data};

/// Where an entity is: a translation, a rotation and a scale, relative to its
/// parent, or to the world for an entity with none. Saved, and written by `tick`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Transform(pub Pose);

/// Where an entity is in the world: what a renderer reads. It is derived after
/// each tick for the subtrees whose transforms or parents the tick changed, and
/// marked then, so a consumer reads the pages that changed. It is engine-owned: a
/// game reads it and does not write it ([`crate::Writable`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(debug_assertions, derive(Data))]
pub struct WorldPose(pub Pose);

components! {
    saved: [Transform],
    engine_saved: [Links],
    engine: [WorldPose, WorldMatrix, InHierarchy],
}
