//! In the plane the central moment is a scalar at every orientation.
mod common;
use common::*;

fn free_rectangles(hz: u32, substeps: u32, ticks: usize) {
    let mut sim = scene();
    let bodies = sim.edit(|w| {
        w.resource_mut::<Limits>().max_substeps = 8;
        w.insert_resource(PhysicsConfig {
            dt: 1. / hz as f32,
            contact_hertz: 1.,
            substeps,
            ..PhysicsConfig::default()
        });
        let mut bodies = Vec::new();
        for (x, y) in [(1., 1.), (0.1, 0.3), (0.025, 0.7), (1., 0.07)] {
            for spin in [-21., -7., -0.25, 0.25, 7., 21.] {
                let pose = Pose {
                    translation: Vec3::X * (4 * bodies.len()) as f32,
                    ..Pose::IDENTITY
                };
                let mut def = BodyDef::new(Motion::Dynamic, pose);
                def.angular_velocity = spin;
                def.gravity_scale = 0.;
                def.sleep_allowed = false;
                let mut part = BodyShape::new(block(x, y));
                part.touches = 0;
                let root = spawn_body(w, def, &[part]).unwrap();
                let moment = (x * x + y * y) / 3.;
                bodies.push((root, moment, moment * spin, moment * spin * spin));
            }
        }
        bodies
    });
    for _ in 0..ticks {
        sim.step(1);
        for &(root, moment, momentum, twice_energy) in &bodies {
            let spin = sim.world().require::<Velocity2D>(root).angular;
            assert_eq!(
                (moment * spin, moment * spin * spin),
                (momentum, twice_energy)
            );
        }
    }
}

#[test]
fn free_rectangles_keep_angular_momentum_and_energy_on_the_first_tick() {
    family(1);
}

#[test]
fn torque_free_family() {
    family(1000);
}

fn family(ticks: usize) {
    for hz in [30, 60, 120, 240] {
        for substeps in [1, 2, 4, 8] {
            free_rectangles(hz, substeps, ticks);
        }
    }
}
