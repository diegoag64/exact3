use crate::*;
use exact_game_core::{engine::EngineKey, Boundary, Capability};

/// Gives `$declare!` each list of the tiers' saved columns and settable
/// resources: its module, its saved class, its columns, its resources. The
/// registration declares each with `components!`; a check that must name every
/// column and resource declares a type whose match names them all, so one this
/// gains with no case there does not compile:
///
/// ```compile_fail,E0004
/// macro_rules! kinds {
///     ($list:ident, $saved:ident, [$($column:ident),*], [$($resource:ident),*]) => {
///         mod $list {
///             pub enum Kind { $($column,)* $($resource,)* }
///         }
///     };
/// }
/// exact_game_physics_core::physics_lists!(kinds);
/// // Seed: `Material` has no case.
/// fn writer(kind: shared::Kind) -> Option<&'static str> {
///     use shared::Kind as K;
///     match kind {
///         K::ShapeRef => Some("shape_ref"),
///         K::KinematicTarget => Some("kinematic_target"),
///         K::PhysicsConfig => Some("settings"),
///         K::Limits | K::RebuildState | K::SolverDiagnostics | K::PublishedContacts => None,
///         K::Impacts | K::TouchingSet | K::BaselineTouchingSet => None,
///     }
/// }
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! physics_lists {
    ($declare:ident) => {
        $declare! { shared, saved, [Material, ShapeRef, KinematicTarget],
            [Limits, PhysicsConfig, RebuildState, SolverDiagnostics, PublishedContacts, Impacts, TouchingSet, BaselineTouchingSet] }
        $declare! { planar, engine_saved, [RigidBody2D, Velocity2D, Forces2D, MassProps2D, Joint2D, JointImpulse2D],
            [Gravity2D, ManifoldMetas2D, ManifoldImpulses2D] }
        $declare! { spatial, engine_saved, [RigidBody3D, Velocity3D, Forces3D, MassProps3D, Joint3D, JointImpulse3D],
            [Gravity3D, ManifoldMetas3D, ManifoldImpulses3D] }
    };
}

macro_rules! declare {
    ($list:ident, $saved:ident, $columns:tt, $resources:tt) => {
        mod $list {
            use super::*;
            exact_game_core::components! { $saved: $columns, resources: $resources, }
        }
    };
}
physics_lists!(declare);

/// The rolling resistance column, registered only by a game that asks for
/// it: a world without it saves no byte of it (LLP 1188 D2).
mod rolling {
    use super::*;
    exact_game_core::components! { saved: [RollingResistance], }
}

/// Adds the rolling resistance column to a registration.
#[doc(hidden)]
pub fn rolling_list(r: Registration) -> Registration {
    r.list(rolling::list())
}

/// Makes a tier's capability, given the key it keeps.
type Make = fn(EngineKey) -> Box<dyn Capability>;

fn common(r: Registration) -> Registration {
    r.list(shared::list())
        .paged::<TouchingSet>()
        .paged::<BaselineTouchingSet>()
}

/// Install the planar schema with its per-world solver constructor.
pub fn register_2d(r: Registration, make: Make, boundary: Boundary) -> Registration {
    common(r)
        .capability_with_boundary(Some(planar::list()), make, boundary)
        .paged::<ManifoldMetas2D>()
        .paged::<ManifoldImpulses2D>()
}

/// Install the spatial schema with its per-world solver constructor.
pub fn register_3d(r: Registration, make: Make, boundary: Boundary) -> Registration {
    common(r)
        .capability_with_boundary(Some(spatial::list()), make, boundary)
        .paged::<ManifoldMetas3D>()
        .paged::<ManifoldImpulses3D>()
}
