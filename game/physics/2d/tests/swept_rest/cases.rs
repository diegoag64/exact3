use super::*;

type Rigid = RigidBody2D;
type Joint = Joint2D;
type Speed = Velocity2D;
type Tier = Physics2D;

fn spin(w: &mut World, e: Entity, value: f32) {
    let mut v = *w.require::<Speed>(e);
    v.angular = value;
    set(w, e, v);
}

#[path = "../../../core/tests/shared/swept_cases.rs"]
mod scenarios;
