use exact_game_math::Vec3 as Vector;
use exact_game_physics_3d as physics;
const TURN_ZERO: Vector = Vector::ZERO;
const TURN_TOO_FAST: Vector = Vector::new(0., 0., 2000.);
#[path = "../../core/tests/shared/kinematic.rs"]
mod kinematic;
