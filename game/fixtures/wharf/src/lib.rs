//! Wharf: a planar game on the rigid-body physics. A crane carries one crate at a
//! time along its rail; the player drops each onto a narrow pier. The stack wins
//! when it reaches the line and every crate in it has come to rest and sleeps; a
//! crate in the water loses, and so does the last crate dropped short of the line.
#![forbid(unsafe_code)]

mod view;

use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_physics_2d::{self as physics, BodyDef, BodyShape, Motion, Query, QueryFilter};
use exact_game_web::{Renderer, WebGame};

pub use view::{producers, PICTURE};

/// How many crates a run has.
pub const CRATES: u8 = 8;
/// The height of the line a resting stack must reach.
pub const GOAL_Y: f32 = 2.6;
/// The pier's half width: crates dropped beyond it fall into the water.
pub const PIER_HALF: f32 = 2.0;
/// Where the crane carries its crate, and how far its rail runs each way.
pub const HOLD_Y: f32 = 5.2;
pub const RAIL: f32 = 4.4;
/// The crane's speed along its rail, in metres a tick.
pub const SPEED: f32 = 0.05;
/// Ticks between a drop and the next crate on the hook.
pub const COOLDOWN: u16 = 30;
/// The top of the water: a crate below it has gone off the pier.
pub const WATER_Y: f32 = -0.8;
/// The collision layer of the pier and the seabed, and that of crates.
pub const GROUND: u32 = 1;
pub const CARGO: u32 = 2;

/// A crate's half extents, by its place in the run: wide and narrow ones alternate.
pub fn crate_half(index: u8) -> Vec2 {
    if index.is_multiple_of(2) {
        Vec2::new(0.5, 0.3)
    } else {
        Vec2::new(0.35, 0.3)
    }
}

/// A retained mutation that an acceptance check must refuse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Seeded {
    #[default]
    None,
    /// The line wins while the stack still moves.
    WinsAwake,
    /// The water's overlap asks for a layer no collider is on, so no crate sinks.
    WaterUnwatched,
    /// The hook waits on the last step's report, which no save or checkpoint carries.
    ReadsStepReport,
    /// Every crate's pose is written back unchanged each tick.
    RewritesResting,
    /// A drop on a tick the crane moves lets the crate go from where it hung before.
    ReleasesBehind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Args {
    pub paused: bool,
    pub seeded: Seeded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub enum Phase {
    Loading,
    Won,
    /// A crate went into the water.
    Sank,
    /// Every crate was dropped and the stack rests short of the line.
    Short,
}

/// A crate's root body: its place in the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct Crate {
    pub index: u8,
}

/// The run: saved, so a checkpoint, a save and a rollback carry it with the bodies.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Wharf {
    pub phase: Phase,
    pub crane_x: f32,
    pub held: Option<Entity>,
    pub dropped: u8,
    pub cooldown: u16,
    /// Ticks the hook waited because a crate filled the space under it.
    pub blocked: u32,
    /// Ticks in which the carried crate pushed a crate in the stack.
    pub bumps: u32,
    /// Whether the line's ray found a crate at the last tick.
    pub reached: bool,
    pub ended_at: Option<Tick>,
}

components! {
    saved: [Crate],
    resources: [Wharf, Args],
}

/// The physics' capacities for one run: a few dozen entities.
pub fn limits() -> physics::Limits {
    physics::Limits {
        max_entity_slots: 128,
        max_bodies: 32,
        max_colliders: 32,
        max_active_pairs: 256,
        max_manifolds: 256,
        max_touching_pairs: 256,
        max_constraint_rows: 4096,
        max_scratch_bytes: 1 << 20,
        max_map_row_slots: 512,
        ..Default::default()
    }
}

pub fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.),
        ..Pose::IDENTITY
    }
}

fn block(half: Vec2) -> physics::Shape {
    physics::Shape::Box {
        half: Vec3::new(half.x, half.y, 0.5),
    }
}

