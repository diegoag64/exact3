//! Planar rigid-body simulation under LLP 1188.
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate self as exact_game_physics_2d;
use exact_game_core::{
    engine::{self, EngineKey},
    Entity, Revision, Stored, Transform, World,
};
pub use exact_game_physics_core::*;

#[derive(Clone)]
struct Grid;
impl exact_game_spatial::Grid for Grid {
    const CELL: f32 = 2.;
    const COARSE: u32 = 64;
}
type Workspace = (Derived, step::Buffers, SolverScratch);
pub struct Physics2D {
    key: EngineKey,
    state: Workspace,
    last: StepReport,
    owed: Owed,
    reopened: bool,
    initialised: bool,
}
impl Physics2D {
    #[cfg(physics_profile)]
    pub fn take_profile(&mut self) -> Profile {
        std::mem::take(&mut self.state.2.profile)
    }
    /// Seed: the next steps skip the first row of their first velocity pass and
    /// keep its timer, which the phase check must refuse.
    #[cfg(physics_profile)]
    #[doc(hidden)]
    pub fn seed_skip_solver_row(&mut self) {
        self.state.2.seed_skip_row = true;
    }
    /// The report for the most recent accepted step on this branch.
    pub fn last_report(&self) -> StepReport {
        self.last
    }
}
pub fn register(reg: Registration) -> Registration {
    let reg = exact_game_collide::register::<Grid>(reg.list(list()));
    register_2d(
        reg,
        |key| {
            Box::new(Physics2D {
                key,
                state: Default::default(),
                last: StepReport::default(),
                owed: Owed::default(),
                reopened: false,
                initialised: false,
            })
        },
        Physics2D::boundary,
    )
}
tier_capability!(Physics2D);
/// Install the initial saved boundary in game setup. Games using shape references supply Shapes2D.
pub fn initialize(w: &mut World, limits: Option<Limits>) {
    w.insert_resource(limits.unwrap_or_default());
    w.insert_resource(PhysicsConfig::default());
    w.insert_resource(Gravity2D {
        acceleration: [0., -10.],
    });
    w.insert_resource(ManifoldMetas2D::default());
    w.insert_resource(ManifoldImpulses2D::default());
    w.insert_resource(TouchingSet::default());
    w.insert_resource(BaselineTouchingSet::default());
    w.insert_resource(PublishedContacts::default());
    w.insert_resource(Impacts::default());
    w.insert_resource(SolverDiagnostics::default());
    w.insert_resource(RebuildState::default());
}
/// Set an engine-owned body or joint column using the planar capability.
pub fn set<C: Stored>(w: &mut World, e: Entity, c: C) {
    let key = w.capability::<Physics2D>().key;
    if let Some(joint) = (&c as &dyn std::any::Any).downcast_ref::<Joint2D>() {
        if w.get::<Joint2D>(e).is_some_and(|old| *old != *joint) {
            engine::remove::<JointImpulse2D>(w, &key, e);
        }
    }
    engine::insert(w, &key, e, c);
}
#[derive(Default, Debug, Clone, Copy)]
pub struct StepReport {
    pub active_bodies: u64,
    pub manifolds: u64,
    pub points: u64,
    pub work: Work,
    /// How this step obtained its derived indices.
    pub indices: Indices,
}
mod assembly;
mod authored;
#[path = "../../core/src/tier_authoring.rs"]
mod authoring;
mod body;
pub use authoring::{
    apply_force, apply_impulse, apply_torque, body_parts, remove_body, replace_shape, set_motion,
    spawn_body, BodyDef,
};
use exact_game_physics_core::boundary::*;
mod broadphase;
mod ccd;
mod commit;
mod geometry;

#[path = "../../core/src/tier_kinematic.rs"]
mod kinematic;
pub use kinematic::{move_kinematic, step_with_pushes, KinematicMotion};
#[path = "../../core/src/tier_query.rs"]
mod query_api;
mod solver;
mod step;
use body::*;
use broadphase::*;
use exact_game_math::{Pose, Vec2 as V, Vec3};
pub use geometry::Shapes2D;
use geometry::*;
#[cfg(all(debug_assertions, not(doctest), not(doc)))]
pub use query_api::query_counted;
pub use query_api::{query, ray_first};
use solver::*;
pub use step::{begin_cold_rebuild, rebuilt_equals, step};
exact_game_core::components! {resources:[Shapes2D],}
fn vec2([x, y]: [f32; 2]) -> V {
    V::new(x, y)
}
fn array(v: V) -> [f32; 2] {
    [norm_zero(v.x), norm_zero(v.y)]
}
fn xy(v: Vec3) -> V {
    V::new(v.x, v.y)
}
fn cross(a: V, b: V) -> f32 {
    a.x * b.y - a.y * b.x
}
fn rotate(r: V, v: V) -> V {
    V::new(r.x * v.x - r.y * v.y, r.y * v.x + r.x * v.y)
}
fn unrotate(r: V, v: V) -> V {
    rotate(V::new(r.x, -r.y), v)
}

fn valid(condition: bool, reason: &'static str) -> Result<(), StepError> {
    condition.then_some(()).ok_or(StepError::Invalid(reason))
}
#[cfg(test)]
#[path = "../tests/unit/sequences.rs"]
mod sequence_tests;

#[cfg(test)]
#[path = "../tests/unit/geometry_corpus.rs"]
mod geometry_corpus;

#[cfg(test)]
#[path = "../tests/unit/restore.rs"]
mod restore_contract;

#[cfg(test)]
#[path = "../tests/unit/work.rs"]
mod work_laws;

#[cfg(test)]
#[path = "../../core/tests/shared/candidate_shape.rs"]
mod candidate_shape;

#[cfg(test)]
#[path = "../tests/common/query_shapes.rs"]
mod query_test_shapes;

#[cfg(test)]
#[path = "../tests/unit/support.rs"]
mod support_tests;
