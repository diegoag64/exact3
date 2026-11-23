//! A small deterministic game and 600-tick camera script shared by the acceptance
//! tests and the cross-architecture digest binaries (`examples/camera_digest*.rs`).
#![allow(dead_code)]

use exact_game_camera::*;
use exact_game_core::data::Hasher;
use exact_game_core::math::{cos, sin, Pose, Vec2, Vec3};
use exact_game_core::*;

/// Player aim angles in radians, owned by the simulation (LLP 1183.000 F3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Aim {
    pub yaw: f32,
    pub pitch: f32,
}

/// Camera trauma raised and decayed by the simulation; rigs read and never write it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Trauma(pub f32);

/// Marks an entity to be framed by [`Frame`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Focus;

/// Marks the primary hero entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Hero;

/// World-owned camera mode read by [`Director`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Mode(pub u8);

/// Obstruction fraction reported by our test [`Clearance`] (1.0 = clear).
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Wall {
    pub fraction: f32,
}

impl Default for Wall {
    fn default() -> Self {
        Self { fraction: 1.0 }
    }
}

components! {
    saved: [Aim, Trauma, Focus, Hero, Mode],
    resources: [Wall],
}

/// Arguments for [`Stage`]: scripted motion mode (false = manual via `Sim::edit`,
/// true = autonomous 600-tick tour driving motion, aim, trauma, mode, wall and targets).
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct StageArgs {
    pub scripted: bool,
}

/// Small hostless game used by the camera acceptance tests.
pub struct Stage;

impl Game for Stage {
    type Args = StageArgs;

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(w: &mut World, args: &StageArgs) {
        w.insert_resource(Wall::default());
        w.spawn((
            Hero,
            Focus,
            Transform(Pose::IDENTITY),
            Aim::default(),
            Trauma(0.0),
            Mode(0),
        ));
        if args.scripted {
            for i in 0..4u32 {
                let angle = i as f32 * 1.57;
                let pos = Vec3::new(cos(angle) * 6.0, sin(angle) * 4.0, (i as f32) - 1.5);
                w.spawn((
                    Focus,
                    Transform(Pose {
                        translation: pos,
                        ..Pose::IDENTITY
                    }),
                ));
            }
        }
    }

    fn tick(w: &mut World, _input: &Input, args: &StageArgs) {
        if !args.scripted {
            return;
        }
        let t = w.tick().0;
        let phase = t as f32 * 0.05;
        let hero_pos = if t < 30 {
            Vec3::new(sin(t as f32 * 0.2) * 1.2, cos(t as f32 * 0.2) * 0.8, 0.0)
        } else {
            Vec3::new(
                sin(phase) * 18.0 + cos(phase * 0.3) * 5.0,
                cos(phase * 0.7) * 9.0,
                sin(phase * 0.4) * 6.0,
            )
        };
        let aim = Aim {
            yaw: sin(phase * 0.6) * 2.5,
            pitch: cos(phase * 0.8) * 1.4,
        };
        let trauma = match t % 120 {
            10..=30 => (30 - (t % 120)) as f32 / 20.0,
            70..=85 => 0.8,
            _ => 0.0,
        };
        let mode = Mode(((t / 150) % 2) as u8);
        let mut hero_entity = None;
        for (e, _) in w.query::<&Hero>().iter() {
            hero_entity = Some(e);
        }
        if let Some(e) = hero_entity {
            w.require_mut::<Transform>(e).0.translation = hero_pos;
            *w.require_mut::<Aim>(e) = aim;
            *w.require_mut::<Trauma>(e) = Trauma(trauma);
            *w.require_mut::<Mode>(e) = mode;
        }
        let wall_frac = if (150..210).contains(&t) || (420..460).contains(&t) {
            0.4
        } else {
            1.0
        };
        w.resource_mut::<Wall>().fraction = wall_frac;

        let others: Vec<Entity> = w
            .query::<&Focus>()
            .iter()
            .filter(|(e, _)| Some(*e) != hero_entity)
            .map(|(e, _)| e)
            .collect();
        for (i, e) in others.into_iter().enumerate() {
            let k = (i + 1) as f32;
            let p = Vec3::new(
                cos(phase * 0.5 * k + k) * (8.0 + k * 2.0),
                sin(phase * 0.4 * k) * (5.0 + k),
                sin(phase * 0.3 + k) * 4.0,
            );
            w.require_mut::<Transform>(e).0.translation = p;
        }
    }
}

pub fn hero_of(w: &Read) -> Entity {
    w.query::<&Hero>()
        .iter()
        .next()
        .expect("stage spawns one hero")
        .0
}

pub fn mode_of(w: &Read) -> usize {
    w.query::<&Mode>()
        .iter()
        .next()
        .map_or(0, |(_, m)| m.0 as usize)
}

pub fn hash_shot(h: &mut Hasher, shot: &Shot) {
    let put_f32 = |h: &mut Hasher, v: f32| {
        let bits = if v.is_nan() { 0x7fc0_0000 } else { v.to_bits() };
        h.raw(&bits.to_le_bytes());
    };
    let p = shot.camera.pose;
    for v in [
        p.translation.x,
        p.translation.y,
        p.translation.z,
        p.rotation.x,
        p.rotation.y,
        p.rotation.z,
        p.rotation.w,
        p.scale.x,
        p.scale.y,
        p.scale.z,
    ] {
        put_f32(h, v);
    }
    match shot.camera.lens {
        Lens::Orthographic { height, .. } => {
            h.raw(&[0]);
            put_f32(h, height);
        }
        Lens::Perspective { fov_y, near, .. } => {
            h.raw(&[1]);
            put_f32(h, fov_y);
            put_f32(h, near);
        }
        _ => h.raw(&[255]),
    }
    put_f32(h, shot.camera.lens.shift().x);
    put_f32(h, shot.camera.lens.shift().y);
    h.raw(&[shot.cut as u8, shot.moving as u8]);
}

