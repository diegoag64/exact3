mod common;
use common::*;
fn column(ratio: f32, g: f32, inverted: bool, swept: bool) -> (Sim, Vec<Entity>) {
    let mut sim = scene();
    let bodies = sim.edit(|w| {
        w.insert_resource(Gravity3D {
            acceleration: [0., -g, 0.],
        });
        w.resource_mut::<Limits>().max_impacts = 8192;
        let (_, b) = stack(w, 1, 10, false);
        for &e in &b {
            select_sweep(w, e, swept);
        }
        set(
            w,
            b[if inverted { 0 } else { 9 }],
            MassProps3D {
                inv_mass: 1. / ratio,
                inv_inertia: [6. / ratio, 6. / ratio, 6. / ratio, 0., 0., 0.],
                ..Default::default()
            },
        );
        b
    });
    (sim, bodies)
}

fn mass_ratio(ratio: f32, g: f32, depth: f32, inverted: bool) {
    for swept in [false, true] {
        let (mut sim, bodies) = column(ratio, g, inverted, swept);
        sim.step(1200);
        let mut surface = 0.;
        let settled: Vec<_> = bodies
            .iter()
            .map(|&e| sim.world().get::<Transform>(e).unwrap().0)
            .collect();
        for &e in &bodies {
            let pose = sim.world().get::<Transform>(e).unwrap().0;
            let lo = pose.translation.y
                - 0.5
                    * (pose.rotation.rotate(Vec3::X).y.abs()
                        + pose.rotation.rotate(Vec3::Y).y.abs()
                        + pose.rotation.rotate(Vec3::Z).y.abs());
            assert!(
                (surface - lo) <= depth && lo - surface < 0.001,
                "mass {ratio} inverted {inverted} surface {surface} bottom {lo}"
            );
            surface = 2. * pose.translation.y - lo;
            assert_eq!(
                sim.world().get::<Velocity3D>(e).unwrap().flags,
                FLAG_ASLEEP,
                "mass {ratio} inverted {inverted}"
            );
        }
        sim.step(600);
        for (&e, pose) in bodies.iter().zip(settled) {
            assert_eq!(sim.world().get::<Transform>(e).unwrap().0, pose);
        }
    }
}
#[test]
fn ordinary_mass_ratios_keep_support() {
    for inverted in [false, true] {
        mass_ratio(1., 3.5, 0.01, inverted);
        mass_ratio(10., 3.5, 0.01, inverted);
    }
}
#[test]
fn heavy_mass_ratio_keeps_support() {
    mass_ratio(100., 9., 0.08, false);
}
#[test]
fn heavy_base_keeps_support() {
    mass_ratio(100., 9., 0.08, true);
}

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    ResetOnClamp,
    Creep,
}

fn swept_top_load(fault: Fault) -> Result<(), &'static str> {
    let (mut sim, boxes) = column(10., 3.5, false, true);
    let mut clamps = 0;
    for tick in 1..=300 {
        sim.step(1);
        let now = sim.world().resource::<SolverDiagnostics>().clamped_ccd;
        if tick > 1 && now > clamps {
            let config = *sim.world().resource::<PhysicsConfig>();
            let below = |v: [f32; 3], threshold| Vec3::new(v[0], v[1], v[2]).length() < threshold;
            let quiet = boxes.iter().all(|&e| {
                let v = sim.world().require::<Velocity3D>(e);
                below(v.linear, config.linear_sleep_speed)
                    && below(v.angular, config.angular_sleep_speed)
            });
            if quiet {
                if fault == Fault::ResetOnClamp {
                    sim.edit(|w| {
                        for &e in &boxes {
                            let mut v = *w.require::<Velocity3D>(e);
                            v.quiet_ticks = 0;
                            set(w, e, v);
                        }
                    });
                }
                if boxes
                    .iter()
                    .any(|&e| sim.world().require::<Velocity3D>(e).quiet_ticks == 0)
                {
                    return Err("supported clamp reset quiet time");
                }
            }
        }
        clamps = now;
    }
    let poses = |s: &Sim| {
        boxes
            .iter()
            .map(|&e| s.world().require::<Transform>(e).0)
            .collect::<Vec<_>>()
    };
    let settled = poses(&sim);
    for (tick, advance) in [(300, 0), (600, 300), (1200, 600)] {
        sim.step(advance);
        if tick == 600 && fault == Fault::Creep {
            sim.edit(|w| {
                let mut t = *w.require::<Transform>(boxes[9]);
                t.0.translation.x += 0.001;
                w.insert(boxes[9], t);
            });
        }
        if poses(&sim) != settled {
            return Err("settled stack crept");
        }
        if !boxes.iter().all(|&e| {
            let v = sim.world().require::<Velocity3D>(e);
            v.flags == FLAG_ASLEEP && v.linear == [0.; 3] && v.angular == [0.; 3]
        }) {
            return Err("stack still moving");
        }
        let now = sim.world().resource::<SolverDiagnostics>().clamped_ccd;
        println!(
            "swept top load tick={tick} asleep={} speed=0 clamps={now}",
            boxes.len()
        );
        if now != clamps {
            return Err("settled stack clamped");
        }
    }
    Ok(())
}

#[test]
fn swept_top_load_holds_its_sleeping_pose() {
    assert_eq!(swept_top_load(Fault::None), Ok(()));
}

#[test]
fn seeded_wake_and_creep_disturb_a_supported_stack() {
    assert_eq!(
        swept_top_load(Fault::ResetOnClamp),
        Err("supported clamp reset quiet time")
    );
    assert_eq!(swept_top_load(Fault::Creep), Err("settled stack crept"));
}
