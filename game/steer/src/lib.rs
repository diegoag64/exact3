//! Pure deterministic steering functions and batched spatial schooling (LLP 1183.000 C5).
//!
//! Every function takes poses and arguments and returns a [`Steer`]. Nothing here
//! is saved, stepped, or written to the world.
//!
//! # Nothing here writes the world
//!
//! [`school_each`] takes a read-only [`View`](exact_game_spatial::View), never `&mut World`:
//! ```compile_fail,E0308
//! use exact_game_core::{Entity, World};
//! use exact_game_steer::{school_each, SchoolRule, Steer};
//! fn bad(w: &mut World, m: &[Entity], r: &SchoolRule, out: &mut [Steer]) { school_each(w, m, r, out); }
//! ```
//! ```
//! use exact_game_core::{Entity, World};
//! use exact_game_steer::{school_each, SchoolRule, Steer};
//! fn good(w: &mut World, m: &[Entity], r: &SchoolRule, out: &mut [Steer]) {
//!     school_each(&exact_game_spatial::of(w), m, r, out);
//! }
//! ```
//!
//! [`wander`] takes a roll function and cannot be handed `&World` or `&mut World`:
//! ```compile_fail,E0277
//! use exact_game_core::{math::Pose, World};
//! use exact_game_steer::{wander, Limits};
//! fn bad(w: &World, lim: Limits) { let _ = wander(Pose::IDENTITY, w, lim); }
//! ```
//! ```compile_fail,E0277
//! use exact_game_core::{math::Pose, World};
//! use exact_game_steer::{wander, Limits};
//! fn bad_mut(w: &mut World, lim: Limits) { let _ = wander(Pose::IDENTITY, w, lim); }
//! ```
//!
//! [`Plane`], [`Steer`], and [`SchoolRule`] are `#[non_exhaustive]` with constructors:
//! ```compile_fail,E0004
//! use exact_game_steer::Plane;
//! fn bad(p: Plane) -> u8 { match p { Plane::Xy => 0, Plane::Xz => 1 } }
//! ```
//! ```compile_fail,E0639
//! use exact_game_core::math::{Quat, Vec3};
//! use exact_game_steer::Steer;
//! let _ = Steer { velocity: Vec3::ZERO, facing: Quat::IDENTITY };
//! ```
//! ```compile_fail,E0639
//! use exact_game_spatial::Filter;
//! use exact_game_steer::{Limits, SchoolRule};
//! let _ = SchoolRule { radius: 4.0, max_neighbours: 8, separation_radius: 1.0, separation: 1.0, alignment: 1.0, cohesion: 1.0, filter: Filter::ALL, limits: Limits::new(5.0, 4.0, 60) };
//! ```
//! ```
//! use exact_game_core::{math::{Pose, Quat, Vec3}, Entity, World};
//! use exact_game_steer::{wander, Limits, Plane, SchoolRule, Steer};
//! fn good(w: &World, e: Entity, p: Plane, lim: Limits) {
//!     let _ = wander(Pose::IDENTITY, |i| w.roll_n(e, "exact.steer.wander", i), lim);
//!     let _ = match p { Plane::Xy => 0, Plane::Xz => 1, _ => 2 };
//!     let _ = (Steer::new(Vec3::ZERO, Quat::IDENTITY), SchoolRule::new(4.0, 8, lim));
//! }
//! ```
#![forbid(unsafe_code)]

mod behaviours;
mod motion;
mod refusal;
mod school;

pub use behaviours::{
    arrive, avoid, blend_priority, blend_weighted, evade, flee, follow, pursue, seek, wander,
};
pub use motion::UNIT_TOLERANCE;
pub use school::{school_each, school_each_buffered, SchoolRule, SchoolScratch};
#[cfg(debug_assertions)]
pub use school::{school_each_counted, SchoolWork};

use exact_game_math::{Quat, Vec3};

/// Motion wanted this tick: world velocity (units/s) and post-turn unit facing.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Steer {
    pub velocity: Vec3,
    pub facing: Quat,
}
impl Steer {
    /// Zero velocity with `Quat::IDENTITY` facing.
    pub const ZERO: Self = Self::new(Vec3::ZERO, Quat::IDENTITY);
    /// Creates a steering output with world `velocity` (units/s) and post-turn `facing`.
    pub const fn new(velocity: Vec3, facing: Quat) -> Self {
        Self { velocity, facing }
    }
}

