#![forbid(unsafe_code)]
//! The compare trial's drawn cubes (`game/trials/compare/src/{cubes,geom}.rs` and
//! `frame/mod.rs`), as a page: the same setup, tick, looks and camera.

use exact_game_2d::{Atlas, Sprite, Sprites};
use exact_game_core::math::{cos, sin, Pose, Quat, Vec2, Vec3};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    Transform, ViewTick, World,
};
use exact_game_mesh::{Mesh, Meshes, Model, ModelId, Part, Vertex};
use exact_game_web::{Renderer, WebGame};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Turning {
    #[default]
    All,
    OneInHundred,
    Still,
    Stationary,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Args {
    pub n: u32,
    pub turning: Turning,
    /// Flat sprites on a square grid, each turning in the plane, under a panning
    /// orthographic camera, instead of boxes.
    pub sprites: bool,
}

/// Whether the scene is drawn as sprites.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Flat {
    pub sprites: bool,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Spin {
    pub step: Quat,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Orbit {
    pub radius: f32,
    pub height: f32,
    pub period: f32,
}

components! {
    saved: [Spin, Orbit],
    resources: [Flat],
}

fn at(x: f32, y: f32, z: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, z),
        ..Pose::IDENTITY
    }
}

fn normalize(v: Vec3) -> Vec3 {
    v * (1.0 / v.length())
}

fn normalize_or(v: Vec3, fallback: Vec3) -> Vec3 {
    let r = 1.0 / v.length();
    match r.is_finite() && r > 0.0 {
        true => v * r,
        false => fallback,
    }
}

fn looking_at(mut pose: Pose, target: Vec3, up: Vec3) -> Pose {
    let forward = normalize(target - pose.translation);
    let right = normalize(forward.cross(up));
    pose.rotation = Quat::from_columns(right, right.cross(forward), -forward);
    pose
}

pub struct Drawn;

impl Game for Drawn {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_mesh::list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }

    fn setup(w: &mut World, args: &Args) {
        if args.sprites {
            return flat(w, args);
        }
        w.insert_resource(Flat {
            sprites: false,
            height: 0.0,
        });
        let side = (0u32..)
            .find(|s| u64::from(*s).pow(3) >= u64::from(args.n))
            .expect("a side holds n");
        let half = side.saturating_sub(1) as f32 * 0.5;
        for i in 0..args.n {
            let f = |k: f64| ((i as f64 * k).fract() - 0.5) as f32;
            let axis = normalize_or(Vec3::new(f(0.3719), f(0.7331), f(0.1913)), Vec3::Y);
            let rate = 0.5 + (i % 7) as f32 * 0.25;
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

    fn tick(w: &mut World, _: &Input, args: &Args) {
        match args.turning {
            Turning::All => {
                w.query::<(&Spin, &mut Transform)>()
                    .for_each_run(|_, (spins, poses)| {
                        for (spin, t) in spins.iter().zip(poses) {
                            t.0.rotation = (spin.step * t.0.rotation).normalize();
                        }
                    });
            }
            Turning::OneInHundred => {
                let mut spins = w.query::<(&Spin, &mut Transform)>();
                for (_, (spin, mut t)) in spins.iter().take(args.n as usize / 100) {
                    t.0.rotation = (spin.step * t.0.rotation).normalize();
                }
            }
            Turning::Still => {}
            Turning::Stationary => return,
        }
        let seconds = (w.tick().0 + 1) as f32 / 60.0;
        if args.sprites {
            return w
                .query::<(&Orbit, &mut Transform)>()
                .for_each(|(orbit, mut t)| {
                    let angle = seconds * std::f32::consts::TAU / orbit.period;
                    t.0.translation =
                        Vec3::new(cos(angle) * orbit.radius, sin(angle) * orbit.radius, 0.0);
                });
        }
        w.query::<(&Orbit, &mut Transform)>()
            .for_each(|(orbit, mut t)| {
                let angle = seconds * std::f32::consts::TAU / orbit.period;
                let (x, z) = (cos(angle) * orbit.radius, sin(angle) * orbit.radius);
                *t = Transform(looking_at(at(x, orbit.height, z), Vec3::ZERO, Vec3::Y));
            });
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        if w.resource::<Flat>().sprites {
            return p.each::<Spin>(w, |entity, _, out| {
                out.look(Sprite::cell(0, Vec2::splat(0.8)).tint(hue(entity.index)));
            });
        }
        p.each::<Spin>(w, |entity, _, out| {
            out.look(Mesh {
                model: ModelId(0),
                tint: hue(entity.index),
            });
        });
    }

    fn view(w: &Read, v: &mut ViewTick) {
        let flat = *w.resource::<Flat>();
        if flat.sprites {
            let lens = Lens::orthographic(flat.height);
            return w
                .query::<(&Orbit, &Transform)>()
                .for_each(|(_, t)| v.camera(Camera::new(t.0, lens)));
        }
        let lens = Lens::perspective(core::f32::consts::FRAC_PI_3, 0.1);
        w.query::<(&Orbit, &Transform)>()
            .for_each(|(_, t)| v.camera(Camera::new(t.0, lens)));
    }
}

/// A hue at `i · 0.61803`, saturated.
pub fn hue(i: u32) -> [u8; 4] {
    let x = (i as f64 * 0.61803).fract() as f32 * 6.0;
    let f = x - x as u32 as f32;
    let [r, g, b] = match x as u32 % 6 {
        0 => [1.0, f, 0.0],
        1 => [1.0 - f, 1.0, 0.0],
        2 => [0.0, 1.0, f],
        3 => [0.0, 1.0 - f, 1.0],
        4 => [f, 0.0, 1.0],
        _ => [1.0, 0.0, 1.0 - f],
    };
    let [r, g, b] = [r, g, b].map(|c: f32| (c * 255.0 + 0.5) as u8);
    [r, g, b, 255]
}

/// One unit box, six faces of four white vertices, one part.
pub fn cube(side: f32) -> Meshes {
    let (x, y, z) = (Vec3::X, Vec3::Y, Vec3::Z);
    let faces = [
        (x, y, z),
        (-x, z, y),
        (y, z, x),
        (-y, x, z),
        (z, x, y),
        (-z, y, x),
    ];
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for (n, u, v) in faces {
        let base = vertices.len() as u32;
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            vertices.push(Vertex {
                position: (n + u * a + v * b) * (side * 0.5),
                colour: [255; 4],
            });
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|k| base + k));
    }
    let mut meshes = Meshes::new();
    meshes.model(Model {
        vertices,
        indices,
        parts: vec![Part {
            indices: 0..36,
            pose: Pose::IDENTITY,
            tint: [255; 4],
        }],
    });
    meshes
}

