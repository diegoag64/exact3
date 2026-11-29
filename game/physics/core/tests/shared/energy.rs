use super::*;

#[derive(PartialEq, Clone, Copy)]
enum Fault {
    None,
    Kick,
    Wake,
    Velocity,
    Sag,
}

// Maximum kinetic energy (unit mass, inverse inertia six), vertical
// displacement, and horizontal displacement in the support's frame.
fn trace(
    height: usize,
    translation: bool,
    rotation: bool,
    restitution: f32,
    fault: Fault,
    initial_speed: f32,
) -> Result<[f32; 3], (usize, &'static str)> {
    let mut sim = scene();
    let (support, bodies) = sim.edit(|w| {
        arm(
            w,
            match fault {
                Fault::Wake => SupportFault::NeverQuiet,
                Fault::Velocity => SupportFault::KeepVelocity,
                Fault::Sag => SupportFault::LooseFloor,
                _ => SupportFault::None,
            },
        );
        if fault == Fault::Sag {
            w.resource_mut::<PhysicsConfig>().quiet_ticks = 180;
        }
        gravity(w);
        w.resource_mut::<Limits>().max_impacts = 8192;
        let support = body(w, 0., -0.5, MotionKind::KINEMATIC, block(5., 0.5));
        let bodies = (0..height)
            .map(|i| {
                let e = body(w, 0., i as f32 + 0.5, MotionKind::DYNAMIC, block(0.5, 0.5));
                let mut r = *w.require::<Rigid>(e);
                r.ccd_mode = CcdMode::SWEPT;
                set(w, e, r);
                w.insert(
                    e,
                    Material {
                        friction: if fault == Fault::Velocity { 0. } else { 0.5 },
                        restitution,
                    },
                );
                if initial_speed != 0. {
                    velocity(w, e, initial_speed, 0.);
                }
                e
            })
            .collect::<Vec<_>>();
        (support, bodies)
    });
    let print_samples = std::env::var_os("SWEPT_ENERGY_SAMPLES").is_some();
    let mut previous = vec![0.; height];
    let mut max_change = 0f32;
    let mut peak = [0f32; 3];
    for tick in 1..=600 {
        let phase = tick as f32 / 60.;
        let pivot = Vec3::new(if translation { 0.5 * phase.sin() } else { 0. }, -0.5, 0.);
        let orientation =
            Quat::from_axis_angle(Vec3::Z, if rotation { 0.05 * phase.sin() } else { 0. });
        if translation || rotation {
            sim.edit(|w| {
                w.insert(
                    support,
                    KinematicTarget {
                        active: 1,
                        pose: Pose {
                            translation: pivot,
                            rotation: orientation,
                            ..Pose::IDENTITY
                        },
                    },
                )
            });
        }
        if fault == Fault::Kick && tick == 599 {
            sim.edit(|w| velocity(w, bodies[0], 6., 3.));
        }
        sim.step(1);
        let mut sample = [0f32; 3];
        let mut asleep = 0;
        let mut speed = [0f32; 2];
        for (i, &e) in bodies.iter().enumerate() {
            let p = orientation
                .inverse()
                .rotate(sim.world().require::<Transform>(e).0.translation - pivot);
            let v = sim.world().require::<Velocity>(e);
            asleep += usize::from(v.flags == FLAG_ASLEEP);
            let (linear, angular) = speeds(&v);
            speed[0] = speed[0].max(linear);
            speed[1] = speed[1].max(angular);
            if tick >= 300 {
                max_change = max_change.max((p.y - previous[i]).abs());
            }
            previous[i] = p.y;
            sample[0] += kinetic(sim.world(), e);
            sample[1] = sample[1].max((p.y - 1. - i as f32).abs());
            sample[2] = sample[2].max(p.x.hypot(p.z));
        }
        if !translation && !rotation && fault != Fault::Kick && (tick == 300 || tick == 600) {
            println!("settled n={height} tick={tick} asleep={asleep} speed={speed:?} sag={} height_change={max_change}", sample[1]);
            let c = sim.world().resource::<PhysicsConfig>();
            if asleep != height {
                return Err((tick, "awake"));
            }
            if speed != [0., 0.] {
                return Err((tick, "sleeping velocity"));
            }
            if sample[1] > height as f32 * (c.slop + 10. * (c.dt / c.substeps as f32).powi(2)) {
                return Err((tick, "sag"));
            }
            if max_change != 0. {
                return Err((tick, "height changed"));
            }
        }
        if print_samples {
            println!(
                "sample {height} {translation} {rotation} {restitution} {tick} {} {} {}",
                sample[0], sample[1], sample[2]
            );
        }
        for i in 0..3 {
            assert!(sample[i].is_finite());
            peak[i] = peak[i].max(sample[i]);
        }
    }
    Ok(peak)
}

