use super::*;

#[test]
#[ignore = "hourly: thin resting contacts"]
fn thin_plates_and_floors_support_sliding_and_sleep() {
    let mut failures = Vec::new();
    for swept in [false, true] {
        for (half, floor_half) in [(0.002, 0.5), (0.5, 0.002)] {
            for speed in [0., 2.] {
                let mut sim = scene();
                let e = sim.edit(|w| {
                    gravity(w);
                    body(
                        w,
                        0.,
                        -floor_half,
                        MotionKind::STATIC,
                        Shape::Box {
                            half: Vec3::new(8., floor_half, 8.),
                        },
                    );
                    let e = body(w, 0., half, MotionKind::DYNAMIC, block(0.5, half));
                    select_sweep(w, e, swept);
                    velocity(w, e, speed, 0.);
                    e
                });
                let mut impacts = 0;
                let mut sleep = None;
                for tick in 1..=120 {
                    sim.step(1);
                    impacts += sim.world().resource::<Impacts>().as_slice().len();
                    if sim.world().require::<Velocity>(e).flags == FLAG_ASLEEP {
                        sleep.get_or_insert(tick);
                    }
                }
                let x = sim.world().require::<Transform>(e).0.translation.x;
                let expected = speed * speed / 10.;
                let clamps = sim.world().resource::<SolverDiagnostics>().clamped_ccd;
                let ok = (x - expected).abs() <= 0.01
                    && sleep.is_some_and(|t| t <= if speed == 0. { 30 } else { 60 })
                    && clamps == 0
                    && (speed > 0. || impacts == 0);
                println!("swept={swept} half={half} floor={floor_half} speed={speed} x={x} sleep={sleep:?} impacts={impacts} clamps={clamps}");
                if !ok {
                    failures.push((swept, half, floor_half, speed));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
#[ignore = "hourly: thin pile"]
fn twenty_thin_plates_settle_in_order() {
    for swept in [true, false] {
        let mut sim = scene();
        let bodies = sim.edit(|w| {
            gravity(w);
            floor(w);
            w.resource_mut::<Limits>().max_impacts = 8192;
            (0..20)
                .map(|i| {
                    let e = body(
                        w,
                        0.,
                        (2 * i + 1) as f32 * 0.002,
                        MotionKind::DYNAMIC,
                        block(0.5, 0.002),
                    );
                    select_sweep(w, e, swept);
                    e
                })
                .collect::<Vec<_>>()
        });
        let mut previous = None;
        for tick in [300, 600] {
            sim.step(300);
            let heights: Vec<_> = bodies
                .iter()
                .map(|&e| sim.world().require::<Transform>(e).0.translation.y)
                .collect();
            let asleep = bodies
                .iter()
                .filter(|&&e| sim.world().require::<Velocity>(e).flags == FLAG_ASLEEP)
                .count();
            println!("thin pile swept={swept} tick={tick} asleep={asleep} heights={heights:?}");
            assert_eq!(asleep, bodies.len());
            assert!(heights[0] >= -0.00001 && heights.windows(2).all(|ys| ys[1] > ys[0]));
            for &body in &bodies {
                assert_eq!(speeds(&sim.world().require::<Velocity>(body)), (0., 0.));
            }
            if let Some(settled) = previous {
                assert_eq!(heights, settled);
            }
            previous = Some(heights);
        }
    }
}

#[test]
#[ignore = "hourly: rolling below the slop radius"]
fn small_ball_rolls_down_a_slope() {
    for swept in [true, false] {
        let mut sim = scene();
        let r = 0.004;
        let angle = 0.2f32;
        let rotation = Quat::from_axis_angle(Vec3::Z, angle);
        let e = sim.edit(|w| {
            gravity(w);
            let floor = body(w, 0., 0., MotionKind::STATIC, block(4., 0.5));
            let e = body(w, 0., 0., MotionKind::DYNAMIC, circle(r));
            for (body, y) in [(floor, -0.5), (e, r)] {
                w.insert(
                    body,
                    Transform(Pose {
                        rotation,
                        translation: rotation.rotate(Vec3::Y * y),
                        ..Pose::IDENTITY
                    }),
                );
            }
            rolling_mass(w, e, r);
            select_sweep(w, e, swept);
            e
        });
        sim.step(60);
        let p = rotation
            .inverse()
            .rotate(sim.world().require::<Transform>(e).0.translation);
        let expected = -0.5 * ROLL_FACTOR * 10. * angle.sin();
        let (speed, spin) = speeds(&sim.world().require::<Velocity>(e));
        let rim_speed = r * spin;
        println!(
            "rolling swept={swept} x={} expected={expected} height={} speed={speed} rim_speed={rim_speed}",
            p.x, p.y
        );
        assert!((p.x - expected).abs() <= 0.01);
        // Constant acceleration for one second gives final speed twice the travel.
        assert!((speed - 2. * expected.abs()).abs() <= 0.01);
        assert!((rim_speed - speed).abs() <= 0.01);
    }
}

#[test]
fn a_closing_pair_at_half_a_unit_per_second_publishes_an_impact() {
    let mut sim = scene();
    sim.edit(|w| {
        no_gravity(w);
        body(w, 0., 0., MotionKind::STATIC, circle(0.25));
        let e = body(w, 0.5, 0., MotionKind::DYNAMIC, circle(0.25));
        select_sweep(w, e, true);
        velocity(w, e, -0.5, 0.);
    });
    sim.step(1);
    let events = sim.world().resource::<Impacts>();
    let impacts = events.as_slice();
    assert_eq!(impacts.len(), 1, "{impacts:?}");
    let expected = sim.world().resource::<PublishedContacts>().0.len() + 1;
    drop(events);
    let report = sim.edit(|w| w.capability::<Tier>().last_report());
    assert_eq!(report.work.published_events, expected as u64);
}

#[test]
fn an_end_hit_leaves_a_slow_resting_pair_clear() {
    let mut sim = scene();
    sim.edit(|w| {
        no_gravity(w);
        let mut c = w.resource_mut::<PhysicsConfig>();
        c.dt = 1. / 64.;
        c.substeps = 1;
        c.contact_hertz = 12.;
        drop(c);
        for (y, gap, speed) in [(0., 0., 0.02), (2., 1., 64.)] {
            body(w, 0., y, MotionKind::STATIC, circle(0.25));
            let e = body(w, 0.5 + gap, y, MotionKind::DYNAMIC, circle(0.25));
            select_sweep(w, e, true);
            velocity(w, e, -speed, 0.);
        }
    });
    sim.step(1);
    let events = sim.world().resource::<Impacts>();
    let impacts = events.as_slice();
    println!("end impacts {impacts:?}");
    assert_eq!(impacts.len(), 1);
    assert_eq!(impacts[0].toi_bits, 1f32.to_bits());
    let expected = sim.world().resource::<PublishedContacts>().0.len() + 1;
    drop(events);
    let report = sim.edit(|w| w.capability::<Tier>().last_report());
    assert_eq!(report.work.published_events, expected as u64);
}
