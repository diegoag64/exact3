//! Check-only wasm probe game that exercises capability refusals through the web host.
use exact_game_2d::Sprites;
use exact_game_camera::{Bounds, Follow, Orbit, Rig, RigTick};
use exact_game_clips::{self as clips, ClipId, Library};
use exact_game_collide::{self as collide, Collider, Shape};
use exact_game_core::math::{Pose, Quat, Vec2, Vec3};
use exact_game_core::*;
use exact_game_input::{Bindings, ConnectionId, Device, Hub, RawEvent};
use exact_game_physics_kinematic::{self as kinematic, touching, Character};
use exact_game_spatial::Grid;
use exact_game_steer::{blend_priority, seek, Limits as SteerLimits, Steer};
use exact_game_web::{Renderer, WebGame};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Seeded {
    #[default]
    None,
    LanternNeverBurns,
    KeeperCannotRelight,
    MothIgnoresBell,
    SaveDiverges,
    ReplayDiverges,
    ChanceOutsideWorld,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Args {
    pub paused: bool,
    pub moths: u16,
    pub field_scale: u16,
    pub seeded: Seeded,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct ProbeState {
    mode: u16,
    target: Option<Entity>,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Tag(f32);

components! {
    saved: [Tag],
    resources: [ProbeState],
}

struct ProbeGrid;
impl Grid for ProbeGrid {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 64;
}

struct ProbeLimits;
impl kinematic::Limits for ProbeLimits {
    const PAIRS: usize = 8;
}

pub struct Probe;

impl Game for Probe {
    type Args = Args;

    fn registration() -> Registration {
        let r = Registration::new()
            .list(exact_game_2d::list())
            .list(list())
            .list(clips::list());
        kinematic::register::<ProbeLimits>(collide::register::<ProbeGrid>(r))
    }

    fn setup(w: &mut World, _: &Args) {
        touching::begin(w);
        let target = w.spawn(Transform(Pose::IDENTITY));
        w.propagate();
        w.insert_resource(ProbeState {
            mode: 0,
            target: Some(target),
        });
    }

    fn tick(w: &mut World, _: &Input, args: &Args) {
        w.resource_mut::<ProbeState>().mode = args.field_scale;
        match args.field_scale {
            100 => {
                w.spawn((
                    Transform(Pose::IDENTITY),
                    Collider::new(Shape::Sphere { radius: -1.0 }),
                ));
                w.propagate();
                collide::refresh(w);
            }
            101 => {
                let e = w.spawn((
                    Transform(Pose::IDENTITY),
                    Character::new(1.0, 2.0).in_plane(Vec3::ZERO),
                ));
                kinematic::walk(w, e, Vec3::ZERO);
            }
            102 => {
                let _ = SteerLimits::new(1.0, 1.0, 0);
            }
            103 => {
                let lim = SteerLimits::new(f32::MAX, 1.0, 60);
                let _ = blend_priority(
                    Pose::IDENTITY,
                    &[Steer::new(
                        Vec3::new(f32::MAX, f32::MAX, 0.0),
                        Quat::IDENTITY,
                    )],
                    0.0,
                    lim,
                );
            }
            104 => {
                let e = Entity {
                    index: 3,
                    generation: 1,
                };
                let _ =
                    Orbit::new::<Tag>(e, Lens::orthographic(1.0), |_| (0.0, 0.0)).distance(-2.5);
            }
            106 => {
                let lib = Library::new(vec![], vec![]).unwrap();
                let _ = lib.clip(ClipId(42));
            }
            107 => {
                let mut hub = Hub::new(Bindings::new());
                let id = ConnectionId(1);
                hub.join(id, Device::keyboard("k"), Some(Player(0)), Tick(5))
                    .unwrap();
                let _ = hub.raw(
                    id,
                    RawEvent::Key {
                        code: "Space".into(),
                        down: true,
                    },
                    Tick(2),
                );
            }
            108 => {
                // Exact 1.00000762939453125 (1 + 2^-17).
                let _ = exact_game_core::data::refusal::clamp_f64(
                    0.0,
                    f64::from_bits(0x3ff0_0008_0000_0000),
                    0.0,
                );
            }
            109 => {
                let pose = Pose {
                    rotation: Quat {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                        w: f32::from_bits(0x0f80_0000),
                    },
                    ..Pose::IDENTITY
                };
                let _ = seek(pose, Vec3::ZERO, 0.0, SteerLimits::new(1.0, 1.0, 60));
            }
            _ => {}
        }
    }

    fn present(_: &Read, _: &mut Present, _: &Settings) {}

    fn view(w: &Read, v: &mut ViewTick) {
        let state = w.resource::<ProbeState>();
        if state.mode == 105 {
            let target = state.target.unwrap();
            let mut rig = Follow::new(target, Lens::orthographic(1.0)).bounds(Bounds {
                min: Vec2::new(f32::NAN, 0.0),
                max: Vec2::new(1.0, 1.0),
            });
            let size = Size {
                width: 100.0,
                height: 100.0,
            };
            let safe = Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            };
            let _ = rig.step(w, &RigTick::new(Tick(1), size, safe, Settings::default()));
        }
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

impl WebGame for Probe {
    fn producers(r: &mut Renderer) {
        r.add(Sprites::without_atlas().shapes());
    }
    fn identity() -> Identity {
        Identity {
            logic: 0x7072_6f62_6501,
            content: 0,
        }
    }
}

exact_game_web::export!(Probe);
