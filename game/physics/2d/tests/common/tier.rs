//! The tier's names and edits that the shared tables use.
use super::common::*;
use exact_game_math::Vec2;

pub const TIER: &str = "planar";
pub const CHILDREN: bool = true;
pub const PRISM: bool = false;
pub const POINT_HULL: bool = false;
/// The sequence of the matrix that blocks: a removed joint beside a refused setting, which a load once panicked on.
pub const BLOCKING: (&str, &str) = ("remove_joint", "invalid_setting");
pub const CAPABILITY: &str = "physics-2d";
pub fn owed(sim: &mut Sim) -> Owed {
    sim.edit(|w| w.capability::<Physics2D>().owed().clone())
}
pub fn push(w: &mut World, e: Entity) {
    set(
        w,
        e,
        Forces2D {
            force: [2., 0.],
            torque: 0.,
        },
    );
}
/// The last step's gathered bodies, active gathers, stamped slots and
/// joint visits.
pub fn work(sim: &mut Sim) -> [u64; 4] {
    let report = sim.edit(|w| w.capability::<Physics2D>().last_report());
    let w = report.work;
    [
        report.active_bodies,
        w.active_gathers,
        w.stamped_slots,
        w.joint_visits,
    ]
}
pub type Joint = Joint2D;
pub type JointImpulse = JointImpulse2D;
pub type Mass = MassProps2D;
pub type Rigid = RigidBody2D;
pub type Velocity = Velocity2D;
pub fn owed_of(w: &World) -> Owed {
    w.capability::<Physics2D>().owed().clone()
}
pub type Forces = Forces2D;
pub fn inertia(m: &mut Mass) {
    m.inv_inertia = 3.;
}
pub fn centre(m: &mut Mass) {
    m.local_centre = [0.1, 0.];
}
pub fn torque(f: &mut Forces) {
    f.torque = 0.5;
}
pub fn spin(v: &mut Velocity) {
    v.angular = 0.5;
}
pub fn capability(w: &World) -> &dyn exact_game_core::Capability {
    w.capability::<Physics2D>()
}
pub type GravityOf = Gravity2D;
pub type Metas = ManifoldMetas2D;
pub type Impulses = ManifoldImpulses2D;

pub fn gravity(w: &mut World) {
    w.insert_resource(Gravity2D {
        acceleration: [0., -10.],
    });
}

pub fn table(w: &mut World, half: f32) {
    let vertices =
        [(-half, -half), (half, -half), (half, half), (-half, half)].map(|(x, y)| Vec2::new(x, y));
    w.insert_resource(Shapes2D::seal(vec![vertices.to_vec()], vec![]).unwrap());
}
/// How the last accepted step obtained its derived indices.
pub fn indices(sim: &mut Sim) -> Indices {
    sim.edit(|w| w.capability::<Physics2D>().last_report().indices)
}

pub fn authored_force(w: &mut World, entity: Entity, at_point: bool) -> Result<(), StepError> {
    apply_force(
        w,
        entity,
        exact_game_math::Vec2::X,
        at_point.then_some(exact_game_math::Vec2::Y),
    )
}

pub fn authored_impulse(w: &mut World, entity: Entity, at_point: bool) -> Result<(), StepError> {
    apply_impulse(
        w,
        entity,
        exact_game_math::Vec2::X,
        at_point.then_some(exact_game_math::Vec2::Y),
    )
}

pub fn authored_torque(w: &mut World, entity: Entity) -> Result<(), StepError> {
    apply_torque(w, entity, 1.)
}

pub fn prescribed_velocity(w: &mut World, entity: Entity) -> Result<(), StepError> {
    move_kinematic(
        w,
        entity,
        KinematicMotion::Velocity {
            linear: exact_game_math::Vec2::Y * 0.25,
            angular: 0.,
        },
    )
}
