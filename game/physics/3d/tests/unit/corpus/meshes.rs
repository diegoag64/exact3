//! Spatial scenes over triangle meshes, hulls and compounds that the planar
//! tier has no counterpart for, judged tick by tick by the harness.
use super::harness::*;
use super::scenes::{clean, track, Stage};
use super::*;

fn quad(v: &mut Vec<Vec3>, t: &mut Vec<[u32; 3]>, corners: [Vec3; 4]) {
    let base = v.len() as u32;
    let index = |p: Vec3, v: &mut Vec<Vec3>| -> u32 {
        if let Some(i) = v.iter().position(|&q| q == p) {
            return i as u32;
        }
        v.push(p);
        (v.len() - 1) as u32
    };
    let _ = base;
    let [a, b, c, d] = corners.map(|p| index(p, v));
    t.push([a, b, c]);
    t.push([a, c, d]);
}

pub(crate) fn quad_table(quads: &[[Vec3; 4]]) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let (mut v, mut t) = (vec![], vec![]);
    for &q in quads {
        quad(&mut v, &mut t, q);
    }
    (v, t)
}

/// A static mesh body from quads, each wound counterclockwise seen from its
/// front, with the triangles as the witness's parts.
fn mesh(w: &mut World, quads: &[[Vec3; 4]], hulls: Vec<ConvexHull3D>) -> Tracked {
    let (v, t) = quad_table(quads);
    let parts = t
        .iter()
        .map(|tri| witness::Part::triangle(tri.map(|i| v[i as usize])))
        .collect();
    w.insert_resource(Shapes3D::seal(hulls, vec![TriMesh3D::seal(v, t).unwrap()]).unwrap());
    let e = body(w, 0., 0., MotionKind::STATIC, circle(0.1));
    w.insert(
        e,
        ShapeRef {
            table_kind: 2,
            ordinal: 0,
        },
    );
    Tracked::new(
        e,
        Solid {
            parts,
            surface: true,
        },
        false,
    )
}

fn floor_quad(x: [f32; 2], z: [f32; 2], y: f32) -> [Vec3; 4] {
    [
        Vec3::new(x[0], y, z[0]),
        Vec3::new(x[0], y, z[1]),
        Vec3::new(x[1], y, z[1]),
        Vec3::new(x[1], y, z[0]),
    ]
}

fn place(w: &mut World, e: Entity, at: Vec3) {
    w.insert(
        e,
        Transform(Pose {
            translation: at,
            ..Pose::IDENTITY
        }),
    );
}

fn fling(w: &mut World, e: Entity, v: Vec3) {
    set_spin(w, e, v, 0.);
}

/// A coplanar floor shaped like a U: a ball in the notch, beside one arm and
/// moving away from it, meets the opposite arm.
#[test]
#[ignore = "the mesh scenes run hourly"]
fn the_opposite_arm_of_a_notched_cluster_stops_a_ball() {
    let mut s = Stage::new(|w| {
        let quads = [
            floor_quad([-1.5, -0.5], [-1.5, -0.5], 0.),
            floor_quad([-1.5, -0.5], [-0.5, 1.5], 0.),
            floor_quad([-0.5, 0.5], [-1.5, -0.5], 0.),
            floor_quad([0.5, 1.5], [-1.5, -0.5], 0.),
            floor_quad([0.5, 1.5], [-0.5, 1.5], 0.),
        ];
        let m = mesh(w, &quads, vec![]);
        let ball = track(
            w,
            Vec3::new(0.44, 0.08, 0.5),
            rounded(0.1),
            MotionKind::DYNAMIC,
        );
        fling(w, ball.entity, Vec3::X * -60.);
        vec![m, ball]
    });
    let verdict = s.run(2);
    clean(&verdict, "notched cluster");
    let end = end_pose(&s.sim, s.tracked[1].entity).translation;
    // Below the arms' plane the ball may only be back in the notch.
    assert!(
        end.y >= 0.1 - SLOP || (end.x > -0.5 && end.x < 0.5),
        "the ball passed into an arm at {end:?}"
    );
}

