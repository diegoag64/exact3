use super::physics;
use exact_game_core::{Entity, World};
use exact_game_math::Pose;

pub const SPATIAL: bool = false;

pub fn spawn(w: &mut World, motion: physics::Motion, at: Pose, shape: physics::Shape) -> Entity {
    let mut def = physics::BodyDef::new(motion, at);
    def.material.friction = 0.8;
    physics::spawn_body(w, def, &[physics::BodyShape::new(shape)]).unwrap()
}

pub fn push(w: &mut World, character: Entity) {
    physics::apply_impulse(w, character, exact_game_math::Vec2::X * 1.2, None).unwrap();
}
