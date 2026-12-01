//! Four scenes in which a swept advance can end inside a static solid (LLP
//! 1188 D4). Each is one swept substep with zero gravity and spin, contact
//! frequency 12 Hz and slop 0.005; each motion is the displacement over that
//! substep. The judge is the deepest any point of the moving solid goes
//! inside the static one after a few substeps. All four meet the resting
//! band; the generated families in `tunnels.rs` cover each.
use crate::*;
use exact_game_collide::{Collider, Shape};
use exact_game_core::{Entity, Game, Identity, Input, Registration, Sim, Transform, World};
use exact_game_math::{Pose, Quat};

struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(crate::fallback_tests::common::limits()));
        let mut c = w.resource_mut::<PhysicsConfig>();
        c.substeps = 1;
        c.contact_hertz = 12.;
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

/// The resting band a contact may hold, with rounding.
pub(crate) const BAND: f32 = 0.005 + 1e-3;

/// What a solid is made of: a primitive, or the scene's one mesh.
#[derive(Clone, Copy)]
enum Solid {
    Shape(Shape),
    Mesh,
}

fn place(w: &mut World, solid: Solid, pose: Pose, kind: u8) -> Entity {
    let shape = match solid {
        Solid::Shape(s) => s,
        Solid::Mesh => Shape::Sphere { radius: 1. },
    };
    let e = w.spawn((
        Transform(pose),
        Collider::new(shape),
        Material {
            friction: 0.,
            restitution: 0.,
        },
    ));
    if let Solid::Mesh = solid {
        w.insert(
            e,
            ShapeRef {
                table_kind: 2,
                ordinal: 0,
            },
        );
    }
    set(
        w,
        e,
        RigidBody3D {
            motion_kind: kind,
            ccd_mode: CcdMode::SWEPT,
            gravity_scale: 0.,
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
}

/// Steps a static solid and a moving one for `ticks` substeps, the moving
/// one given `motion` over the first; `prepare` sets a seed or candidate.
/// Returns the moving solid's pose after each substep.
fn run(
    fixed: (Solid, Pose),
    moving: (Solid, Pose),
    motion: Vec3,
    ticks: usize,
    prepare: fn(&mut World),
) -> Vec<Pose> {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let h = sim.world().resource::<PhysicsConfig>().dt;
    let body = sim.edit(|w| {
        prepare(w);
        if let Solid::Mesh = fixed.0 {
            let v = vec![
                Vec3::new(0., 0., -2.),
                Vec3::new(-4., 0., 0.),
                Vec3::new(0., 0., 2.),
            ];
            let mesh = TriMesh3D::seal(v, vec![[0, 1, 2]]).unwrap();
            w.insert_resource(Shapes3D::seal(vec![], vec![mesh]).unwrap());
        }
        place(w, fixed.0, fixed.1, MotionKind::STATIC);
        let e = place(w, moving.0, moving.1, MotionKind::DYNAMIC);
        let v = motion / h;
        set(
            w,
            e,
            Velocity3D {
                linear: [v.x, v.y, v.z],
                ..Default::default()
            },
        );
        e
    });
    (0..ticks)
        .map(|_| {
            sim.step(1);
            sim.world().require::<Transform>(body).0
        })
        .collect()
}

fn none(_: &mut World) {}

fn at(translation: Vec3, rotation: Quat) -> Pose {
    Pose {
        translation,
        rotation,
        ..Pose::IDENTITY
    }
}

/// A unit cube tilted 30 degrees, its lowest corner 0.10 past the edge of a
/// platform whose top is y = 0 and edge x = 0, 1.00 above the top, moving
/// 0.20 inward and 1.03 down: the deepest corner below the top inside the
/// platform's footprint. `depth` is the platform's half extent along z.
pub(crate) fn edge(depth: f32, prepare: fn(&mut World)) -> f32 {
    // Thirty degrees, written as the recorded results were taken with it.
    #[allow(clippy::approx_constant)]
    let turn = Quat::from_axis_angle(Vec3::Z, -0.523_598_8);
    let corner = turn.rotate(Vec3::new(0.5, -0.5, 0.));
    let centre = Vec3::new(0.1 - corner.x, 1. - corner.y, 0.);
    let platform = Shape::Box {
        half: Vec3::new(5., 0.5, depth),
    };
    let cube = Shape::Box {
        half: Vec3::splat(0.5),
    };
    let poses = run(
        (
            Solid::Shape(platform),
            at(Vec3::new(-5., -0.5, 0.), Quat::IDENTITY),
        ),
        (Solid::Shape(cube), at(centre, turn)),
        Vec3::new(-0.2, -1.03, 0.),
        4,
        prepare,
    );
    let mut deepest = 0f32;
    for pose in poses {
        for i in 0..8 {
            let s = |bit: usize| if i >> bit & 1 == 0 { -0.5 } else { 0.5 };
            let p = pose.translation + pose.rotation.rotate(Vec3::new(s(0), s(1), s(2)));
            if (-10.0..=0.).contains(&p.x) && p.z.abs() <= depth {
                deepest = deepest.max(-p.y);
            }
        }
    }
    deepest
}

/// Scene 1, spatial: the clipped bottom face is 1.0577 above the top
/// against a descent of 1.03.
#[test]
fn scene_1_a_cube_past_a_platform_edge_meets_its_top() {
    let depth = edge(5., none);
    println!("scene 1 (3D): deepest corner {depth:.6}");
    assert!(depth <= BAND, "corner {depth} below the top");
}

/// Scene 2: the platform's half extent along z, which the motion does not
/// use, is 32,768; a tolerance scaled by it grants 0.033 of clearance.
#[test]
fn scene_2_an_unused_extent_grants_no_clearance() {
    let depth = edge(32_768., none);
    println!("scene 2: deepest corner {depth:.6}");
    assert!(depth <= BAND, "corner {depth} below the top");
}

/// Scene 3: a radius-0.5 sphere dropped 0.75 from 0.5 above a box of half
/// extents (3000, 0.5, 2) whose stored quaternion is (0, 0, 1.00004, 0): how
/// deep below the top (y = 0.5) the sphere ends.
pub(crate) fn sphere_on_a_long_box() -> f32 {
    let poses = run(
        (
            Solid::Shape(Shape::Box {
                half: Vec3::new(3000., 0.5, 2.),
            }),
            at(
                Vec3::ZERO,
                Quat {
                    x: 0.,
                    y: 0.,
                    z: 1.000_04,
                    w: 0.,
                },
            ),
        ),
        (
            Solid::Shape(Shape::Sphere { radius: 0.5 }),
            at(Vec3::new(2000., 1.5, 0.), Quat::IDENTITY),
        ),
        Vec3::new(0., -0.75, 0.),
        4,
        none,
    );
    poses
        .iter()
        .map(|p| 1. - p.translation.y)
        .fold(0f32, f32::max)
}

/// Scene 4: a unit cube dropped 3 from 1 above an upward triangle (0,0,-2),
/// (-4,0,0), (0,0,2), its centre at x = 0.499 so that a strip 0.001 wide
/// lies over the triangle: how deep below the triangle's plane any corner
/// of the cube ends inside the triangle's footprint. The cube lands on the
/// strip and tips off the edge; a corner beyond the edge is no depth.
pub(crate) fn cube_over_a_triangle_edge() -> f32 {
    let cube = Shape::Box {
        half: Vec3::splat(0.5),
    };
    let poses = run(
        (Solid::Mesh, Pose::IDENTITY),
        (
            Solid::Shape(cube),
            at(Vec3::new(0.499, 1.5, 0.), Quat::IDENTITY),
        ),
        Vec3::new(0., -3., 0.),
        4,
        none,
    );
    let mut deepest = 0f32;
    for pose in poses {
        for i in 0..8 {
            let s = |bit: usize| if i >> bit & 1 == 0 { -0.5 } else { 0.5 };
            let p = pose.translation + pose.rotation.rotate(Vec3::new(s(0), s(1), s(2)));
            if p.x <= 0. && p.x >= -4. && p.z.abs() <= 2. + p.x / 2. {
                deepest = deepest.max(-p.y);
            }
        }
    }
    deepest
}

/// An orthonormal box frame places the sphere's nearest point on the authored face.
#[test]
fn scene_3_a_sphere_on_a_skewed_box() {
    let depth = sphere_on_a_long_box();
    println!("scene 3: sphere {depth:.6} inside the top");
    assert!(depth <= BAND, "sphere {depth} inside the top");
}

/// The triangle's lateral axis grants no resting depth, so its face meets the cube at contact.
#[test]
fn scene_4_a_cube_over_a_triangle_edge() {
    let depth = cube_over_a_triangle_edge();
    println!("scene 4: cube {depth:.6} below the triangle");
    assert!(depth <= BAND, "cube {depth} below the triangle");
}

// Seeds (not on the earlier publication).

/// Seed: the cap granting the length tolerance carries scene 2's corner
/// through the top.
#[test]
fn a_cap_with_the_length_tolerance_is_refused() {
    let depth = edge(32_768., |w| {
        w.capability_mut::<Physics3D>()
            .state
            .2
            .ccd
            .geometry
            .cap_tolerance_seed = true
    });
    println!("seeded scene 2: deepest corner {depth:.6}");
    assert!(depth > BAND, "corner {depth}");
}