/// Two hulls with the same world extent, one authored far from its collider's
/// origin, land on a mesh floor alike.
#[test]
#[ignore = "the mesh scenes run hourly"]
fn an_offset_hull_lands_like_a_centred_one() {
    let land = |offset: bool| {
        let mut s = Stage::new(|w| {
            let half = Vec3::new(0.3, 0.5, 0.3);
            let centre = if offset { Vec3::Y * 1.5 } else { Vec3::ZERO };
            let quads = [floor_quad([-3., 3.], [-3., 3.], 0.)];
            let m = mesh(w, &quads, vec![box_hull(half, centre)]);
            let origin = if offset { -0.5 } else { 1.0 };
            let hull = body(w, 0., origin, MotionKind::DYNAMIC, circle(0.1));
            w.insert(
                hull,
                ShapeRef {
                    table_kind: 1,
                    ordinal: 0,
                },
            );
            enable_sweep(w, hull);
            fling(w, hull, Vec3::Y * -150.);
            let solid = Solid {
                parts: vec![witness::Part::cuboid(
                    half,
                    Pose {
                        translation: centre,
                        ..Pose::IDENTITY
                    },
                )],
                surface: false,
            };
            vec![m, Tracked::new(hull, solid, true)]
        });
        let verdict = s.run(3);
        clean(
            &verdict,
            if offset {
                "offset hull"
            } else {
                "centred hull"
            },
        );
        let pose = end_pose(&s.sim, s.tracked[1].entity);
        pose.transform(if offset { Vec3::Y * 1.5 } else { Vec3::ZERO })
            .y
    };
    let (offset, centred) = (land(true), land(false));
    assert!(
        (offset - centred).abs() < 1e-3 && centred > 0.45,
        "offset hull centre {offset}, centred {centred}"
    );
}

/// A ball held one millimetre behind a floor by its saved front contact is
/// struck from above in the same drift: it stays on the front side, and a
/// world saved just before continues alike.
#[test]
#[ignore = "the mesh scenes run hourly"]
fn a_shallow_front_contact_holds_under_an_impact() {
    let build = || {
        let mut s = Stage::new(|w| {
            let m = mesh(w, &[floor_quad([-2., 2.], [-2., 2.], 0.)], vec![]);
            let ball = track(w, Vec3::Y * 0.019, rounded(0.02), MotionKind::DYNAMIC);
            vec![m, ball]
        });
        s.sim.step(1);
        assert_eq!(s.sim.world().resource::<TouchingSet>().0.len(), 1);
        let ball = s.tracked[1].entity;
        let striker = s.sim.edit(|w| {
            place(w, ball, Vec3::Y * -0.001);
            let striker = track(w, Vec3::Y * 0.3, rounded(0.05), MotionKind::DYNAMIC);
            fling(w, striker.entity, Vec3::Y * -120.);
            striker
        });
        s.tracked.push(striker);
        s
    };
    let mut kept = build();
    let save = kept.sim.save();
    kept.run(2);
    let y = end_pose(&kept.sim, kept.tracked[1].entity).translation.y;
    assert!(y > -0.001 - SLOP, "the held ball was driven to {y}");
    let mut loaded = Stage {
        sim: Sim::load::<crate::fallback_tests::common::Scene>(&save).unwrap(),
        tracked: kept.tracked.clone(),
    };
    loaded.run(2);
    assert_eq!(
        loaded.rows(),
        kept.rows(),
        "the loaded world continues differently"
    );
    assert_eq!(loaded.sim.hash(), kept.sim.hash());
}

