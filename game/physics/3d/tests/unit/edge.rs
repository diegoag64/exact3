//! A tilted box falling past a platform's edge (LLP 1188 D4). Its lowest
//! corner starts beyond the edge, and the face the sweep clips against the
//! platform's top lies higher than that corner. One substep carries the
//! corner over the top and below it. The judge: after every substep, no
//! corner inside the platform's footprint is below its top by more than the
//! resting band.
use crate::*;
use exact_game_collide::{Collider, Shape};
use exact_game_core::{Game, Identity, Input, Registration, Sim, Transform, World};
use exact_game_math::{Pose, Quat};

struct Edge;
impl Game for Edge {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(Limits::sized(4, 4, 1)));
        let mut c = w.resource_mut::<PhysicsConfig>();
        c.substeps = 1;
        c.contact_hertz = 12.;
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

const HALF: f32 = 0.5;
/// The platform's half extent in x and z; its top is y = 0 and its edge x = 0.
const PLATFORM: f32 = 5.;

/// One scene: the box's tilt toward the edge (radians), its yaw rate about
/// the vertical, how far its lowest corner starts beyond the edge, its
/// height above the top, and its travel in one substep, inward and down.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fall {
    pub tilt: f32,
    pub yaw: f32,
    pub overhang: f32,
    pub height: f32,
    pub inward: f32,
    pub down: f32,
}

/// The deepest any corner inside the footprint goes below the top over
/// `ticks` substeps.
pub(crate) fn deepest(fall: Fall, ticks: usize, seed: bool) -> f32 {
    let mut sim = Sim::new::<Edge>((), 0, Identity::default()).unwrap();
    let turn = Quat::from_axis_angle(Vec3::Z, -fall.tilt);
    let corner = turn.rotate(Vec3::new(HALF, -HALF, 0.));
    let centre = Vec3::new(fall.overhang, fall.height, 0.) - Vec3::new(corner.x, corner.y, 0.);
    let h = sim.world().resource::<PhysicsConfig>().dt;
    let body = sim.edit(|w| {
        w.capability_mut::<Physics3D>()
            .state
            .2
            .ccd
            .geometry
            .clipped_gap_seed = seed;
        let place = |w: &mut World, at: Vec3, rotation: Quat, half: Vec3, kind: u8| {
            let e = w.spawn((
                Transform(Pose {
                    translation: at,
                    rotation,
                    ..Pose::IDENTITY
                }),
                Collider::new(Shape::Box { half }),
                Material {
                    friction: 0.,
                    restitution: 0.,
                },
            ));
            set(
                w,
                e,
                RigidBody3D {
                    motion_kind: kind,
                    ccd_mode: CcdMode::SWEPT,
                    ..Default::default()
                },
            );
            set(
                w,
                e,
                MassProps3D {
                    inv_mass: 1.,
                    inv_inertia: [6., 6., 6., 0., 0., 0.],
                    ..Default::default()
                },
            );
            e
        };
        place(
            w,
            Vec3::new(-PLATFORM, -HALF, 0.),
            Quat::IDENTITY,
            Vec3::new(PLATFORM, HALF, PLATFORM),
            MotionKind::STATIC,
        );
        let e = place(w, centre, turn, Vec3::splat(HALF), MotionKind::DYNAMIC);
        set(
            w,
            e,
            Velocity3D {
                linear: [-fall.inward / h, -fall.down / h, 0.],
                angular: [0., fall.yaw, 0.],
                ..Default::default()
            },
        );
        e
    });
    let mut deepest = 0f32;
    for _ in 0..ticks {
        sim.step(1);
        let pose = sim.world().require::<Transform>(body).0;
        for i in 0..8 {
            let s = |bit: usize| if i >> bit & 1 == 0 { -HALF } else { HALF };
            let p = pose.translation + pose.rotation.rotate(Vec3::new(s(0), s(1), s(2)));
            if p.x <= 0. && p.x >= -2. * PLATFORM && p.z.abs() <= PLATFORM {
                deepest = deepest.max(-p.y);
            }
        }
    }
    deepest
}

/// The resting band a contact may hold, with rounding.
const BAND: f32 = 0.005 + 1e-3;

/// The scene of the finding: a 30 degree tilt, the corner 0.10 beyond the
/// edge and 1.00 above the top, the clipped face 1.058 above it, moving 0.20
/// inward and 1.03 down in one substep with a small yaw.
// Thirty degrees, written as the recorded results were taken with it.
#[allow(clippy::approx_constant)]
pub(crate) const SCENE: Fall = Fall {
    tilt: 0.523_598_8,
    yaw: 0.5,
    overhang: 0.1,
    height: 1.,
    inward: 0.2,
    down: 1.03,
};

#[test]
fn a_box_falling_past_a_platform_edge_meets_its_top() {
    let depth = deepest(SCENE, 4, false);
    println!("edge: deepest corner {depth:.6}");
    assert!(depth <= BAND, "corner {depth} below the top");
}

/// Seed: certifying the clipped gap alone carries the corner through the top.
#[test]
fn certifying_the_clipped_gap_is_refused() {
    let depth = deepest(SCENE, 4, true);
    println!("seeded edge: deepest corner {depth:.6}");
    assert!(depth > BAND, "corner {depth}");
}

/// The family around the scene: tilts, yaw rates, overhangs and travel in
/// one substep past the corner's height. Every scene's corner reaches the top
/// inside the footprint.
pub(crate) fn family() -> (usize, Vec<(Fall, f32)>) {
    let mut scenes = 0;
    let mut failed = Vec::new();
    for tilt in [0.17, 0.35, 0.52, 0.7] {
        for yaw in [0., 0.5, 3., 12.] {
            for overhang in [0.02, 0.1, 0.25] {
                for past in [0.01, 0.03, 0.2, 0.8] {
                    let fall = Fall {
                        tilt,
                        yaw,
                        overhang,
                        height: 1.,
                        inward: overhang + 0.1,
                        down: 1. + past,
                    };
                    scenes += 1;
                    let depth = deepest(fall, 4, false);
                    if depth > BAND {
                        failed.push((fall, depth));
                    }
                }
            }
        }
    }
    (scenes, failed)
}
