//! Energy and position over ten seconds of swept support.
mod common;
use common::*;
use exact_game_math::Quat;
type Tier = Physics3D;
type Rigid = RigidBody3D;

fn gravity(w: &mut World) {
    w.insert_resource(Gravity3D {
        acceleration: [0., -10., 0.],
    });
}

fn kinetic(w: exact_game_core::Read<'_>, e: Entity) -> f32 {
    let v = w.require::<Velocity3D>(e);
    0.5 * (v.linear.iter().map(|x| x * x).sum::<f32>()
        + (v.angular.iter().map(|x| x * x).sum::<f32>()) / 6.)
}

#[path = "../../core/tests/shared/energy.rs"]
mod energy;

type Velocity = Velocity3D;
fn speeds(v: &Velocity) -> (f32, f32) {
    (
        v.linear.iter().map(|x| x * x).sum::<f32>().sqrt(),
        v.angular.iter().map(|x| x * x).sum::<f32>().sqrt(),
    )
}
fn rolling_mass(w: &mut World, e: Entity, radius: f32) {
    let inertia = 2.5 / (radius * radius);
    set(
        w,
        e,
        MassProps3D {
            inv_mass: 1.,
            inv_inertia: [inertia, inertia, inertia, 0., 0., 0.],
            ..Default::default()
        },
    );
}
const ROLL_FACTOR: f32 = 5. / 7.;
#[path = "../../core/tests/shared/thin.rs"]
mod thin;
