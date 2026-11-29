use super::*;
pub(super) fn column(ratio: f32, g: f32, inverted: bool, swept: bool) -> (Sim, Vec<Entity>) {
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

pub(crate) fn swept_top_load(arm: impl FnOnce(&mut World)) -> Result<(), &'static str> {
    let (mut sim, boxes) = column(10., 3.5, false, true);
    sim.edit(arm);
    let mut clamps = 0;
    for tick in 1..300 {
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
    for (tick, advance) in [(300, 1), (600, 300), (1200, 600)] {
        sim.step(advance);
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
