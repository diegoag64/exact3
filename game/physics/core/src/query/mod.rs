use crate::{EntityKey, ShapeSource};
use exact_game_math::{Pose, Vec3};

#[doc(hidden)]
pub mod geometry;
#[doc(hidden)]
pub mod request;

/// A fixed-orientation query over the rigid tier's accepted placements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Query {
    Ray {
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
    },
    Sweep {
        shape: ShapeSource,
        pose: Pose,
        delta: Vec3,
    },
    OverlapPoint(Vec3),
    OverlapShape {
        shape: ShapeSource,
        pose: Pose,
    },
    OverlapRegion {
        min: Vec3,
        max: Vec3,
    },
    Nearest {
        point: Vec3,
        max_distance: f32,
    },
}

/// Select the layers a collider is on and whether sensors answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryFilter {
    pub layers: u32,
    pub include_sensors: bool,
    pub except: Option<EntityKey>,
}

impl QueryFilter {
    pub const ALL: Self = Self {
        layers: u32::MAX,
        include_sensors: true,
        except: None,
    };
}

/// One collider's answer. For an initial intersection the fraction is zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QueryHit {
    pub collider: EntityKey,
    pub body: EntityKey,
    pub distance: f32,
    pub fraction: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryWork {
    pub refreshed: u64,
    pub movers: u64,
    pub candidates: u64,
    pub parts: u64,
    pub feature_tests: u64,
}
