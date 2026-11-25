use crate::level::{
    tower_layer, SPAWN_POS, SUMMIT_BELL_POS, TIER_PERCHES, TOWER_HEIGHT, TOWER_WIDTH,
};
use exact_game_audio::{
    self as audio, Audio, Envelope, Gain, Noise, Oscillator, Pitch, SoundId, Source, Wave,
};
use exact_game_clips::{self as clips, Clip, Key, Kind, Library, Mode, Playing};
use exact_game_collide::{self as collide, Collider, Shape as ColliderShape};
use exact_game_core::math::{sqrt, Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_input::{AxisConfig, Bindings};
use exact_game_physics_kinematic::{self as kinematic, touching, Character};
use exact_game_spatial::Grid;
use exact_game_tiles::{self as tiles, Obstacles};

pub const LAYER_WORLD: u32 = 1 << 0;
pub const LAYER_CLIMBER: u32 = 1 << 1;
pub const LAYER_BELL: u32 = 1 << 2;
pub const LAYER_UPDRAFT: u32 = 1 << 3;
pub const LAYER_CINDER: u32 = 1 << 4;
pub const LAYER_SPARK: u32 = 1 << 5;

pub const BELL_CHIME: CueKind = CueKind::named("belfry.bell.chime");
pub const BELL_ECHO: CueKind = CueKind::named("belfry.bell.echo");
pub const SPARK_CAST: CueKind = CueKind::named("belfry.spark.cast");
pub const CINDER_SNUFF: CueKind = CueKind::named("belfry.cinder.snuff");
pub const UPDRAFT_LIFT: CueKind = CueKind::named("belfry.updraft.lift");
pub const CLIMBER_HURT: CueKind = CueKind::named("belfry.climber.hurt");
pub const SOOT_CAUGHT: CueKind = CueKind::named("belfry.soot.caught");
pub const SUMMIT_RUNG: CueKind = CueKind::named("belfry.summit.rung");

pub const SOUND_BELL: SoundId = SoundId::named("belfry.bell");
pub const SOUND_ECHO: SoundId = SoundId::named("belfry.echo");
pub const SOUND_JUMP: SoundId = SoundId::named("belfry.jump");
pub const SOUND_SPARK: SoundId = SoundId::named("belfry.spark");
pub const SOUND_SNUFF: SoundId = SoundId::named("belfry.snuff");
pub const SOUND_UPDRAFT: SoundId = SoundId::named("belfry.updraft");
pub const SOUND_HURT: SoundId = SoundId::named("belfry.hurt");
pub const SOUND_WIN: SoundId = SoundId::named("belfry.win");
pub const SOUND_FAIL: SoundId = SoundId::named("belfry.fail");
pub const SOUND_WIND: SoundId = SoundId::named("belfry.wind");

pub const TOPIC_BELL: &str = "belfry.bell";
pub const TOPIC_OUTCOME: &str = "belfry.outcome";

const MAX_HP: u8 = 3;
const LOWER_BELLS: u8 = 3;
const GRAVITY: f32 = 26.5;
const RUN_SPEED: f32 = 6.8;
const RUN_ACCEL: f32 = 52.0;
const AIR_ACCEL: f32 = 34.0;
const JUMP_SPEED: f32 = 13.8;
const UPDRAFT_SPEED: f32 = 18.6;
const SPARK_SPEED: f32 = 17.5;
const SPARK_COOLDOWN: u16 = 16;
const SPARK_LIFE: u16 = 48;
const INVULN_TICKS: u16 = 45;
const COYOTE_TICKS: u8 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct BelfryArgs {
    pub paused: bool,
    pub soot_speed: f32,
    pub cinder_interval: u16,
}

impl Default for BelfryArgs {
    fn default() -> Self {
        Self {
            paused: false,
            soot_speed: 0.85,
            cinder_interval: 80,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub enum PhaseState {
    Climbing,
    Won,
    LostSoot,
    LostCinders,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Climber {
    pub velocity: Vec2,
    pub facing: i8,
    pub grounded: bool,
    pub coyote: u8,
    pub hp: u8,
    pub invuln: u16,
    pub spark_cooldown: u16,
    pub aim: Vec2,
    pub trauma: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct Bell {
    pub tier: u8,
    pub summit: bool,
    pub rung: bool,
    pub rung_at: Tick,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Updraft {
    pub tier: u8,
    pub cooldown: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Cinder {
    pub velocity: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Spark {
    pub velocity: Vec2,
    pub ttl: u16,
}

/// Marker on the single entity representing the tower's static tile obstacles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct TowerAnchor;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct RunState {
    pub phase: PhaseState,
    pub run_index: u32,
    pub run_ticks: u64,
    pub bells_rung: u8,
    pub cinders_snuffed: u32,
    pub soot_y: f32,
    pub cinder_wave: u32,
    pub next_cinder_tick: u64,
    pub danger_band: u8,
    pub band_changed_at: Tick,
    pub reset_at: Tick,
    pub layout_bits: u8,
    pub climber_y: f32,
    pub hp: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct BellEvent {
    pub tier: u8,
    pub summit: bool,
    pub rung_count: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct OutcomeEvent {
    pub run_index: u32,
    pub won: bool,
    pub ticks: u64,
}

components! {
    saved: [Climber, Bell, Updraft, Cinder, Spark, TowerAnchor],
    resources: [RunState],
    cues: [BELL_CHIME, BELL_ECHO, SPARK_CAST, CINDER_SNUFF, UPDRAFT_LIFT, CLIMBER_HURT, SOOT_CAUGHT, SUMMIT_RUNG],
}

pub struct BelfryGrid;
impl Grid for BelfryGrid {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 32;
}

pub struct BelfryLimits;
impl kinematic::Limits for BelfryLimits {
    const PAIRS: usize = 64;
}

pub fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    }
}

pub fn bindings() -> Bindings {
    let mut b = Bindings::new();
    let axis = AxisConfig::new(0.0, 1.0).expect("valid axis config");
    b.bind_composite(Player(0), "move", ["KeyA", "KeyD", "KeyS", "KeyW"], axis)
        .expect("move keys");
    b.bind_action(Player(0), "left", "ArrowLeft").expect("left");
    b.bind_action(Player(0), "right", "ArrowRight")
        .expect("right");
    b.bind_action(Player(0), "gust", "Space").expect("space");
    b.bind_action(Player(0), "gust", "ArrowUp").expect("up");
    b.bind_action(Player(0), "strike", "MouseLeft")
        .expect("mouse");
    b.bind_action(Player(0), "restart", "KeyR")
        .expect("restart");
    b.validate().expect("valid belfry bindings");
    b
}

pub fn animation_library() -> Library {
    let bell_sway = Clip::build("bell_sway", 36)
        .channel(
            "tilt",
            Kind::Number,
            vec![
                Key::linear(0, 0.0f32),
                Key::linear(6, 0.45f32),
                Key::linear(14, -0.32f32),
                Key::linear(22, 0.18f32),
                Key::linear(30, -0.07f32),
                Key::linear(36, 0.0f32),
            ],
        )
        .channel(
            "ring",
            Kind::Number,
            vec![
                Key::linear(0, 0.35f32),
                Key::linear(18, 1.85f32),
                Key::linear(36, 2.75f32),
            ],
        )
        .marker(18, "echo")
        .finish()
        .expect("bell_sway clip");

    let climber_leap = Clip::build("climber_leap", 14)
        .channel(
            "squash",
            Kind::Vec2,
            vec![
                Key::linear(0, Vec2::new(0.80, 1.26)),
                Key::linear(5, Vec2::new(1.06, 0.94)),
                Key::linear(14, Vec2::new(1.0, 1.0)),
            ],
        )
        .marker(5, "apex")
        .finish()
        .expect("climber_leap clip");

    Library::new(vec![bell_sway, climber_leap], vec![]).expect("valid belfry clip library")
}

pub fn sounds() -> Audio {
    Audio::new()
        .bus("effects")
        .bus("ambience")
        .sound(
            "belfry.bell",
            Source::Oscillator(Oscillator {
                wave: Wave::Triangle,
                hz: 587.33,
                seconds: 0.55,
                envelope: Envelope {
                    attack: 0.005,
                    decay: 0.25,
                    sustain: 0.22,
                    release: 0.25,
                },
            }),
        )
        .sound(
            "belfry.echo",
            Source::Oscillator(Oscillator {
                wave: Wave::Sine,
                hz: 880.0,
                seconds: 0.42,
                envelope: Envelope {
                    attack: 0.01,
                    decay: 0.18,
                    sustain: 0.15,
                    release: 0.2,
                },
            }),
        )
        .sound(
            "belfry.jump",
            Source::Oscillator(Oscillator {
                wave: Wave::Sine,
                hz: 320.0,
                seconds: 0.14,
                envelope: Envelope {
                    attack: 0.005,
                    decay: 0.06,
                    sustain: 0.2,
                    release: 0.06,
                },
            }),
        )
        .sound(
            "belfry.spark",
            Source::Oscillator(Oscillator {
                wave: Wave::Square,
                hz: 940.0,
                seconds: 0.11,
                envelope: Envelope {
                    attack: 0.003,
                    decay: 0.05,
                    sustain: 0.15,
                    release: 0.05,
                },
            }),
        )
        .sound(
            "belfry.snuff",
            Source::Noise(Noise {
                seconds: 0.16,
                envelope: Envelope {
                    attack: 0.004,
                    decay: 0.08,
                    sustain: 0.1,
                    release: 0.06,
                },
            }),
        )
        .sound(
            "belfry.updraft",
            Source::Noise(Noise {
                seconds: 0.28,
                envelope: Envelope {
                    attack: 0.03,
                    decay: 0.12,
                    sustain: 0.25,
                    release: 0.12,
                },
            }),
        )
        .sound(
            "belfry.hurt",
            Source::Oscillator(Oscillator {
                wave: Wave::Saw,
                hz: 155.0,
                seconds: 0.24,
                envelope: Envelope {
                    attack: 0.005,
                    decay: 0.1,
                    sustain: 0.3,
                    release: 0.12,
                },
            }),
        )
        .sound(
            "belfry.win",
            Source::Oscillator(Oscillator {
                wave: Wave::Triangle,
                hz: 783.99,
                seconds: 0.8,
                envelope: Envelope {
                    attack: 0.01,
                    decay: 0.3,
                    sustain: 0.35,
                    release: 0.4,
                },
            }),
        )
        .sound(
            "belfry.fail",
            Source::Oscillator(Oscillator {
                wave: Wave::Saw,
                hz: 110.0,
                seconds: 0.55,
                envelope: Envelope {
                    attack: 0.01,
                    decay: 0.2,
                    sustain: 0.25,
                    release: 0.3,
                },
            }),
        )
        .sound(
            "belfry.wind",
            Source::Oscillator(Oscillator {
                wave: Wave::Sine,
                hz: 96.0,
                seconds: 1.0,
                envelope: Envelope {
                    attack: 0.08,
                    decay: 0.1,
                    sustain: 0.85,
                    release: 0.2,
                },
            }),
        )
}

pub fn belfry_registration() -> Registration {
    let registration = Registration::new()
        .hz(60)
        .pause("paused")
        .list(list())
        .list(exact_game_2d::list())
        .list(exact_game_audio::list())
        .list(exact_game_clips::list())
        .computed::<Library, BelfryArgs>(|_| animation_library())
        .list(exact_game_render_core::list())
        .list(tiles::list())
        .paged::<tiles::Layer>();
    kinematic::register::<BelfryLimits>(collide::register::<BelfryGrid>(registration))
}

fn find_anchor(world: &World) -> Entity {
    world
        .query::<&TowerAnchor>()
        .iter()
        .next()
        .expect("tower anchor")
        .0
}

pub fn find_climber(world: &World) -> Entity {
    world
        .query::<&Climber>()
        .iter()
        .next()
        .expect("climber entity")
        .0
}

fn spawn_run_entities(world: &mut World, args: &BelfryArgs, run_index: u32) {
    let anchor = find_anchor(world);
    let now = world.tick();

    // Despawn previous run entities (climber, bells, updrafts, cinders, sparks)
    let mut old = Vec::new();
    for (e, _) in world.query::<&Climber>().iter() {
        old.push(e);
    }
    for (e, _) in world.query::<&Bell>().iter() {
        old.push(e);
    }
    for (e, _) in world.query::<&Updraft>().iter() {
        old.push(e);
    }
    for (e, _) in world.query::<&Cinder>().iter() {
        old.push(e);
    }
    for (e, _) in world.query::<&Spark>().iter() {
        old.push(e);
    }
    for e in old {
        world.despawn(e);
    }

    let mut ch = Character::new(0.32, 0.90).in_plane(Vec3::Z);
    ch.step = 0.0;
    ch.snap = 0.06;
    ch.touches = LAYER_WORLD;

    let climber = world.spawn((
        Climber {
            velocity: Vec2::ZERO,
            facing: 1,
            grounded: false,
            coyote: 0,
            hp: MAX_HP,
            invuln: 0,
            spark_cooldown: 0,
            aim: Vec2::new(0.0, 1.0),
            trauma: 0.0,
        },
        Transform(at(SPAWN_POS.x, SPAWN_POS.y)),
        ch,
        Collider::new(ColliderShape::Capsule {
            radius: 0.32,
            half_height: 0.13,
        })
        .on(LAYER_CLIMBER)
        .touches(LAYER_BELL | LAYER_UPDRAFT | LAYER_CINDER),
    ));
    world.teleport(climber);

    // Chance chooses which perch per tier gets the bell vs the updraft vent.
    let mut layout_bits = 0u8;
    for (tier, perches) in TIER_PERCHES.iter().enumerate() {
        let roll = world.roll_n(
            anchor,
            "belfry.tier.layout",
            run_index.wrapping_mul(8) + tier as u32,
        );
        let bell_side = (roll & 1) as usize;
        let vent_side = 1 - bell_side;
        layout_bits |= (bell_side as u8) << tier;

        let bell_pos = perches[bell_side];
        world.spawn((
            Bell {
                tier: tier as u8,
                summit: false,
                rung: false,
                rung_at: Tick(0),
            },
            Transform(at(bell_pos.x, bell_pos.y)),
            Collider::sensor(ColliderShape::Sphere { radius: 0.58 })
                .on(LAYER_BELL)
                .touches(LAYER_CLIMBER | LAYER_SPARK),
        ));

        let vent_pos = perches[vent_side];
        world.spawn((
            Updraft {
                tier: tier as u8,
                cooldown: 0,
            },
            Transform(at(vent_pos.x, vent_pos.y - 0.5)),
            Collider::sensor(ColliderShape::Sphere { radius: 0.62 })
                .on(LAYER_UPDRAFT)
                .touches(LAYER_CLIMBER),
        ));
    }

    // Summit crown bell (unlocks after all 3 lower bells ring)
    world.spawn((
        Bell {
            tier: LOWER_BELLS,
            summit: true,
            rung: false,
            rung_at: Tick(0),
        },
        Transform(at(SUMMIT_BELL_POS.x, SUMMIT_BELL_POS.y)),
        Collider::sensor(ColliderShape::Sphere { radius: 0.85 })
            .on(LAYER_BELL)
            .touches(LAYER_CLIMBER | LAYER_SPARK),
    ));

    let interval = u64::from(args.cinder_interval.max(15));
    world.insert_resource(RunState {
        phase: PhaseState::Climbing,
        run_index,
        run_ticks: 0,
        bells_rung: 0,
        cinders_snuffed: 0,
        soot_y: -2.4,
        cinder_wave: 0,
        next_cinder_tick: interval,
        danger_band: 0,
        band_changed_at: now,
        reset_at: now,
        layout_bits,
        climber_y: SPAWN_POS.y,
        hp: MAX_HP,
    });
}

pub fn belfry_setup(world: &mut World, args: &BelfryArgs) {
    world.insert_resource(tower_layer());
    touching::begin(world);
    world.spawn((TowerAnchor, Transform(at(0.0, 0.0))));
    spawn_run_entities(world, args, 0);
}

fn pointer_aim_direction(climber_pos: Vec2, ptr: &Pointer) -> Vec2 {
    if ptr.view_size[0] == 0 || ptr.view_size[1] == 0 {
        return Vec2::new(0.0, 1.0);
    }
    let vw = ptr.view_size[0] as f32;
    let vh = ptr.view_size[1] as f32;
    let nx = ptr.position[0] as f32 / vw - 0.5;
    let ny = 0.5 - ptr.position[1] as f32 / vh;
    let aspect = (vw / vh).clamp(0.5, 3.0);
    let view_h = 13.0;
    let view_w = view_h * aspect;
    // Approximate camera focus (clamped inside tower bounds)
    let cam_x = climber_pos.x.clamp(4.0, TOWER_WIDTH as f32 - 4.0);
    let cam_y = (climber_pos.y + 1.4).clamp(6.0, TOWER_HEIGHT as f32 - 6.0);
    let world_target = Vec2::new(cam_x + nx * view_w, cam_y + ny * view_h);
    let delta = world_target - climber_pos;
    let len = sqrt(delta.x * delta.x + delta.y * delta.y);
    if len > 0.05 {
        Vec2::new(delta.x / len, delta.y / len)
    } else {
        Vec2::new(0.0, 1.0)
    }
}

fn spawn_spark(world: &mut World, climber: Entity, origin: Vec2, dir: Vec2) {
    world.spawn((
        Spark {
            velocity: Vec2::new(dir.x * SPARK_SPEED, dir.y * SPARK_SPEED),
            ttl: SPARK_LIFE,
        },
        Transform(at(origin.x + dir.x * 0.45, origin.y + dir.y * 0.45)),
        Collider::sensor(ColliderShape::Sphere { radius: 0.34 })
            .on(LAYER_SPARK)
            .touches(LAYER_BELL | LAYER_CINDER),
    ));
    world.cue(SPARK_CAST, Some(climber), ());
    audio::play(world, SOUND_SPARK)
        .at(climber)
        .bus(audio::BusId::named("effects"))
        .gain(Gain::new(0.45));
}

fn ring_bell(world: &mut World, bell_entity: Entity, climber: Entity) {
    let bell = *world.require::<Bell>(bell_entity);
    let state = *world.resource::<RunState>();
    if bell.rung {
        return;
    }
    if bell.summit && state.bells_rung < LOWER_BELLS {
        return;
    }

    let now = world.tick();
    let sway_clip = world
        .resource::<Library>()
        .id("bell_sway")
        .expect("bell_sway");
    {
        let mut b = world.require_mut::<Bell>(bell_entity);
        b.rung = true;
        b.rung_at = now;
    }
    world.insert(bell_entity, Playing::new(sway_clip, Mode::Once));

    let mut run = world.resource_mut::<RunState>();
    if !bell.summit {
        run.bells_rung = run.bells_rung.saturating_add(1);
        run.soot_y = (run.soot_y - 2.4).max(-2.5);
    } else {
        run.phase = PhaseState::Won;
    }
    let rung_count = run.bells_rung;
    let run_index = run.run_index;
    let run_ticks = run.run_ticks;
    drop(run);

    world.require_mut::<Climber>(climber).trauma = if bell.summit { 0.85 } else { 0.45 };

    world.cue(BELL_CHIME, Some(bell_entity), bell.tier);
    world.emit(
        TOPIC_BELL,
        BellEvent {
            tier: bell.tier,
            summit: bell.summit,
            rung_count,
        },
    );

    if bell.summit {
        world.cue(SUMMIT_RUNG, Some(bell_entity), ());
        world.emit(
            TOPIC_OUTCOME,
            OutcomeEvent {
                run_index,
                won: true,
                ticks: run_ticks,
            },
        );
        audio::play(world, SOUND_WIN)
            .at(bell_entity)
            .bus(audio::BusId::named("effects"))
            .gain(Gain::new(0.7));
    } else {
        let pitch = 0.92 + f32::from(bell.tier) * 0.14;
        audio::play(world, SOUND_BELL)
            .at(bell_entity)
            .bus(audio::BusId::named("effects"))
            .gain(Gain::new(0.65))
            .pitch(Pitch::new(pitch));
    }
}

fn fail_run(world: &mut World, climber: Entity, reason: PhaseState) {
    let mut run = world.resource_mut::<RunState>();
    if run.phase != PhaseState::Climbing {
        return;
    }
    run.phase = reason;
    let run_index = run.run_index;
    let run_ticks = run.run_ticks;
    drop(run);

    world.require_mut::<Climber>(climber).trauma = 1.0;
    world.cue(SOOT_CAUGHT, Some(climber), ());
    world.emit(
        TOPIC_OUTCOME,
        OutcomeEvent {
            run_index,
            won: false,
            ticks: run_ticks,
        },
    );
    audio::play(world, SOUND_FAIL)
        .at(climber)
        .bus(audio::BusId::named("effects"))
        .gain(Gain::new(0.7));
}

pub fn belfry_tick(world: &mut World, input: &Input, args: &BelfryArgs) {
    let p0 = input.player(Player(0));
    let mut pointer_down = false;
    let mut latest_pointer: Option<Pointer> = None;
    for ptr in p0.pointers() {
        latest_pointer = Some(*ptr);
        if ptr.phase == PointerPhase::Down {
            pointer_down = true;
        }
    }

    let phase = world.resource::<RunState>().phase;
    let restart_pressed = p0.pressed("restart")
        || (phase != PhaseState::Climbing
            && (p0.pressed("gust") || p0.pressed("strike") || pointer_down));
    if restart_pressed {
        let next_run = world.resource::<RunState>().run_index.wrapping_add(1);
        spawn_run_entities(world, args, next_run);
        world.propagate();
        let _ = touching::update(world);
        return;
    }

    let climber = find_climber(world);
    let anchor = find_anchor(world);
    let dt = world.dt();

    // Always advance clips (bell sway & climber squash) even on end screen
    let crossed = clips::advance(world);
    for hit in crossed {
        if world.has::<Bell>(hit.entity) {
            let tier = world.require::<Bell>(hit.entity).tier;
            world.cue(BELL_ECHO, Some(hit.entity), tier);
            audio::play(world, SOUND_ECHO)
                .at(hit.entity)
                .bus(audio::BusId::named("effects"))
                .gain(Gain::new(0.35));
        }
    }

    // Decay trauma
    {
        let mut c = world.require_mut::<Climber>(climber);
        c.trauma = (c.trauma - dt * 1.8).max(0.0);
    }

    if phase != PhaseState::Climbing {
        update_danger_band(world, climber);
        return;
    }

    // 1. Read keyboard + pointer inputs
    let axis_x = p0.axis("move")[0];
    let left = p0.held("left");
    let right = p0.held("right");
    let move_x = if left && !right {
        -1.0
    } else if right && !left {
        1.0
    } else {
        axis_x.clamp(-1.0, 1.0)
    };

    let climber_pos = {
        let t = world.require::<Transform>(climber).0.translation;
        Vec2::new(t.x, t.y)
    };

    if let Some(ptr) = latest_pointer {
        let dir = pointer_aim_direction(climber_pos, &ptr);
        world.require_mut::<Climber>(climber).aim = dir;
    }

    let jump_buffered = p0.pressed_within("gust", 6) || p0.axis("move")[1] > 0.5;
    let jump_released = p0.released("gust");
    let strike_pressed = p0.pressed("strike") || pointer_down;

    // 2. Update climber velocity & jump
    let mut jumped = false;
    let mut cast_dir = None;
    {
        let mut c = world.require_mut::<Climber>(climber);
        c.invuln = c.invuln.saturating_sub(1);
        c.spark_cooldown = c.spark_cooldown.saturating_sub(1);

        let accel = if c.grounded { RUN_ACCEL } else { AIR_ACCEL };
        let target_vx = move_x * RUN_SPEED;
        let dv = target_vx - c.velocity.x;
        let step = accel * dt;
        if dv.abs() <= step {
            c.velocity.x = target_vx;
        } else {
            c.velocity.x += if dv > 0.0 { step } else { -step };
        }
        if move_x > 0.1 {
            c.facing = 1;
        } else if move_x < -0.1 {
            c.facing = -1;
        }

        if jump_buffered && (c.grounded || c.coyote > 0) {
            c.velocity.y = JUMP_SPEED;
            c.grounded = false;
            c.coyote = 0;
            jumped = true;
        }
        if jump_released && c.velocity.y > 5.5 {
            c.velocity.y *= 0.55;
        }

        c.velocity.y = (c.velocity.y - GRAVITY * dt).max(-18.0);

        if strike_pressed && c.spark_cooldown == 0 {
            c.spark_cooldown = SPARK_COOLDOWN;
            let aim = if latest_pointer.is_some() {
                c.aim
            } else {
                Vec2::new(f32::from(c.facing) * 0.85, 0.52)
            };
            cast_dir = Some(aim);
        }
    }

    if jumped {
        p0.consume("gust");
        let leap_clip = world
            .resource::<Library>()
            .id("climber_leap")
            .expect("climber_leap");
        world.insert(climber, Playing::new(leap_clip, Mode::Once));
        audio::play(world, SOUND_JUMP)
            .at(climber)
            .bus(audio::BusId::named("effects"))
            .gain(Gain::new(0.42));
    }

    if let Some(dir) = cast_dir {
        spawn_spark(world, climber, climber_pos, dir);
    }

    // 3. Kinematic walk against tile layer (including ONE_WAY platforms)
    let vel = world.require::<Climber>(climber).velocity;
    let motion = Vec3::new(vel.x * dt, vel.y * dt, 0.0);
    let layer_snapshot = world.resource::<tiles::Layer>().clone();
    let obstacles = Obstacles {
        layer: &layer_snapshot,
        entity: anchor,
        on: LAYER_WORLD,
    };
    let walked = kinematic::walk_against(world, climber, motion, &obstacles);

    {
        let mut c = world.require_mut::<Climber>(climber);
        c.grounded = walked.grounded;
        if walked.grounded {
            c.coyote = COYOTE_TICKS;
            if c.velocity.y < 0.0 {
                c.velocity.y = 0.0;
            }
        } else {
            c.coyote = c.coyote.saturating_sub(1);
            // Bump ceiling
            if motion.y > 0.0 && walked.moved.y < motion.y * 0.5 {
                c.velocity.y = 0.0;
            }
        }
        // Wall bump zeroes horizontal speed
        if motion.x.abs() > 1e-4 && walked.moved.x.abs() < motion.x.abs() * 0.25 {
            c.velocity.x = 0.0;
        }
    }

    // 4. Advance updraft cooldowns, sparks, and falling cinders
    let updrafts: Vec<Entity> = world.query::<&Updraft>().iter().map(|(e, _)| e).collect();
    for e in updrafts {
        let mut u = world.require_mut::<Updraft>(e);
        u.cooldown = u.cooldown.saturating_sub(1);
    }

    let mut expired_sparks = Vec::new();
    let sparks: Vec<Entity> = world.query::<&Spark>().iter().map(|(e, _)| e).collect();
    for e in sparks {
        let (v, ttl) = {
            let mut s = world.require_mut::<Spark>(e);
            s.ttl = s.ttl.saturating_sub(1);
            (s.velocity, s.ttl)
        };
        if ttl == 0 {
            expired_sparks.push(e);
            continue;
        }
        let pos = {
            let mut t = world.require_mut::<Transform>(e);
            t.0.translation.x += v.x * dt;
            t.0.translation.y += v.y * dt;
            Vec2::new(t.0.translation.x, t.0.translation.y)
        };
        let cell = [
            exact_game_core::math::floor(pos.x) as i32,
            exact_game_core::math::floor(pos.y) as i32,
        ];
        if layer_snapshot.solid_at(cell)
            || pos.x < 0.0
            || pos.x > TOWER_WIDTH as f32
            || pos.y < 0.0
            || pos.y > TOWER_HEIGHT as f32
        {
            expired_sparks.push(e);
        }
    }
    for e in expired_sparks {
        world.despawn(e);
    }

    let mut expired_cinders = Vec::new();
    let cinders: Vec<Entity> = world.query::<&Cinder>().iter().map(|(e, _)| e).collect();
    for e in cinders {
        let mut v = world.require::<Cinder>(e).velocity;
        let pos = {
            let mut t = world.require_mut::<Transform>(e);
            t.0.translation.x += v.x * dt;
            t.0.translation.y += v.y * dt;
            if t.0.translation.x < 1.5 || t.0.translation.x > TOWER_WIDTH as f32 - 1.5 {
                v.x = -v.x;
            }
            Vec2::new(t.0.translation.x, t.0.translation.y)
        };
        world.require_mut::<Cinder>(e).velocity = v;
        if pos.y < 0.5 {
            expired_cinders.push(e);
        }
    }
    for e in expired_cinders {
        world.despawn(e);
    }

    // 5. Spawn new falling cinders via deterministic chance
    let climber_y = world.require::<Transform>(climber).0.translation.y;
    let spawn_cinder = {
        let mut run = world.resource_mut::<RunState>();
        run.run_ticks = run.run_ticks.wrapping_add(1);
        run.climber_y = climber_y;
        let soot_step = args.soot_speed.max(0.0) * dt;
        run.soot_y += soot_step;
        if run.soot_y < climber_y - 10.5 {
            run.soot_y = climber_y - 10.5;
        }
        if args.cinder_interval > 0 && run.run_ticks >= run.next_cinder_tick {
            let wave = run.cinder_wave;
            run.cinder_wave = run.cinder_wave.wrapping_add(1);
            run.next_cinder_tick = run
                .run_ticks
                .wrapping_add(u64::from(args.cinder_interval.max(15)));
            Some((run.run_index, wave))
        } else {
            None
        }
    };

    if let Some((run_index, wave)) = spawn_cinder {
        let ord = run_index.wrapping_mul(10_000).wrapping_add(wave);
        let r_col = world.roll_n(anchor, "belfry.cinder.col", ord);
        let r_drift = world.roll_n(anchor, "belfry.cinder.drift", ord);
        let x = 2.0 + (r_col % 14) as f32 + 0.5;
        let drift = ((r_drift % 21) as f32 - 10.0) * 0.11;
        let y = (climber_y + 8.5).min(TOWER_HEIGHT as f32 - 2.0);
        world.spawn((
            Cinder {
                velocity: Vec2::new(drift, -4.1),
            },
            Transform(at(x, y)),
            Collider::sensor(ColliderShape::Sphere { radius: 0.36 })
                .on(LAYER_CINDER)
                .touches(LAYER_CLIMBER | LAYER_SPARK),
        ));
    }

    // 6. Resolve sensor triggers via kinematic::touching
    world.propagate();
    let changes = touching::update(world);
    let mut bells_to_ring = Vec::new();
    let mut sparks_to_remove = Vec::new();
    let mut cinders_to_snuff = Vec::new();
    let mut hit_cinder = None;
    let mut hit_updraft = None;

    for contact in changes.iter() {
        if contact.phase != collide::Phase::Began {
            continue;
        }
        let pair = [contact.low, contact.high];
        for (x, y) in [(pair[0], pair[1]), (pair[1], pair[0])] {
            if world.has::<Bell>(x) && (x == climber || y == climber || world.has::<Spark>(y)) {
                bells_to_ring.push(x);
                if world.has::<Spark>(y) {
                    sparks_to_remove.push(y);
                }
            }
            if world.has::<Cinder>(x) && world.has::<Spark>(y) {
                cinders_to_snuff.push((x, y));
            }
            if world.has::<Cinder>(x) && y == climber {
                hit_cinder = Some(x);
            }
            if world.has::<Updraft>(x) && y == climber {
                hit_updraft = Some(x);
            }
        }
    }

    // Also check currently overlapping updrafts so standing in a ready vent launches you
    let active_pairs: Vec<(Entity, Entity)> = world
        .resource::<touching::Touching>()
        .pairs()
        .iter()
        .map(|p| (p.low, p.high))
        .collect();
    for (a, b) in active_pairs {
        for (u, other) in [(a, b), (b, a)] {
            if other == climber && world.has::<Updraft>(u) {
                hit_updraft = Some(u);
            }
        }
    }

    for bell_e in bells_to_ring {
        if world.alive(bell_e) {
            ring_bell(world, bell_e, climber);
        }
    }

    for (cinder_e, spark_e) in cinders_to_snuff {
        if world.alive(cinder_e) && world.alive(spark_e) {
            world.cue(CINDER_SNUFF, Some(spark_e), ());
            audio::play(world, SOUND_SNUFF)
                .at(cinder_e)
                .bus(audio::BusId::named("effects"))
                .gain(Gain::new(0.5));
            world.despawn(cinder_e);
            world.despawn(spark_e);
            let mut run = world.resource_mut::<RunState>();
            run.cinders_snuffed = run.cinders_snuffed.wrapping_add(1);
            run.soot_y = (run.soot_y - 1.1).max(-2.5);
        }
    }

    for spark_e in sparks_to_remove {
        if world.alive(spark_e) {
            world.despawn(spark_e);
        }
    }

    if let Some(vent_e) = hit_updraft {
        if world.alive(vent_e) && world.require::<Updraft>(vent_e).cooldown == 0 {
            world.require_mut::<Updraft>(vent_e).cooldown = 32;
            {
                let mut c = world.require_mut::<Climber>(climber);
                c.velocity.y = UPDRAFT_SPEED;
                c.grounded = false;
                c.coyote = 0;
            }
            world.cue(UPDRAFT_LIFT, Some(vent_e), ());
            audio::play(world, SOUND_UPDRAFT)
                .at(vent_e)
                .bus(audio::BusId::named("effects"))
                .gain(Gain::new(0.55));
        }
    }

    if let Some(cinder_e) = hit_cinder {
        if world.alive(cinder_e) {
            world.despawn(cinder_e);
            let (damaged, dead) = {
                let mut c = world.require_mut::<Climber>(climber);
                if c.invuln == 0 {
                    c.hp = c.hp.saturating_sub(1);
                    c.invuln = INVULN_TICKS;
                    c.trauma = 0.75;
                    c.velocity.y = c.velocity.y.max(4.5);
                    (true, c.hp == 0)
                } else {
                    (false, false)
                }
            };
            if damaged {
                let hp = world.require::<Climber>(climber).hp;
                world.resource_mut::<RunState>().hp = hp;
                world.cue(CLIMBER_HURT, Some(climber), hp);
                audio::play(world, SOUND_HURT)
                    .at(climber)
                    .bus(audio::BusId::named("effects"))
                    .gain(Gain::new(0.65));
                if dead {
                    fail_run(world, climber, PhaseState::LostCinders);
                }
            }
        }
    }

    // 7. Soot hazard check
    let run = *world.resource::<RunState>();
    let climber_now_y = world.require::<Transform>(climber).0.translation.y;
    world.resource_mut::<RunState>().climber_y = climber_now_y;
    if run.phase == PhaseState::Climbing && run.soot_y >= climber_now_y - 0.35 {
        fail_run(world, climber, PhaseState::LostSoot);
    }

    update_danger_band(world, climber);
}

fn update_danger_band(world: &mut World, climber: Entity) {
    let climber_y = world.require::<Transform>(climber).0.translation.y;
    let now = world.tick();
    let mut run = world.resource_mut::<RunState>();
    let band = if run.phase != PhaseState::Climbing {
        4
    } else if run.bells_rung >= LOWER_BELLS {
        3
    } else {
        let gap = climber_y - run.soot_y;
        if gap < 2.6 {
            2
        } else if gap < 5.2 {
            1
        } else {
            0
        }
    };
    if band != run.danger_band {
        run.danger_band = band;
        run.band_changed_at = now;
    }
}