/// A mesh replaced under a resting ball by one whose plane is just above the
/// ball's centre gives no contact, as a fresh query of the replacement would,
/// across a save.
#[test]
#[ignore = "the mesh scenes run hourly"]
fn a_replaced_mesh_drops_the_old_front_side() {
    let mut s = Stage::new(|w| {
        let m = mesh(w, &[floor_quad([-2., 2.], [-2., 2.], 0.)], vec![]);
        let ball = track(w, Vec3::Y * 0.1, rounded(0.1), MotionKind::DYNAMIC);
        vec![m, ball]
    });
    s.sim.step(2);
    assert_eq!(s.sim.world().resource::<TouchingSet>().0.len(), 1);
    s.sim.edit(|w| {
        let (mut v, mut t) = (vec![], vec![]);
        quad(&mut v, &mut t, floor_quad([-2., 2.], [-2., 2.], 0.103));
        w.insert_resource(Shapes3D::seal(vec![], vec![TriMesh3D::seal(v, t).unwrap()]).unwrap());
    });
    let save = s.sim.save();
    for sim in [
        &mut s.sim,
        &mut Sim::load::<crate::fallback_tests::common::Scene>(&save).unwrap(),
    ] {
        sim.step(1);
        let touching = sim.world().resource::<TouchingSet>().0.len();
        let v = sim
            .world()
            .get::<Velocity3D>(s.tracked[1].entity)
            .unwrap()
            .linear[1];
        assert_eq!(touching, 0, "a replaced mesh kept the old front side");
        assert!(
            v <= 1e-6,
            "the ball was pushed through the replacement: {v}"
        );
    }
}

/// A ball falling onto a ramp ricochets, within one step, toward a wall of the
/// same mesh that its first path did not reach.
#[test]
#[ignore = "the mesh scenes run hourly"]
fn a_ricochet_meets_another_cluster_of_the_same_mesh() {
    let mut s = Stage::new(|w| {
        let ramp = [
            Vec3::new(-1.5, 1., -1.),
            Vec3::new(-1.5, 1., 1.),
            Vec3::new(-0.5, 0., 1.),
            Vec3::new(-0.5, 0., -1.),
        ];
        let floor = floor_quad([-0.5, 0.2], [-1., 1.], 0.);
        let wall = [
            Vec3::new(0.2, 0., -1.),
            Vec3::new(0.2, 0., 1.),
            Vec3::new(0.2, 2., 1.),
            Vec3::new(0.2, 2., -1.),
        ];
        let m = mesh(w, &[ramp, floor, wall], vec![]);
        let ball = track(
            w,
            Vec3::new(-1., 1.2, 0.),
            rounded(0.1),
            MotionKind::DYNAMIC,
        );
        fling(w, ball.entity, Vec3::Y * -120.);
        for e in [m.entity, ball.entity] {
            w.insert(
                e,
                Material {
                    friction: 0.,
                    restitution: 1.,
                },
            );
        }
        vec![m, ball]
    });
    let verdict = s.run(3);
    clean(&verdict, "ricochet");
    let x = end_pose(&s.sim, s.tracked[1].entity).translation.x;
    assert!(x <= 0.2 - 0.1 + SLOP, "the ball passed the wall: {x}");
}

/// A ball dropped fast into a valley of two inclined clusters stays in front
/// of both.
#[test]
#[ignore = "the mesh scenes run hourly"]
fn a_concave_valley_holds_a_fast_ball() {
    let mut s = Stage::new(|w| {
        restore_gravity(w);
        let left = [
            Vec3::new(-1.5, 1.5, -1.),
            Vec3::new(-1.5, 1.5, 1.),
            Vec3::new(0., 0., 1.),
            Vec3::new(0., 0., -1.),
        ];
        let right = [
            Vec3::new(0., 0., -1.),
            Vec3::new(0., 0., 1.),
            Vec3::new(1.5, 1.5, 1.),
            Vec3::new(1.5, 1.5, -1.),
        ];
        let m = mesh(w, &[left, right], vec![]);
        let ball = track(
            w,
            Vec3::new(0.2, 1.4, 0.),
            rounded(0.08),
            MotionKind::DYNAMIC,
        );
        fling(w, ball.entity, Vec3::new(20., -150., 0.));
        vec![m, ball]
    });
    clean(&s.run(30), "concave valley");
}

