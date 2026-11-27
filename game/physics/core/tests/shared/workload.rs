//! The same workloads drive phase and heap checks.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) enum Load {
    Pile,
    Sleeper,
    Churn,
}

fn ground(w: &mut World, x: f32) {
    body(w, x, -0.5, MotionKind::STATIC, block(0.55, 0.5));
}

fn box_at(w: &mut World, x: f32, y: f32) -> Entity {
    body(w, x, y, MotionKind::DYNAMIC, block(0.5, 0.5))
}

fn launch(w: &mut World, probe: Entity) {
    let pose = Pose {
        translation: Vec3::X * -8.,
        ..Pose::IDENTITY
    };
    w.insert(probe, Transform(pose));
    velocity(w, probe, 120., 0.);
}

pub(super) fn fixture(load: Load, n: u64, with_sweep: bool) -> (Sim, Option<Entity>, Vec<Entity>) {
    let mut sim = scene();
    let (probe, movers) = sim.edit(|w| {
        let mut config = w.resource_mut::<PhysicsConfig>();
        config.quiet_ticks = u16::MAX.into();
        drop(config);
        let probe = with_sweep.then(|| {
            body(w, -6.8, 0., MotionKind::STATIC, block(0.01, 1.));
            let e = body(w, -8., 0., MotionKind::DYNAMIC, circle(0.05));
            swept(w, e);
            e
        });
        let mut movers = Vec::new();
        for i in 0..n {
            let x = 4. * i as f32;
            ground(w, x);
            match load {
                Load::Pile => {
                    for y in [0.5, 1.5, 2.5, 3.5] {
                        box_at(w, x, y);
                    }
                }
                Load::Sleeper => {
                    let e = box_at(w, x, 0.5);
                    sleep(w, e);
                    movers.push(e);
                }
                Load::Churn => movers.push(box_at(w, x, 0.5)),
            }
        }
        (probe, movers)
    });
    (sim, probe, movers)
}

pub(super) fn edit(w: &mut World, load: Load, probe: Option<Entity>, movers: &mut [Entity]) {
    if let Some(e) = probe {
        launch(w, e);
    }
    match load {
        Load::Pile => {}
        Load::Sleeper => velocity(w, movers[0], 0.001, 0.),
        Load::Churn => {
            for e in movers.iter().copied() {
                w.despawn(e);
            }
            for (i, e) in movers.iter_mut().enumerate() {
                *e = box_at(w, 4. * i as f32, 0.5);
            }
        }
    }
}