/// Steering plane for flat motion: exact zero velocity along [`Plane::normal`] and zero tilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Plane {
    /// 2D game plane (`XY`, normal `+Z`): `Quat::IDENTITY` faces `+X`.
    Xy,
    /// 3D ground plane (`XZ`, normal `+Y`): `Quat::IDENTITY` faces `-Z`.
    Xz,
}
impl Plane {
    /// Unit normal of the plane.
    pub const fn normal(self) -> Vec3 {
        match self {
            Plane::Xy => Vec3::Z,
            Plane::Xz => Vec3::Y,
        }
    }
    /// Forward direction at `Quat::IDENTITY` in this plane.
    pub const fn forward(self) -> Vec3 {
        match self {
            Plane::Xy => Vec3::X,
            Plane::Xz => Vec3::new(0.0, 0.0, -1.0),
        }
    }
}

/// Seeded defect for development-only acceptance tests (LLP 1177.010 W1).
#[cfg(debug_assertions)]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fault {
    #[default]
    None,
    Overshoot,
    PitchInPlane,
    NoLead,
    ScanAllMovers,
    IndexOrder,
    OverwriteFilter,
    NarrowSchoolWeights,
    UnclampedBlend,
    UnnormalizedBlend,
    LoneBlendRecomputes,
    PriorityLastWins,
    PriorityUnchecked,
    PriorityIgnoresTurn,
    BareRefusal,
    AvoidIgnored,
    AvoidUncapped,
    AvoidSlowsClear,
    FollowStuck,
    NarrowDistance,
    FreshNeighbourLists,
    CheckAllSchoolPoses,
    ShrinkNeighbourLists,
    KeepSchoolProjection,
}

/// Motion limits, optional steering plane, and fixed tick rate of a mover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    max_speed: f32,
    turn_rate: f32,
    plane: Option<Plane>,
    hz: u32,
    #[cfg(debug_assertions)]
    pub(crate) fault: Fault,
}

impl Limits {
    /// Creates 3D limits at `hz` ticks a second. Refuses negative/non-finite rates or `hz == 0`.
    pub fn new(max_speed: f32, turn_rate: f32, hz: u32) -> Self {
        motion::check_ge0("max_speed", max_speed);
        motion::check_ge0("turn_rate", turn_rate);
        if hz == 0 {
            refusal::hz_zero(hz);
        }
        Self {
            max_speed,
            turn_rate,
            plane: None,
            hz,
            #[cfg(debug_assertions)]
            fault: Fault::None,
        }
    }
    /// Restricts steering to `plane` (exact zero normal velocity and out-of-plane tilt).
    pub const fn in_plane(mut self, plane: Plane) -> Self {
        self.plane = Some(plane);
        self
    }
    /// Sets or clears the steering plane (`None` for 3D space).
    pub const fn with_plane(mut self, plane: Option<Plane>) -> Self {
        self.plane = plane;
        self
    }
    /// Maximum linear speed (units/s).
    pub const fn max_speed(&self) -> f32 {
        self.max_speed
    }
    /// Maximum angular turn rate (rad/s).
    pub const fn turn_rate(&self) -> f32 {
        self.turn_rate
    }
    /// Configured steering plane, or `None` for 3D space.
    pub const fn plane(&self) -> Option<Plane> {
        self.plane
    }
    /// Fixed simulation tick rate (ticks/s).
    pub const fn hz(&self) -> u32 {
        self.hz
    }
    /// One fixed tick in seconds (`1.0 / hz`).
    pub fn dt(&self) -> f32 {
        1.0 / self.hz as f32
    }
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub const fn seeded(mut self, fault: Fault) -> Self {
        self.fault = fault;
        self
    }
    pub(crate) const fn effective_plane(&self) -> Option<Plane> {
        if is_fault!(self, PitchInPlane) {
            return None;
        }
        self.plane
    }
}

#[cfg(debug_assertions)]
macro_rules! is_fault {
    ($lim:expr, $f:ident) => {
        $lim.fault as u8 == crate::Fault::$f as u8
    };
}
#[cfg(not(debug_assertions))]
macro_rules! is_fault {
    ($lim:expr, $f:ident) => {
        false
    };
}
pub(crate) use is_fault;
