//! The render core's own look.

use exact_game_core::components;
use exact_game_core::math::Pose;

/// Where a look instance is. An instance is not an entity and has no transform, so
/// its pose is a look: it takes a slot of the pose buffer's second range, and is
/// interpolated between ticks as an entity's pose is. An instance with none is
/// drawn at the origin. On an entity it does nothing: an entity has a `Transform`.
#[derive(Clone, Debug, PartialEq)]
pub struct Place(pub Pose);

components! {
    looks: [Place],
}
