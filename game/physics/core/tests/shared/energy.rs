use super::*;

// Maximum kinetic energy (unit mass, inverse inertia six), vertical
// displacement, and horizontal displacement in the support's frame.
fn trace(
    height: usize,
    translation: bool,
    rotation: bool,
    restitution: f32,
    kick: bool,
    initial_speed: f32,
) -> [f32; 3] {
    let mut sim = scene();
    let (support, bodies) = sim.edit(|w| {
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
                        friction: 0.5,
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
        if kick && tick == 599 {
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
            if tick > 300 {
                max_change = max_change.max((p.y - previous[i]).abs());
            }
            previous[i] = p.y;
            sample[0] += kinetic(sim.world(), e);
            sample[1] = sample[1].max((p.y - 1. - i as f32).abs());
            sample[2] = sample[2].max(p.x.hypot(p.z));
        }
        if !translation && !rotation && !kick && (tick == 300 || tick == 600) {
            println!("settled n={height} tick={tick} asleep={asleep} speed={speed:?} sag={} height_change={max_change}", sample[1]);
            let c = sim.world().resource::<PhysicsConfig>();
            assert_eq!(asleep, height);
            assert!(speed[0] < c.linear_sleep_speed && speed[1] < c.angular_sleep_speed);
            // An asleep pose is retained exactly. Allow one gravity displacement
            // per substep of compliant compression at each supporting contact.
            assert!(max_change == 0.);
            assert!(
                sample[1] <= height as f32 * (c.slop + 10. * (c.dt / c.substeps as f32).powi(2))
            );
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
    peak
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
        let seen = trace(h, translate, rotate, e, false, 0.);
        let bounds = bounds(h, translate, rotate);
        assert_eq!(check(seen, bounds), Ok(()), "{seen:?} outside {bounds:?}");
        println!("height {h} translate {translate} rotate {rotate} restitution {e}: {seen:?}");
    }
}

#[test]
#[ignore = "hourly: late energy and drift seed"]
fn a_late_kick_exceeds_the_energy_and_drift_bounds() {
    let peak = trace(1, false, false, 0., true, 0.);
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
    let peak = trace(1, true, false, 0., false, 0.5);
    let mut limit = bounds(1, true, false);
    limit[2] = 0.005;
    println!("matched translating support {peak:?} bounds {limit:?}");
    assert_eq!(check(peak, limit), Ok(()));
}
