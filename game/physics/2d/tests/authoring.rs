use exact_game_physics_2d as physics;
#[path = "../../core/tests/shared/authoring.rs"]
mod authoring;

type Vector = exact_game_math::Vec2;
type Velocity = physics::Velocity2D;
type Mass = physics::MassProps2D;
const TURN: f32 = 1.;
const NO_TURN: f32 = 0.;
const UNIT_BALL_MASS: f32 = 0.25 * std::f32::consts::PI;

fn inverse_inertia(mass: Mass) -> f32 {
    mass.inv_inertia
}

const BALL_INERTIA_FACTOR: f32 = 0.125;

fn spin(v: Velocity) -> f32 {
    v.angular
}

type RigidBody = physics::RigidBody2D;

fn spin_rate(rate: f32) -> f32 {
    rate
}
