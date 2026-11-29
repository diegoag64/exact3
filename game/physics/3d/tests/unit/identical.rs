//! Identical writes, with the seeds at the production comparison.
use exact_game_physics_3d as physics;
type Tier = physics::Physics3D;
type Joint = physics::Joint3D;
type Gravity = physics::Gravity3D;
type Mass = physics::MassProps3D;
type RigidBody = physics::RigidBody3D;
type Velocity = physics::Velocity3D;
type JointImpulse = physics::JointImpulse3D;

#[path = "../../../core/tests/shared/identical_writes.rs"]
mod cases;
