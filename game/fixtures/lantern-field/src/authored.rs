//! What Lantern Field's scene names beside its components (LLP 1183.004 K6, K8):
//! its prefabs' parameter records and its table's row type, listed once as
//! [`Authored`]. The native export reads the list; the page walks none of it.

use exact_game_core::authoring::{self, Listing};
use exact_game_core::math::Vec3;
use exact_game_core::Data;

/// Where a lantern or a moth stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct At {
    pub at: Vec3,
}

/// Where a wall stands, and its half extents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Wall {
    pub at: Vec3,
    pub half: Vec3,
}

/// The round's tuning, one row a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Tuning {
    #[data(unit = "ticks")]
    pub round: u32,
    #[data(unit = "ticks")]
    pub relight: u16,
    #[data(unit = "ticks")]
    pub bell_cooldown: u16,
    pub bell_radius: f32,
    pub sense_radius: f32,
}

/// The types Lantern Field's content names that its registration does not.
pub struct Authored;

impl authoring::Authored for Authored {
    fn list(to: &mut impl Listing) {
        to.params(Wall::default);
        to.params(At::default);
        to.rows::<Tuning>();
    }
}
