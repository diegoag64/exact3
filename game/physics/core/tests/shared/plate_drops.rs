use super::*;

#[test]
#[ignore = "hourly: thin plate impacts"]
fn tilted_sliding_and_spinning_plates() {
    let mut cases = vec![(0., 2, 0., 0., true), (0., 2, 0., 5., false)];
    for angle in [1e-6, 1e-4, 1e-2, 0.1] {
        cases.push((angle, 2, 0., 0., false));
    }
    for axis in if DIMENSION == 2 { 2..3 } else { 0..3 } {
        for spin in [0.01, 1.] {
            cases.push((0., axis, spin, 0., false));
        }
    }
    let mut failures = Vec::new();
    for surface in 0..if DIMENSION == 3 { 2 } else { 1 } {
        for &(angle, axis, rate, slide, compound) in &cases {
            let mut sim = scene();
            let e = sim.edit(|w| {
                gravity(w);
                if surface == 0 {
                    body(
                        w,
                        0.,
                        -0.5,
                        MotionKind::STATIC,
                        Shape::Box {
                            half: Vec3::new(8., 0.5, 8.),
                        },
                    );
                } else {
                    terrain(w, 0.);
                }
                let e = body(w, 0., 0.602, MotionKind::DYNAMIC, block(0.1, 0.002));
                w.insert(
                    e,
                    Transform(Pose {
                        translation: Vec3::Y * 0.602,
                        rotation: Quat::from_axis_angle(Vec3::Z, angle),
                        ..Pose::IDENTITY
                    }),
                );
                if compound {
                    w.remove::<Collider>(e);
                    for x in [-0.05, 0.05] {
                        let part = w.spawn((
                            Transform(Pose {
                                translation: Vec3::X * x,
                                ..Pose::IDENTITY
                            }),
                            Collider::new(block(0.05, 0.002)),
                        ));
                        w.set_parent(part, Some(e)).unwrap();
                    }
                }
                velocity(w, e, slide, -30.);
                spin(w, e, axis, rate);
                select_sweep(w, e, true);
                e
            });
            let mut kick = 0f32;
            let mut burial = 0f32;
            let mut slept = None;
            let mut impact_x = None;
            for tick in 1..=240 {
                sim.step(1);
                let v = sim.world().require::<Velocity>(e);
                let pose = sim.world().require::<Transform>(e).0;
                let reach = [Vec3::X * 0.1, Vec3::Y * 0.002, Vec3::Z * 0.5]
                    .map(|v| pose.rotation.rotate(v).y.abs())
                    .iter()
                    .sum::<f32>();
                burial = burial.max(reach - pose.translation.y);
                if impact_x.is_none() && !sim.world().resource::<Impacts>().as_slice().is_empty() {
                    impact_x = Some((tick, pose.translation.x));
                    kick = (v.linear[0] - slide).hypot(*v.linear.get(2).unwrap_or(&0.));
                }
                if v.flags == FLAG_ASLEEP {
                    slept.get_or_insert(tick);
                } else {
                    slept = None;
                }
            }
            let p = sim.world().require::<Transform>(e).0.translation;
            // A fast impact has no tangential impulse. Friction starts when the
            // plate lands. One tick of uncertainty covers the first resting row.
            let flight = 1.2 / (30. + (900f32 + 12.).sqrt());
            let target = slide * flight + slide * slide / 10. - slide / 480.;
            let position_error = (p.x - target).hypot(p.z);
            println!("drop {surface} {angle} {axis} {rate} {slide} {compound} kick {kick} burial {burial} x {} z {} y {} sleep {slept:?} hit {impact_x:?}",p.x,p.z,p.y);
            let tier = if DIMENSION == 2 { "planar" } else { "spatial" };
            let ground = if surface == 0 { "box" } else { "mesh" };
            let case = if compound {
                "compound".to_owned()
            } else if slide > 0. {
                "slide".to_owned()
            } else if rate > 0. {
                format!("spin_{}_{rate:e}", ["x", "y", "z"][axis])
            } else {
                format!("tilt_{angle:e}")
            };
            let key = format!("{tier}_{ground}_{case}");
            let reading = format!(
                "{key} = \"{kick:.6} {burial:.6} {:.6} {:.6} {:.6} {slept:?}\"",
                p.x, p.y, p.z
            );
            let pin = include_str!("../../../awaited.toml")
                .lines()
                .find(|line| line.starts_with(&format!("{key} = ")));
            let misses = burial > 1e-4
                || (p.y - 0.002).abs() > 1e-4
                || slept.is_none()
                || position_error > 1e-4 + slide / 60.
                || impact_x.is_none()
                || (slide > 0.
                    && (impact_x.unwrap().1 - slide * impact_x.unwrap().0 as f32 / 60.).abs()
                        > 1e-4 + 5. / 3600.);
            let misses = misses || kick > if slide > 0. { 5. / 60. } else { 1e-4 };
            if misses {
                println!("open {reading}");
            }
            if pin != misses.then_some(reading.as_str()) {
                failures.push((surface, angle, axis, rate, slide, compound));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