fn shape(half: Vec2, layers: u32) -> BodyShape {
    BodyShape {
        layers,
        touches: GROUND | CARGO,
        ..BodyShape::new(block(half))
    }
}

/// The pier and the seabed under the water, both static.
fn ground(w: &mut World) {
    for (pose, half) in [
        (at(0., -0.25), Vec2::new(PIER_HALF, 0.25)),
        (at(0., -4.25), Vec2::new(12., 0.25)),
    ] {
        let def = BodyDef::new(Motion::Static, pose);
        physics::spawn_body(w, def, &[shape(half, GROUND)]).expect("ground");
    }
}

/// The crate the crane carries: kinematic, driven by its pose, until dropped.
fn hang(w: &mut World, index: u8, x: f32) -> Entity {
    let mut def = BodyDef::new(Motion::Kinematic, at(x, HOLD_Y));
    def.material.friction = 0.7;
    let e = physics::spawn_body(w, def, &[shape(crate_half(index), CARGO)]).expect("crate");
    w.insert(e, Crate { index });
    e
}

/// Whether the space under the hook is clear of crates for the next one.
fn hatch_clear(w: &World, index: u8, x: f32) -> bool {
    let request = Query::OverlapShape {
        shape: block(crate_half(index) + Vec2::new(0.05, 0.05)).into(),
        pose: at(x, HOLD_Y),
    };
    let filter = QueryFilter {
        layers: CARGO,
        include_sensors: false,
        except: None,
    };
    physics::query(w, request, filter, 1)
        .expect("hatch query")
        .is_empty()
}

/// Whether a crate lies across the line: a ray along it, the full rail wide.
pub fn line_reached(w: &World) -> bool {
    let filter = QueryFilter {
        layers: CARGO,
        include_sensors: false,
        except: None,
    };
    let origin = Vec3::new(-RAIL - 1., GOAL_Y, 0.);
    let hit = physics::ray_first(w, origin, Vec3::X, 2. * RAIL + 2., filter).expect("line ray");
    hit.is_some_and(|hit| hit.point.x.abs() <= PIER_HALF + 0.6)
}

/// Whether any crate is in the water: an overlap over the whole bay below the pier.
pub fn crate_sank(w: &World, seeded: Seeded) -> bool {
    let filter = QueryFilter {
        layers: if seeded == Seeded::WaterUnwatched {
            CARGO << 1
        } else {
            CARGO
        },
        include_sensors: false,
        except: None,
    };
    let region = Query::OverlapRegion {
        min: Vec3::new(-12., -4., -1.),
        max: Vec3::new(12., WATER_Y, 1.),
    };
    !physics::query(w, region, filter, 1)
        .expect("water query")
        .is_empty()
}

/// Whether every dropped crate sleeps.
pub fn all_asleep(w: &World, held: Option<Entity>) -> bool {
    let mut asleep = true;
    w.query::<(&Crate, &physics::Velocity2D)>()
        .for_each_entity(|e, (_, v)| {
            asleep &= Some(e) == held || v.flags & physics::FLAG_ASLEEP != 0;
        });
    asleep
}

pub struct WharfGame;

impl Game for WharfGame {
    type Args = Args;