/// The sprites: `ceil(sqrt n)` a side, one unit apart, centred, each turning
/// about the view's axis at the cubes' rates; the camera pans a circle of one
/// unit in twenty seconds, its view one unit taller than the grid and a margin.
fn flat(w: &mut World, args: &Args) {
    let side = (0u32..)
        .find(|s| u64::from(*s).pow(2) >= u64::from(args.n))
        .expect("a side holds n");
    let half = side.saturating_sub(1) as f32 * 0.5;
    for i in 0..args.n {
        let rate = 0.5 + (i % 7) as f32 * 0.25;
        let position = at((i % side) as f32 - half, (i / side) as f32 - half, 0.0);
        let step = Quat::from_axis_angle(Vec3::Z, rate / 60.0);
        w.spawn((Transform(position), Spin { step }));
    }
    let orbit = Orbit {
        radius: 1.0,
        height: 0.0,
        period: 20.0,
    };
    w.spawn((Transform(at(1.0, 0.0, 0.0)), orbit));
    w.insert_resource(Flat {
        sprites: true,
        height: side as f32 + 2.0,
    });
}

/// FNV-1a over every turning entity's translation and rotation bits, in entity
/// order: a deterministic scene reading.
pub fn poses(sim: &exact_game_core::Sim) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    sim.world()
        .query::<(&Spin, &Transform)>()
        .for_each(|(_, t)| {
            let (p, r) = (t.0.translation, t.0.rotation);
            for f in [p.x, p.y, p.z, r.x, r.y, r.z, r.w] {
                for b in f.to_bits().to_le_bytes() {
                    h ^= u64::from(b);
                    h = h.wrapping_mul(0x0100_0000_01b3);
                }
            }
        });
    h
}

impl WebGame for Drawn {
    fn inspect(sim: &exact_game_core::Sim) -> String {
        let h = poses(sim);
        let mut camera = Vec::new();
        sim.world()
            .query::<(&Orbit, &Transform)>()
            .for_each(|(_, t)| {
                camera.extend(exact_game_core::data::encode(&t.0));
            });
        format!(
            "{{\"poses_hi\":{},\"poses_lo\":{},\"camera\":{camera:?}}}",
            h >> 32,
            h & 0xffff_ffff
        )
    }
    fn producers(r: &mut Renderer) {
        r.add(cube(1.0));
        r.add(Sprites::new(Atlas::flat(16, 1, &[[255; 4]])));
    }
    fn identity() -> Identity {
        Identity {
            logic: 0x6375_6265_7301,
            content: 0,
        }
    }
}

exact_game_web::export!(Drawn);

#[cfg(all(test, debug_assertions))]
mod dense;

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_core::Sim;

    #[test]
    fn stationary_camera_and_poses_do_not_change_over_120_ticks() {
        for sprites in [false, true] {
            let mut sim = Sim::new::<Drawn>(
                Args {
                    n: 8,
                    turning: Turning::Stationary,
                    sprites,
                },
                7,
                Drawn::identity(),
            )
            .unwrap();
            let camera = |sim: &Sim| {
                let mut found = Vec::new();
                sim.world()
                    .query::<(&Orbit, &Transform)>()
                    .for_each(|(_, t)| found.push(t.0));
                found
            };
            let before = camera(&sim);
            let bodies = poses(&sim);
            sim.step(120);
            assert_eq!(camera(&sim), before);
            assert_eq!(poses(&sim), bodies);
        }
    }

    #[test]
    #[cfg(debug_assertions)]
    fn seeded_orbiting_camera_changes_the_stationary_reading() {
        let mut sim = Sim::new::<Drawn>(
            Args {
                n: 8,
                turning: Turning::Still,
                sprites: false,
            },
            7,
            Drawn::identity(),
        )
        .unwrap();
        let before = Drawn::inspect(&sim);
        sim.step(120);
        assert_ne!(Drawn::inspect(&sim), before);
    }
}
