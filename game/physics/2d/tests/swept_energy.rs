//! Energy and position over ten seconds of swept support.
mod common;
use common::*;
use exact_game_math::Quat;
type Tier = Physics2D;
type Rigid = RigidBody2D;

fn gravity(w: &mut World) {
    w.insert_resource(Gravity2D {
        acceleration: [0., -10.],
    });
}

fn kinetic(w: exact_game_core::Read<'_>, e: Entity) -> f32 {
    let v = w.require::<Velocity2D>(e);
    0.5 * (v.linear.iter().map(|x| x * x).sum::<f32>() + (v.angular * v.angular) / 6.)
}

#[path = "../../core/tests/shared/energy.rs"]
mod energy;

type Velocity = Velocity2D;
fn speeds(v: &Velocity) -> (f32, f32) {
    (
        v.linear.iter().map(|x| x * x).sum::<f32>().sqrt(),
        v.angular.abs(),
    )
}
fn rolling_mass(w: &mut World, e: Entity, radius: f32) {
    let inertia = 2. / (radius * radius);
    set(
        w,
        e,
        MassProps2D {
            inv_mass: 1.,
            inv_inertia: inertia,
            ..Default::default()
        },
    );
}
const ROLL_FACTOR: f32 = 2. / 3.;
#[path = "../../core/tests/shared/thin.rs"]
mod thin;
