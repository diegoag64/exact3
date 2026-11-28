//! Resting is judged from accepted row bytes and the authored solids.
use super::witness::solid_separation;
use super::*;

#[test]
#[ignore = "the resting capsule matrix runs hourly"]
fn resting_capsule_pairs() {
    let defects = resting_cases(false);
    assert!(defects.is_empty(), "resting capsule defects: {defects:#?}");
}

#[test]
#[ignore = "negative control for the resting capsule matrix"]
fn seeded_single_point_loses_capsule_support() {
    let defects = resting_cases(true);
    assert!(
        defects
            .iter()
            .any(|f| f.contains("uses 1 points, requires 2")),
        "{defects:?}"
    );
}

fn resting_cases(seed: bool) -> Vec<String> {
    let mut defects = Vec::new();
    let horizontal = Quat::from_axis_angle(Vec3::Z, 1.570_796_4);
    for support in KINDS {
        for moving in [0, 1] {
            for reverse in [false, true] {
                let mut sim = scene();
                let mut fixed = Pose::IDENTITY;
                if matches!(support, Kind::Capsule) {
                    fixed.rotation = horizontal;
                }
                if support == Kind::PointHull {
                    // Present the interior of one outward facet to the capsule.
                    let hull = tetrahedron(1.);
                    let normal = hull.faces[0];
                    let axis = normal.cross(V::Y);
                    let angle = exact_game_math::atan2(axis.length(), normal.dot(V::Y));
                    fixed.rotation = Quat::from_axis_angle(axis.normalize_or_zero(), angle);
                    let face_centre = (hull.points[0] + hull.points[1] + hull.points[2]) / 3.;
                    fixed.translation = -fixed.rotation.rotate(face_centre);
                }
                if support.child() {
                    let local = child_pose(1.);
                    fixed.rotation = local.rotation.inverse();
                    fixed.translation = -fixed.rotation.rotate(local.translation);
                }
                let mesh = [
                    Vec3::new(-1., 0., -1.),
                    Vec3::new(-1., 0., 1.),
                    Vec3::new(1., 0., -1.),
                    Vec3::new(1., 0., 1.),
                ];
                let triangles = [[0, 1, 2], [1, 3, 2]];
                let terrain = if support.surface() {
                    Solid {
                        parts: triangles.map(|t| Part::triangle(t.map(|i| mesh[i]))).into(),
                        surface: true,
                    }
                } else {
                    support.solid(1.)
                };
                let capsule = Kind::Capsule.solid(1.);
                let terrain = terrain.placed(fixed);
                let top = terrain
                    .iter()
                    .flat_map(|p| p.points.iter().map(|v| v.y + p.radius))
                    .fold(f32::NEG_INFINITY, f32::max);
                let at = Vec3::Y * (top + 0.111);
                let parts: [Kind; 2] =
                    std::array::from_fn(|i| if i == moving { Kind::Capsule } else { support });
                let e = sim.edit(|w| {
                    install_shapes(w, 1., parts);
                    if support.surface() {
                        let floor = TriMesh3D::seal(
                            mesh.into(),
                            triangles.map(|t| t.map(|i| i as u32)).into(),
                        )
                        .unwrap();
                        w.insert_resource(Shapes3D::seal(vec![], vec![floor]).unwrap());
                    }
                    w.capability_mut::<PhysicsTier>()
                        .state
                        .2
                        .geometry
                        .single_capsule_seed = seed;
                    let ends = [w.spawn(()), w.spawn(())];
                    let children = parts.map(|k| k.child().then(|| w.spawn(())));
                    for i in if reverse { [1, 0] } else { [0, 1] } {
                        let is_moving = i == moving;
                        populate(
                            w,
                            ends[i],
                            Launch {
                                kind: parts[i],
                                size: 1.,
                                at: if is_moving { at } else { fixed.translation },
                                active: is_moving,
                                child: children[i],
                                swept: false,
                                linear: Vec3::ZERO,
                                angular: 0.,
                                offset: 0.,
                                asleep: false,
                            },
                        );
                        let pose = if is_moving {
                            Pose {
                                translation: at,
                                rotation: horizontal,
                                ..Pose::IDENTITY
                            }
                        } else {
                            fixed
                        };
                        w.insert(ends[i], Transform(pose));
                    }
                    ends[moving]
                });
                let case = format!("{support:?} moving={moving} reverse={reverse}");
                let required = 1 + u8::from(!matches!(support, Kind::Sphere));
                sim.step(1);
                let rows = sim.world().resource::<ManifoldMetas3D>();
                let count = rows.0.iter().map(|(_, m)| m.count).max().unwrap_or(0);
                drop(rows);
                if count != required {
                    defects.push(format!("{case} uses {count} points, requires {required}"));
                }
                let mut slept = None;
                for tick in 1..=120 {
                    if sim.world().require::<Velocity3D>(e).flags & FLAG_ASLEEP != 0 {
                        slept = Some(tick);
                        break;
                    }
                    if tick < 120 {
                        sim.step(1);
                    }
                }
                let Some(tick) = slept else {
                    defects.push(format!("{case} awake after 120 ticks"));
                    continue;
                };
                let final_count = sim
                    .world()
                    .resource::<ManifoldMetas3D>()
                    .0
                    .iter()
                    .map(|(_, m)| m.count)
                    .max()
                    .unwrap_or(0);
                if final_count != required {
                    defects.push(format!(
                        "{case} settled on {final_count} points, requires {required}"
                    ));
                }
                let settled = rows_of(&sim, e);
                let gap = solid_separation(&capsule.placed(end_pose(&sim, e)), &terrain, PLANAR).0;
                if !(-0.01..=0.01).contains(&gap) {
                    defects.push(format!("{case} settles at separation {gap}"));
                }
                for _ in 0..600 {
                    sim.step(1);
                    if rows_of(&sim, e) != settled {
                        defects.push(format!("{case} changed during the hold"));
                        break;
                    }
                }
                println!("{case} points={count} slept={tick} gap={gap}");
            }
        }
    }
    defects
}