#[cfg(debug_assertions)]
pub fn digest_600_seeded(fault: Option<CameraFault>) -> u64 {
    run_digest_600(fault)
}

pub fn digest_600() -> u64 {
    #[cfg(debug_assertions)]
    {
        run_digest_600(None)
    }
    #[cfg(not(debug_assertions))]
    {
        run_digest_600()
    }
}

#[cfg(debug_assertions)]
fn run_digest_600(fault: Option<CameraFault>) -> u64 {
    run_digest_600_inner(fault)
}

#[cfg(not(debug_assertions))]
fn run_digest_600() -> u64 {
    run_digest_600_inner(())
}

fn run_digest_600_inner(
    #[cfg(debug_assertions)] fault: Option<CameraFault>,
    #[cfg(not(debug_assertions))] _fault: (),
) -> u64 {
    let mut sim = Sim::new::<Stage>(StageArgs { scripted: true }, 7, Identity::default())
        .expect("valid stage");
    let hero = hero_of(&sim.world());

    let mut follow_2d = Follow::new(hero, Lens::orthographic(20.0))
        .offset(Vec3::new(0.0, 0.0, 10.0))
        .dead_zone(Vec2::new(0.25, 0.25))
        .half_life(5.0)
        .look_ahead(6.0, 4.0)
        .bounds(Bounds::new(Vec2::new(-25.0, -15.0), Vec2::new(25.0, 15.0)));
    let follow_3d = Follow::new(hero, Lens::perspective(1.0, 0.1))
        .look_from(Vec3::new(0.0, 8.0, 14.0), Vec3::Y)
        .dead_zone(Vec2::new(0.15, 0.15))
        .half_life(6.0)
        .look_ahead(4.0, 3.0);
    let mut orbit = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .pivot_offset(Vec3::new(0.0, 1.5, 0.0))
        .distance(12.0)
        .aim_half_life(5.0)
        .pitch_limits(-1.0, 0.7)
        .clearance(|w: &Read, _from: Vec3, _to: Vec3| w.resource::<Wall>().fraction)
        .distance_half_lives(1.0, 10.0);
    let mut frame_ortho = Frame::new::<Focus>(Lens::orthographic(20.0))
        .margin(0.08)
        .limits(4.0, 200.0)
        .half_life(4.0);
    let mut frame_persp = Frame::new::<Focus>(Lens::perspective(1.0, 0.1))
        .rotation(look_rotation(Vec3::new(0.15, -0.45, -1.0), Vec3::Y))
        .margin(0.08)
        .limits(4.0, 200.0)
        .half_life(4.0);
    let mut shake_follow = Shake::new::<Trauma>(follow_3d, hero, |t| t.0, 0x5eed_cafe)
        .max_translation(Vec3::new(0.4, 0.3, 0.1))
        .max_rotation(Vec3::new(0.02, 0.02, 0.04));

    let blend_from = Follow::new(hero, Lens::perspective(1.0, 0.1))
        .look_from(Vec3::new(0.0, 6.0, 12.0), Vec3::Y)
        .half_life(4.0);
    let mut blend = Blend::of(blend_from);

    let dir_a = Follow::new(hero, Lens::perspective(1.0, 0.1))
        .look_from(Vec3::new(0.0, 5.0, 12.0), Vec3::Y)
        .half_life(4.0);
    let dir_b = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .distance(10.0)
        .aim_half_life(5.0);
    let mut director =
        Director::new(vec![Box::new(dir_a), Box::new(dir_b)], mode_of).blend(20, Curve::EaseInOut);

    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        follow_2d = follow_2d.seeded(f);
        orbit = orbit.seeded(f);
        frame_ortho = frame_ortho.seeded(f);
        frame_persp = frame_persp.seeded(f);
        shake_follow = shake_follow.seeded(f);
        blend = blend.seeded(f);
        director = director.seeded(f);
    }

    let mut hasher = Hasher::new();
    for t in 0..600u64 {
        sim.step(1);
        let size = if t < 300 {
            Size {
                width: 800.0,
                height: 600.0,
            }
        } else {
            Size {
                width: 1024.0,
                height: 576.0,
            }
        };
        let insets = Insets {
            top: 40.0,
            right: 24.0,
            bottom: 64.0,
            left: 96.0,
        };
        let at = RigTick::new(
            Tick(t),
            size,
            safe_rect(size, insets),
            Settings {
                reduced_motion: (250..310).contains(&t),
                increased_contrast: false,
                dark: false,
                #[cfg(debug_assertions)]
                prove_present: false,
                #[cfg(debug_assertions)]
                prove_scratch: false,
            },
        );
        if t == 180 {
            let next = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
                .distance(10.0)
                .aim_half_life(4.0);
            blend.blend_to(next, 30, Curve::EaseInOut);
        }
        if t == 360 {
            let next = Frame::new::<Focus>(Lens::perspective(1.0, 0.1))
                .margin(0.1)
                .limits(4.0, 200.0)
                .half_life(3.0);
            blend.cut_to(next);
        }
        let w = sim.world();
        hash_shot(&mut hasher, &follow_2d.step(&w, &at));
        hash_shot(&mut hasher, &orbit.step(&w, &at));
        hash_shot(&mut hasher, &frame_ortho.step(&w, &at));
        hash_shot(&mut hasher, &frame_persp.step(&w, &at));
        hash_shot(&mut hasher, &shake_follow.step(&w, &at));
        hash_shot(&mut hasher, &blend.step(&w, &at));
        hash_shot(&mut hasher, &director.step(&w, &at));
    }
    hasher.finish()
}
