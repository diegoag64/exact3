/// A cube can cross a side wall by turning while its centre follows a flat platform.
#[test]
#[ignore = "run by the sweep replay"]
fn spinning_carries() {
    for (i, (spin, gap, lift, down)) in [
        (-40., 0.1, 0., -3.),
        (40., 0.1, 0., -3.),
        (40., 0.18, 0.006, -3.),
        (40., 0.12, 0.006, -3.),
        (-40., 0.12, 0.006, -3.),
        (0., 0.12, 0.006, -3.),
    ]
    .into_iter()
    .enumerate()
    {
        if !crate::capture::selected(i) {
            continue;
        }
        for div in divisions() {
            let mut sim = scene();
            let ids = sim.edit(|w| {
                no_gravity(w);
                w.resource_mut::<Limits>().max_ccd_advances = 0;
                let mut c = w.resource_mut::<PhysicsConfig>();
                c.substeps = 1;
                c.dt = H / div as f32;
                c.contact_hertz = 12.;
                drop(c);
                let objects = [
                    object(cuboid(2., 0.25, 2.), -Vec3::Y * 0.25),
                    object(
                        if PLANAR {
                            circle(0.25)
                        } else {
                            cuboid(0.25, 0.25, 0.25)
                        },
                        Vec3::Y * (0.25 + lift),
                    ),
                    object(cuboid(0.1, 1., 1.), Vec3::X * (0.35 + gap)),
                ];
                let ids: [Entity; 3] = std::array::from_fn(|k| {
                    let o = objects[k];
                    let e = body(
                        w,
                        o.pose.translation.x,
                        o.pose.translation.y,
                        [1, 2, 0][k],
                        o.shape,
                    );
                    w.insert(
                        e,
                        Material {
                            friction: 0.,
                            restitution: 0.,
                        },
                    );
                    e
                });
                select_sweep(w, ids[1], true);
                let axis = if PLANAR { Vec3::Z } else { Vec3::Y };
                motion(w, ids[1], Vec3::new(3., down, 0.), axis * spin);
                if PLANAR {
                    // A round root touches the platform; its elevated child
                    // sweeps across the wall when the root keeps turning.
                    let mut tip = object(circle(0.05), objects[1].pose.translation);
                    let local = Pose {
                        translation: Vec3::Y * 0.7,
                        ..Pose::IDENTITY
                    };
                    tip.child = Some(local);
                    let child = w.spawn((
                        Transform(local),
                        Collider::new(tip.shape),
                        Material {
                            friction: 0.,
                            restitution: 0.,
                        },
                    ));
                    w.set_parent(child, Some(ids[1])).unwrap();
                    rec(
                        w,
                        i,
                        div,
                        &[ids[0], ids[1], ids[2], ids[1]],
                        &[objects[0], objects[1], objects[2], tip],
                        Surface::Volumes,
                        vec![],
                    );
                } else {
                    rec(w, i, div, &ids, &objects, Surface::Volumes, vec![]);
                }
                ids
            });
            for j in 1..=div {
                sim.edit(|w| {
                    let pose = Pose {
                        translation: Vec3::new(0.05 * j as f32 / div as f32, -0.25, 0.),
                        ..Pose::IDENTITY
                    };
                    w.insert(ids[0], KinematicTarget { active: 1, pose });
                    step(w).unwrap();
                });
                publish(&mut sim, ids);
            }
        }
    }
}

/// Use signed face separation as well as depth: a slab can pass entirely
/// through another while every point is less than one slop inside.
#[test]
#[ignore = "run by the sweep replay"]
fn thin_prescribed_solids() {
    for i in 0..if PLANAR { 6 } else { 3 } {
        let half = [0.001, 0.0005, 0.00025][i % 3];
        let front = i >= 3;
        for meet in [false, true] {
            let case = 2 * i + usize::from(meet);
            if !crate::capture::selected(case) {
                continue;
            }
            for div in divisions() {
                let start = 2.5 * half;
                let target = if meet {
                    if front {
                        half
                    } else {
                        2. * half
                    }
                } else {
                    -start
                };
                let mut sim = scene();
                let ids = sim.edit(|w| {
                    no_gravity(w);
                    let mut c = w.resource_mut::<PhysicsConfig>();
                    c.dt = H / div as f32;
                    c.substeps = 1;
                    c.contact_hertz = 12.;
                    drop(c);
                    let shape = cuboid(1., half, 1.);
                    let ids = [body(w, 0., 0., 0, shape), body(w, 0., start, 1, shape)];
                    let surface = if front {
                        chain(w, ids[0], 2.);
                        Surface::Chain { width: 2. }
                    } else {
                        Surface::Volumes
                    };
                    select_sweep(w, ids[1], true);
                    rec(
                        w,
                        case,
                        div,
                        &ids,
                        &[object(shape, Vec3::ZERO), object(shape, Vec3::Y * start)],
                        surface,
                        vec![],
                    );
                    ids
                });
                let mut refused = false;
                for j in 1..=div {
                    let y = start + (target - start) * (j as f32 / div as f32);
                    sim.edit(|w| {
                        w.insert(
                            ids[1],
                            KinematicTarget {
                                active: 1,
                                pose: Pose {
                                    translation: Vec3::Y * y,
                                    ..Pose::IDENTITY
                                },
                            },
                        )
                    });
                    let before = sim.save();
                    match sim.edit(step) {
                        Ok(_) => {
                            publish(&mut sim, ids);
                        }
                        Err(StepError::IncompatiblePrescribedPaths(pair)) => {
                            assert_eq!(
                                pair,
                                Pair::new(
                                    EntityKey::from_entity(ids[0]),
                                    EntityKey::from_entity(ids[1])
                                )
                                .unwrap()
                            );
                            assert_eq!(sim.save(), before);
                            refused = true;
                            break;
                        }
                        Err(e) => panic!("{e:?}"),
                    }
                }
                assert_eq!(
                    refused,
                    !meet,
                    "half {half}, target {target}, final centre {}",
                    sim.world().require::<Transform>(ids[1]).0.translation.y
                );
            }
        }
    }
}
