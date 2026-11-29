//! Identical writes, with the seeds at the production comparison.
use exact_game_physics_2d as physics;
type Tier = physics::Physics2D;
type Joint = physics::Joint2D;
type Gravity = physics::Gravity2D;
type Mass = physics::MassProps2D;
type RigidBody = physics::RigidBody2D;
type Velocity = physics::Velocity2D;
type JointImpulse = physics::JointImpulse2D;

#[path = "../../../core/tests/shared/identical_writes.rs"]
mod cases;