/// A child box turned a quarter, with its centre and the root's centre of mass
/// at a large representable coordinate, still fits the root's radius.
#[test]
#[ignore = "the mesh scenes run hourly"]
fn a_far_rotated_child_fits_its_root_radius() {
    let far = 67_108_864.;
    let mut sim = scene();
    let child = sim.edit(|w| {
        let root = body(w, 0., 0., MotionKind::DYNAMIC, circle(0.1));
        set(
            w,
            root,
            MassProps3D {
                local_centre: [far; 3],
                inv_mass: 1.,
                ..Default::default()
            },
        );
        let child = w.spawn((
            Transform(Pose {
                translation: Vec3::splat(far),
                rotation: Quat::from_axis_angle(Vec3::Z, 1.570_796_4),
                ..Pose::IDENTITY
            }),
            Collider::new(Shape::Box {
                half: Vec3::new(1., 0.1, 0.1),
            }),
        ));
        w.set_parent(child, Some(root)).unwrap();
        child
    });
    sim.step(1);
    let r = sim.edit(|w| {
        w.capability::<Physics3D>()
            .state
            .0
            .get(child.index)
            .unwrap()
            .body
            .radius
    });
    assert!(r >= 1.0, "the far child's radius is {r}");
}

/// Sweeps scheduled against every cluster of a ridged mesh are charged to the
/// scratch limit: one pair and two bodies fit, the sweeps do not.
#[test]
#[ignore = "the mesh scenes run hourly"]
fn scheduled_sweeps_are_charged_to_scratch() {
    for (limit, admitted) in [(1024, false), (64 << 20, true)] {
        let mut sim = scene();
        sim.edit(|w| {
            configure(w);
            let quads: Vec<[Vec3; 4]> = (0..24)
                .map(|i| {
                    let (x0, x1) = (i as f32 * 0.25, i as f32 * 0.25 + 0.25);
                    let (y0, y1) = if i % 2 == 0 { (0., 0.1) } else { (0.1, 0.) };
                    [
                        Vec3::new(x0, y0, -1.),
                        Vec3::new(x0, y0, 1.),
                        Vec3::new(x1, y1, 1.),
                        Vec3::new(x1, y1, -1.),
                    ]
                })
                .collect();
            mesh(w, &quads, vec![]);
            let ball = track(
                w,
                Vec3::new(0.2, 0.4, 0.),
                rounded(0.1),
                MotionKind::DYNAMIC,
            );
            fling(w, ball.entity, Vec3::new(300., -20., 0.));
            w.resource_mut::<Limits>().max_scratch_bytes = limit;
        });
        let before = sim.hash();
        let result = sim.edit(step);
        assert_eq!(result.is_ok(), admitted, "limit {limit}: {result:?}");
        if !admitted {
            assert_eq!(sim.hash(), before, "a refused step wrote saved state");
        }
    }
}

pub(crate) fn region_quads(cells: usize) -> Vec<[Vec3; 4]> {
    let half = cells as f32 * 0.25;
    (0..cells * cells)
        .map(|k| {
            let (i, j) = ((k % cells) as f32, (k / cells) as f32);
            let x = [i * 0.5 - half, i * 0.5 - half + 0.5];
            floor_quad(x, [j * 0.5 - half, j * 0.5 - half + 0.5], 0.)
        })
        .collect()
}

