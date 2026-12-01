//! A planar swept advance that can end inside a static solid (LLP 1188 D4):
//! a unit square tilted 30 degrees, its lowest corner 0.10 past the edge of
//! a platform whose top is y = 0 and edge x = 0, 1.00 above the top, moving
//! 0.20 inward and 1.03 down in one substep, with zero gravity and spin,
//! contact frequency 12 Hz and slop 0.005. The clipped bottom edge is 1.0577
//! above the top. The judge is the deepest corner below the top inside the
//! platform's footprint after four substeps.
use crate::step::retained::common;
use crate::*;
use exact_game_collide::{Collider, Shape};
use exact_game_core::{Game, Identity, Input, Registration, Sim, Transform, World};
use exact_game_math::{Pose, Quat};

struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(common::limits()));
        let mut c = w.resource_mut::<PhysicsConfig>();
        c.substeps = 1;
        c.contact_hertz = 12.;
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

/// The resting band a contact may hold, with rounding.
const BAND: f32 = 0.005 + 1e-3;

fn edge(prepare: fn(&mut World)) -> f32 {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let h = sim.world().resource::<PhysicsConfig>().dt;
    // Thirty degrees, written as the recorded results were taken with it.
    #[allow(clippy::approx_constant)]
    let turn = Quat::from_axis_angle(Vec3::Z, -0.523_598_8);
    let corner = turn.rotate(Vec3::new(0.5, -0.5, 0.));
    let centre = Vec3::new(0.1 - corner.x, 1. - corner.y, 0.);
    let body = sim.edit(|w| {
        prepare(w);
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
                RigidBody2D {
                    motion_kind: kind,
                    ccd_mode: CcdMode::SWEPT,
                    gravity_scale: 0.,
                    ..Default::default()
                },
            );
            set(
                w,
                e,
                MassProps2D {
                    inv_mass: 1.,
                    inv_inertia: 6.,
                    ..Default::default()
                },
            );
            e
        };
        place(
            w,
            Vec3::new(-5., -0.5, 0.),
            Quat::IDENTITY,
            Vec3::new(5., 0.5, 0.5),
            MotionKind::STATIC,
        );
        let e = place(w, centre, turn, Vec3::splat(0.5), MotionKind::DYNAMIC);
        set(
            w,
            e,
            Velocity2D {
                linear: [-0.2 / h, -1.03 / h],
                ..Default::default()
            },
        );
        e
    });
    let mut deepest = 0f32;
    for _ in 0..4 {
        sim.step(1);
        let pose = sim.world().require::<Transform>(body).0;
        for i in 0..4 {
            let s = |bit: usize| if i >> bit & 1 == 0 { -0.5 } else { 0.5 };
            let p = pose.translation + pose.rotation.rotate(Vec3::new(s(0), s(1), 0.));
            if (-10.0..=0.).contains(&p.x) {
                deepest = deepest.max(-p.y);
            }
        }
    }
    deepest
}

/// Scene 1, planar.
#[test]
fn scene_1_a_square_past_a_platform_edge_meets_its_top() {
    let depth = edge(|_| {});
    println!("scene 1 (2D): deepest corner {depth:.6}");
    assert!(depth <= BAND, "corner {depth} below the top");
}

// Seeds (not on the earlier publication).

/// Seed: advancing on the clipped gap alone carries the corner through.
#[test]
fn advancing_on_the_clipped_gap_is_refused() {
    let depth = edge(|w| {
        w.capability_mut::<Physics2D>()
            .state
            .2
            .ccd
            .work
            .clipped_gap_seed = true
    });
    println!("seeded scene 1 (2D): deepest corner {depth:.6}");
    assert!(depth > BAND, "corner {depth}");
}
