//! The tier's names and edits that the shared tables use.
#[allow(clippy::duplicate_mod)]
#[path = "../../../hulls/src/hulls.rs"]
#[allow(dead_code)]
mod added_hulls;
use added_hulls::AddedHulls;

use super::common::*;

pub const TIER: &str = "spatial";
/// The spatial tier composes child colliders into their root.
pub const CHILDREN: bool = true;
pub const PRISM: bool = true;
pub const POINT_HULL: bool = true;
/// The sequence of the matrix that blocks: an edit beside a refused child pose.
pub const BLOCKING: (&str, &str) = ("body_mass", "invalid_child");
pub const CAPABILITY: &str = "physics-3d";
pub fn owed(sim: &mut Sim) -> Owed {
    sim.edit(|w| w.capability::<Physics3D>().owed().clone())
}
pub fn push(w: &mut World, e: Entity) {
    set(
        w,
        e,
        Forces3D {
            force: [2., 0., 0.],
            torque: [0.; 3],
        },
    );
}
/// The last step's gathered bodies, active gathers, stamped slots and
/// joint visits.
pub fn work(sim: &mut Sim) -> [u64; 4] {
    let report = sim.edit(|w| w.capability::<Physics3D>().last_report());
    let w = report.work;
    [
        report.active_bodies,
        w.active_gathers,
        w.stamped_slots,
        w.joint_visits,
    ]
}
pub type Joint = Joint3D;
pub type JointImpulse = JointImpulse3D;
pub type Mass = MassProps3D;
pub type Rigid = RigidBody3D;
pub type Velocity = Velocity3D;
pub fn owed_of(w: &World) -> Owed {
    w.capability::<Physics3D>().owed().clone()
}
pub type Forces = Forces3D;
pub fn inertia(m: &mut Mass) {
    m.inv_inertia = [3., 3., 3., 0., 0., 0.];
}
pub fn centre(m: &mut Mass) {
    m.local_centre = [0.1, 0., 0.];
}
pub fn torque(f: &mut Forces) {
    f.torque = [0., 0., 0.5];
}
pub fn spin(v: &mut Velocity) {
    v.angular = [0., 0., 0.5];
}
pub fn capability(w: &World) -> &dyn exact_game_core::Capability {
    w.capability::<Physics3D>()
}
pub type GravityOf = Gravity3D;
pub type Metas = ManifoldMetas3D;
pub type Impulses = ManifoldImpulses3D;

pub fn gravity(w: &mut World) {
    w.insert_resource(Gravity3D {
        acceleration: [0., -10., 0.],
    });
}

pub fn table(w: &mut World, half: f32) {
    let vertices = (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { -half } else { half },
                if i & 2 == 0 { -half } else { half },
                if i & 4 == 0 { -half } else { half },
            )
        })
        .collect();
    let hull = ConvexHull3D::seal(
        vertices,
        vec![
            vec![0, 4, 6, 2],
            vec![1, 3, 7, 5],
            vec![0, 1, 5, 4],
            vec![2, 6, 7, 3],
            vec![0, 2, 3, 1],
            vec![4, 5, 7, 6],
        ],
    )
    .unwrap();
    w.insert_resource(
        Shapes3D::seal(
            vec![
                hull,
                ConvexHull3D::prism(0.2, 0.25).unwrap(),
                ConvexHull3D::from_points(vec![
                    Vec3::ZERO,
                    Vec3::X * 0.3,
                    Vec3::Y * 0.3,
                    Vec3::Z * 0.3,
                ])
                .unwrap(),
            ],
            vec![],
        )
        .unwrap(),
    );
}
/// How the last accepted step obtained its derived indices.
pub fn indices(sim: &mut Sim) -> Indices {
    sim.edit(|w| w.capability::<Physics3D>().last_report().indices)
}

pub fn authored_force(w: &mut World, entity: Entity, at_point: bool) -> Result<(), StepError> {
    apply_force(
        w,
        entity,
        exact_game_math::Vec3::X,
        at_point.then_some(exact_game_math::Vec3::Y),
    )
}

pub fn authored_impulse(w: &mut World, entity: Entity, at_point: bool) -> Result<(), StepError> {
    apply_impulse(
        w,
        entity,
        exact_game_math::Vec3::X,
        at_point.then_some(exact_game_math::Vec3::Y),
    )
}

pub fn authored_torque(w: &mut World, entity: Entity) -> Result<(), StepError> {
    apply_torque(w, entity, Vec3::Z)
}

pub fn prescribed_velocity(w: &mut World, entity: Entity) -> Result<(), StepError> {
    move_kinematic(
        w,
        entity,
        KinematicMotion::Velocity {
            linear: exact_game_math::Vec3::Y * 0.25,
            angular: Vec3::ZERO,
        },
    )
}