/// Region bounds a ball's sweep evaluates over a coplanar floor of
/// `cells` by `cells` squares of side 0.5, and the floor's triangle count.
fn region_visits(cells: usize, unbounded: bool) -> (u64, usize) {
    let mut sim = scene();
    sim.edit(|w| {
        configure(w);
        let quads = region_quads(cells);
        mesh(w, &quads, vec![]);
        let ball = track(
            w,
            Vec3::new(0.1, 0.5, 0.),
            rounded(0.1),
            MotionKind::DYNAMIC,
        );
        fling(w, ball.entity, Vec3::new(30., -60., 0.));
        w.capability_mut::<Physics3D>()
            .state
            .2
            .ccd
            .geometry
            .unbounded_regions_seed = unbounded;
    });
    let started = std::time::Instant::now();
    sim.step(1);
    let elapsed = started.elapsed();
    let visits = sim.edit(|w| {
        w.capability::<Physics3D>()
            .state
            .2
            .ccd
            .geometry
            .region_visits
    });
    println!(
        "floor cells={cells} triangles={} region visits={visits} {elapsed:?}",
        2 * cells * cells
    );
    (visits, 2 * cells * cells)
}

/// The regions a sweep certifies are those the moving shape can reach: a floor
/// with 64 times the triangles beyond that reach costs the same visits.
fn assert_region_law(unbounded: bool) {
    let (small, _) = region_visits(8, unbounded);
    let (large, _) = region_visits(64, unbounded);
    assert!(small > 0, "the ball's sweep visited no region");
    assert!(large <= small, "region visits grew from {small} to {large}");
}

#[test]
#[ignore = "the mesh region work law runs hourly"]
fn region_work_follows_reach_not_cluster_size() {
    assert_region_law(false);
}

#[test]
#[ignore = "negative controls for the hourly corpus"]
#[should_panic(expected = "region visits grew")]
fn seeded_unbounded_regions_exceed_the_law() {
    assert_region_law(true);
}

/// The same replacement made by pointing the mesh at another sealed mesh, and
/// by replacing its collider, also gives no contact, across a save.
#[test]
#[ignore = "the mesh scenes run hourly"]
fn a_mesh_pointed_elsewhere_drops_the_old_front_side() {
    for by_collider in [false, true] {
        let mut s = Stage::new(|w| {
            let m = mesh(w, &[floor_quad([-2., 2.], [-2., 2.], 0.)], vec![]);
            let (mut v, mut t) = (vec![], vec![]);
            quad(&mut v, &mut t, floor_quad([-2., 2.], [-2., 2.], 0.));
            let floor = TriMesh3D::seal(v, t).unwrap();
            let (mut v, mut t) = (vec![], vec![]);
            quad(&mut v, &mut t, floor_quad([-2., 2.], [-2., 2.], 0.103));
            let raised = TriMesh3D::seal(v, t).unwrap();
            w.insert_resource(Shapes3D::seal(vec![], vec![floor, raised]).unwrap());
            let ball = track(w, Vec3::Y * 0.1, rounded(0.1), MotionKind::DYNAMIC);
            vec![m, ball]
        });
        s.sim.step(2);
        assert_eq!(s.sim.world().resource::<TouchingSet>().0.len(), 1);
        let mesh_entity = s.tracked[0].entity;
        s.sim.edit(|w| {
            if by_collider {
                let mut c = *w.require::<Collider>(mesh_entity);
                c.offset = Vec3::Y * 0.103;
                w.insert(mesh_entity, c);
            } else {
                w.insert(
                    mesh_entity,
                    ShapeRef {
                        table_kind: 2,
                        ordinal: 1,
                    },
                );
            }
        });
        let save = s.sim.save();
        let mut loaded = Sim::load::<crate::fallback_tests::common::Scene>(&save).unwrap();
        for sim in [&mut s.sim, &mut loaded] {
            sim.step(1);
            let touching = sim.world().resource::<TouchingSet>().0.len();
            let v = sim
                .world()
                .get::<Velocity3D>(s.tracked[1].entity)
                .unwrap()
                .linear[1];
            assert_eq!(
                touching, 0,
                "by collider {by_collider}: the old front side was kept"
            );
            assert!(v <= 1e-6, "by collider {by_collider}: pushed through: {v}");
        }
    }
}