    fn registration() -> Registration {
        physics::register(
            Registration::new()
                .pause("paused")
                .list(list())
                .list(exact_game_2d::list())
                .list(exact_game_render_core::list()),
        )
    }

    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(*args);
        physics::initialize(w, Some(limits()));
        ground(w);
        let held = hang(w, 0, 0.);
        w.insert_resource(Wharf {
            phase: Phase::Loading,
            crane_x: 0.,
            held: Some(held),
            dropped: 0,
            cooldown: 0,
            blocked: 0,
            bumps: 0,
            reached: false,
            ended_at: None,
        });
    }

    fn tick(w: &mut World, input: &Input, args: &Args) {
        let mut run = *w.resource::<Wharf>();
        let player = input.player(Player(0));
        if run.phase == Phase::Loading {
            // A drop takes its tick: the crane stands still while it lets go, so the
            // crate leaves from the pose the trolley shows. The crane moves on the
            // ticks it holds no crate or does not drop one.
            let dropping = run.held.is_some() && player.pressed("drop");
            let moves = !dropping || args.seeded == Seeded::ReleasesBehind;
            let way = f32::from(i8::from(player.held("right")) - i8::from(player.held("left")));
            // `f32::clamp`'s bound check would link float formatting into the page.
            #[allow(clippy::manual_clamp)]
            let x = (run.crane_x + way * SPEED).max(-RAIL).min(RAIL);
            if moves {
                if let Some(held) = run.held.filter(|_| x != run.crane_x) {
                    let pose = physics::KinematicMotion::Pose(at(x, HOLD_Y));
                    physics::move_kinematic(w, held, pose).expect("crane");
                }
                run.crane_x = x;
            }
            if let Some(held) = run.held.filter(|_| dropping) {
                physics::set_motion(w, held, Motion::Dynamic).expect("drop");
                run.held = None;
                run.dropped += 1;
                run.cooldown = COOLDOWN;
            }
        }
        if args.seeded == Seeded::RewritesResting {
            let mut poses = Vec::new();
            w.query::<(&Crate, &Transform)>()
                .for_each_entity(|e, (_, pose)| poses.push((e, *pose)));
            for (e, pose) in poses {
                w.insert(e, pose);
            }
        }
        let watched: Vec<Entity> = run.held.into_iter().collect();
        let (_, pushes) = physics::step_with_pushes(w, &watched).expect("physics step");
        run.bumps += u32::from(!pushes.is_empty());
        if args.seeded == Seeded::ReadsStepReport {
            let report = w.capability::<physics::Physics2D>().last_report();
            run.blocked += u32::from(report.indices != physics::Indices::Kept);
        }
        run.cooldown = run.cooldown.saturating_sub(1);
        if run.phase == Phase::Loading && run.held.is_none() && run.dropped < CRATES {
            if run.cooldown > 0 {
            } else if hatch_clear(w, run.dropped, run.crane_x) {
                run.held = Some(hang(w, run.dropped, run.crane_x));
            } else {
                run.blocked += 1;
            }
        }
        run.reached = line_reached(w);
        if run.phase == Phase::Loading {
            let rest = all_asleep(w, run.held) || args.seeded == Seeded::WinsAwake;
            run.phase = if crate_sank(w, args.seeded) {
                Phase::Sank
            } else if run.reached && rest {
                Phase::Won
            } else if run.dropped == CRATES && rest {
                Phase::Short
            } else {
                Phase::Loading
            };
            if run.phase != Phase::Loading {
                run.ended_at = Some(w.tick());
                w.emit("wharf.ended", run.phase);
            }
        }
        if *w.resource::<Wharf>() != run {
            *w.resource_mut::<Wharf>() = run;
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        view::present(w, p);
    }

    fn view(_: &Read, view: &mut ViewTick) {
        let pose = at(0., 0.9);
        view.camera(Camera::new(pose, Lens::orthographic(11.0)));
    }
}

/// The game's identity, which its saves carry and its page and tests give.
pub const IDENTITY: Identity = Identity {
    logic: 0x7768_6172_6601,
    content: 0,
};

impl WebGame for WharfGame {
    fn identity() -> Identity {
        IDENTITY
    }
    fn producers(renderer: &mut Renderer) {
        view::producers(renderer);
    }
    fn inspect(sim: &Sim) -> String {
        let run = *sim.world().resource::<Wharf>();
        // The phase's wire name: written out, so the module keeps no `Debug` name.
        let phase = match run.phase {
            Phase::Loading => "loading",
            Phase::Won => "won",
            Phase::Sank => "sank",
            Phase::Short => "short",
        };
        format!(
            "{{\"phase\":\"{phase}\",\"dropped\":{},\"reached\":{}}}",
            run.dropped, run.reached
        )
    }
}

#[cfg(target_arch = "wasm32")]
exact_game_web::export!(WharfGame);
