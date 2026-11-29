//! Energy and position over ten seconds of swept support.
#[path = "../common/mod.rs"]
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

#[path = "../../../core/tests/shared/energy.rs"]
mod energy;

type Velocity = Velocity3D;
fn speeds(v: &Velocity) -> (f32, f32) {
    (
        v.linear.iter().map(|x| x * x).sum::<f32>().sqrt(),
        v.angular.iter().map(|x| x * x).sum::<f32>().sqrt(),
    )
}
fn rolling_spin(v: &Velocity) -> f32 {
    v.angular[2]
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
#[path = "../../../core/tests/shared/thin.rs"]
mod thin;

type Mass = MassProps3D;
type Force = Forces3D;
type ImpulseMap = ManifoldImpulses3D;
use crate::math::SoftCoeffs;
const DIMENSION: usize = 3;
#[path = "../../../core/tests/shared/loads.rs"]
mod loads;

#[path = "../../../core/tests/shared/load_probe.rs"]
mod load_probe;
pub(crate) use load_probe::Condition;
pub(crate) use load_probe::{LoadProbe, SupportFault};

fn spin(w: &mut World, e: Entity, axis: usize, rate: f32) {
    let mut v = *w.require::<Velocity>(e);
    v.angular[axis] = rate;
    set(w, e, v);
}

fn terrain(w: &mut World, offset: f32) {
    let vertices =
        [(-8., -8.), (-8., 8.), (8., -8.), (8., 8.)].map(|(x, z)| Vec3::new(offset + x, 0., z));
    let mesh = TriMesh3D::seal(vertices.to_vec(), vec![[0, 1, 2], [2, 1, 3]]).unwrap();
    w.insert_resource(Shapes3D::seal(vec![], vec![mesh]).unwrap());
    let e = body(w, 0., 0., MotionKind::STATIC, circle(1.));
    w.insert(
        e,
        ShapeRef {
            table_kind: 2,
            ordinal: 0,
        },
    );
}

#[path = "../../../core/tests/shared/plate_drops.rs"]
mod plate_drops;

fn arm(w: &mut World, fault: SupportFault) {
    w.capability_mut::<Tier>().state.2.ccd.fault = fault;
}

#[path = "../common/top_load.rs"]
mod top_load;

#[test]
#[ignore = "hourly: supported clamps preserve quiet time"]
fn resetting_quiet_time_at_a_supported_clamp_is_refused() {
    assert_eq!(
        top_load::swept_top_load(|w| arm(w, SupportFault::ResetOnClamp)),
        Err("supported clamp reset quiet time")
    );
}
