//! exact2's `cubes` bench (its scene 0), ported: one entity for each of `n` cubes
//! on a grid, each turned every tick about its own axis at its own rate, and a
//! camera on an orbit. exact2 also gives each cube a mesh and a material, and the
//! scene a sun's light and an environment; those are a renderer's, so this port
//! leaves them out and keeps the sun as an entity with a transform.

use crate::geom::{at, looking_at, normalize_or, rotation_y};
use exact_game_core::math::{cos, sin, Quat, Vec3};
use exact_game_core::{components, Data, Game, Input, Registration, Transform, World};

/// What a host passes the scene.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct CubesArgs {
    pub n: u32,
    pub seeded: Seeded,
}

/// A way the port is wrong on purpose, for a check to refuse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Seeded {
    #[default]
    None,
    /// Every cube turns at the slowest rate.
    OneRate,
}

/// A cube's turn each tick.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Spin {
    pub step: Quat,
}

/// The camera's path about the origin.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Orbit {
    pub radius: f32,
    pub height: f32,
    pub period: f32,
}

components! {
    saved: [Spin, Orbit],
}

pub struct Cubes;

impl Game for Cubes {
    type Args = CubesArgs;

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(w: &mut World, args: &CubesArgs) {
        // The smallest cube holding n, in integers.
        let side = (0u32..)
            .find(|s| u64::from(*s).pow(3) >= u64::from(args.n))
            .expect("a side holds n");
        let half = side.saturating_sub(1) as f32 * 0.5;
        for i in 0..args.n {
            // exact2 computes these fractions in double precision.
            let f = |k: f64| ((i as f64 * k).fract() - 0.5) as f32;
            let axis = normalize_or(Vec3::new(f(0.3719), f(0.7331), f(0.1913)), Vec3::Y);
            let rate = match args.seeded {
                Seeded::OneRate => 0.5,
                _ => 0.5 + (i % 7) as f32 * 0.25,
            };
            let position = at(
                (i % side) as f32 * 2.0 - half * 2.0,
                (i / side % side) as f32 * 2.0 - half * 2.0,
                (i / (side * side)) as f32 * 2.0 - half * 2.0,
            );
            let step = Quat::from_axis_angle(axis, rate / 60.0);
            w.spawn((Transform(position), Spin { step }));
        }
        let radius = 1.8 * side as f32 + 6.0;
        let eye = looking_at(at(radius, radius * 0.35, 0.0), Vec3::ZERO, Vec3::Y);
        let orbit = Orbit {
            radius,
            height: radius * 0.35,
            period: 20.0,
        };
        w.spawn((Transform(eye), orbit));
        w.spawn(Transform(looking_at(
            at(0.38, 0.77, 0.51),
            Vec3::ZERO,
            Vec3::Y,
        )));
    }

    fn tick(w: &mut World, _: &Input, _: &CubesArgs) {
        w.query::<(&Spin, &mut Transform)>()
            .for_each_run(|_, (spins, poses)| {
                for (spin, t) in spins.iter().zip(poses) {
                    t.0.rotation = (spin.step * t.0.rotation).normalize();
                }
            });
        let seconds = (w.tick().0 + 1) as f32 / 60.0;
        w.query::<(&Orbit, &mut Transform)>()
            .for_each(|(orbit, mut t)| {
                let angle = seconds * std::f32::consts::TAU / orbit.period;
                if orbit.radius == 0.0 {
                    t.0.rotation = rotation_y(angle);
                    return;
                }
                let eye = at(
                    cos(angle) * orbit.radius,
                    orbit.height,
                    sin(angle) * orbit.radius,
                );
                *t = Transform(looking_at(eye, Vec3::ZERO, Vec3::Y));
            });
    }
}