fn bounds(h: usize, translate: bool, rotate: bool) -> [f32; 3] {
    let n = h as f32;
    if rotate {
        // The centre is one unit from the pivot and the box inertia is 1/6.
        // Include the normal speed acquired in one gravity substep.
        let omega = 0.05f32;
        [
            0.5 * ((1. + 1. / 6.) * omega.powi(2) + (10f32 / 240.).powi(2)),
            0.0052,
            0.005,
        ]
    } else if translate {
        // The floor starts at 0.5 while the box starts at rest. Friction
        // removes the initial slip in v/(mu*g), over v^2/(2*mu*g).
        let v = 0.5f32;
        [
            0.5 * (v * v + (10f32 / 240.).powi(2)),
            0.0052,
            v * v / (2. * 0.5 * 10.) + 0.005,
        ]
    } else {
        let depth = 0.005 + 10. / (240. * 240.);
        [10. * depth * n * (n + 1.) / 2., depth * n, 0.005]
    }
}

fn check(peak: [f32; 3], bounds: [f32; 3]) -> Result<(), [bool; 3]> {
    let over = std::array::from_fn(|i| peak[i] > bounds[i]);
    if over.contains(&true) {
        Err(over)
    } else {
        Ok(())
    }
}

#[test]
#[ignore = "hourly: 600 ticks per support"]
fn swept_stacks_and_moving_supports_hold_for_600_ticks() {
    for (h, translate, rotate, e) in [
        (3, false, false, 0.),
        (6, false, false, 0.),
        (10, false, false, 0.),
        (1, true, false, 0.),
        (1, false, true, 0.),
        (1, false, false, 0.),
        (1, false, false, 0.5),
        (1, false, false, 1.),
    ] {
        let seen = trace(h, translate, rotate, e, Fault::None, 0.).unwrap();
        let bounds = bounds(h, translate, rotate);
        assert_eq!(check(seen, bounds), Ok(()), "{seen:?} outside {bounds:?}");
        println!("height {h} translate {translate} rotate {rotate} restitution {e}: {seen:?}");
    }
}

#[test]
#[ignore = "hourly: late energy and drift seed"]
fn a_late_kick_exceeds_the_energy_and_drift_bounds() {
    let peak = trace(1, false, false, 0., Fault::Kick, 0.).unwrap();
    let limit = bounds(1, false, false);
    assert_eq!(
        check(peak, limit),
        Err([true; 3]),
        "kick {peak:?} within {limit:?}"
    );
}

#[test]
#[ignore = "hourly: translation without initial slip"]
fn a_body_moving_with_its_support_stays_within_one_slop() {
    let peak = trace(1, true, false, 0., Fault::None, 0.5).unwrap();
    let mut limit = bounds(1, true, false);
    limit[2] = 0.005;
    println!("matched translating support {peak:?} bounds {limit:?}");
    assert_eq!(check(peak, limit), Ok(()));
}

#[test]
#[ignore = "hourly: settled-state seeds"]
fn a_disturbed_sleeping_publication_is_refused_at_tick_300() {
    for (fault, reason) in [
        (Fault::Wake, "awake"),
        (Fault::Velocity, "sleeping velocity"),
        (Fault::Sag, "sag"),
    ] {
        let speed = if fault == Fault::Velocity { 0.001 } else { 0. };
        assert_eq!(trace(1, false, false, 0., fault, speed), Err((300, reason)));
    }
}

#[test]
fn entering_sleep_finishes_the_last_drift_once() {
    for (fault, expected) in [
        (SupportFault::None, true),
        (SupportFault::ExtraDrift, false),
    ] {
        let mut sim = scene();
        let e = sim.edit(|w| {
            no_gravity(w);
            w.resource_mut::<PhysicsConfig>().quiet_ticks = 1;
            let e = body(w, 0., 1., MotionKind::DYNAMIC, block(0.5, 0.5));
            velocity(w, e, 0.001, 0.);
            arm(w, fault);
            e
        });
        sim.step(1);
        let dt = sim.world().resource::<PhysicsConfig>().dt;
        assert_eq!(sim.world().require::<Velocity>(e).flags, FLAG_ASLEEP);
        let x = sim.world().require::<Transform>(e).0.translation.x;
        assert_eq!((x - dt * 0.001).abs() < 1e-9, expected, "{fault:?} x={x}");
    }
}
