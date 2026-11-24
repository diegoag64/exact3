//! Executable examples for the game author's guide.

#![forbid(unsafe_code)]

// guide:shape
use exact_game_core::*;

pub struct GuideGame;

impl Game for GuideGame {
    type Args = GuideArgs;

    fn registration() -> Registration {
        guide_registration()
    }

    fn setup(world: &mut World, args: &GuideArgs) {
        guide_setup(world, args);
    }

    fn tick(world: &mut World, input: &Input, args: &GuideArgs) {
        guide_tick(world, input, args);
    }

    fn present(read: &Read, present: &mut Present, settings: &Settings) {
        guide_present(read, present, settings);
    }

    fn view(read: &Read, view: &mut ViewTick) {
        guide_view(read, view);
    }
}
// guide:shape:end

// guide:state
use exact_game_audio::{self as audio, SoundId, Voice};
use exact_game_clips::{self as clips, Clip, Key, Kind, Library, Mode, Playing};
use exact_game_collide::{self as collide, Collider, Shape as ColliderShape};
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_physics_kinematic::{self as kinematic, touching, Character};
use exact_game_spatial::{self as spatial, Extent, Filter, Grid, Layers, Within};

const ACTOR_LAYER: u32 = 1;
const DOT_LAYER: u32 = 2;
const CHIME: CueKind = CueKind::named("guide.chime");
const HUM: SoundId = SoundId::named("guide.hum");

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct GuideArgs {
    pub paused: bool,
    pub dots: u16,
    pub wasteful_query: bool,
}

impl Default for GuideArgs {
    fn default() -> Self {
        Self {
            paused: false,
            dots: 8,
            wasteful_query: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Actor {
    velocity: Vec2,
    voice_started: Tick,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Dot;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct GuideClock {
    ticks: u64,
}

components! {
    saved: [Actor, Dot],
    resources: [GuideClock],
    cues: [CHIME],
}

struct GuideGrid;
impl Grid for GuideGrid {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 32;
}

struct GuideLimits;
impl kinematic::Limits for GuideLimits {
    const PAIRS: usize = 32;
}

fn guide_registration() -> Registration {
    let registration = Registration::new()
        .hz(60)
        .pause("paused")
        .list(list())
        .list(exact_game_2d::list())
        .list(exact_game_audio::list())
        .list(exact_game_clips::list())
        .content::<Library>()
        .list(exact_game_render_core::list());
    kinematic::register::<GuideLimits>(collide::register::<GuideGrid>(registration))
}

fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    }
}

fn actor(world: &World) -> Entity {
    world.query::<&Actor>().iter().next().unwrap().0
}

fn guide_setup(world: &mut World, args: &GuideArgs) {
    assert!(
        args.dots > 0,
        "dots must be positive; fix: request at least one dot"
    );
    let library = animation_library();
    let bob = library.id("bob").unwrap();
    world.insert_resource(GuideClock::default());
    world.insert_resource(library);
    touching::begin(world);
    world.spawn((
        Actor {
            velocity: Vec2::ZERO,
            voice_started: Tick(0),
        },
        Transform(at(0.0, 0.0)),
        Collider::new(ColliderShape::Capsule {
            radius: 0.3,
            half_height: 0.0,
        })
        .on(ACTOR_LAYER),
        Character::new(0.3, 0.6).in_plane(Vec3::Z),
        Playing::new(bob, Mode::Loop),
    ));
    for index in 0..args.dots {
        let x = f32::from(index % 8) * 0.2 - 0.7;
        let y = f32::from(index / 8) * 0.2 + 0.5;
        world.spawn((
            Dot,
            Transform(at(x, y)),
            Extent {
                half: Vec3::splat(0.05),
            },
            Layers(DOT_LAYER),
            Collider::sensor(ColliderShape::Sphere { radius: 0.05 })
                .on(DOT_LAYER)
                .touches(ACTOR_LAYER),
        ));
    }
}

pub fn two_pass_update(world: &mut World) {
    let entities: Vec<_> = world
        .query::<&Actor>()
        .iter()
        .map(|(entity, _)| entity)
        .collect();
    for entity in entities {
        let x = world.require::<Transform>(entity).0.translation.x;
        world.require_mut::<Actor>(entity).velocity.x = x;
    }
}

pub fn end_a_guard_before_another_read(world: &mut World, entity: Entity) -> Vec3 {
    let mut actor = world.require_mut::<Actor>(entity);
    actor.velocity = Vec2::ZERO;
    drop(actor);
    world.require::<Transform>(entity).0.translation
}

pub fn follow_other_actors(world: &World, target: Entity) {
    world.for_each_with::<Actor>(|entity, mut actor, others| {
        if entity != target {
            actor.velocity = others.get(target).unwrap().velocity;
        }
    });
}

pub fn remove_dot(world: &mut World, entity: Entity) {
    if world.has::<Dot>(entity) {
        assert!(world.despawn(entity));
    }
}
// guide:state:end

// guide:determinism
fn guide_tick(world: &mut World, input: &Input, args: &GuideArgs) {
    let entity = actor(world);
    let tick = world.tick();
    let wobble = world.roll_n(entity, "guide.actor.wobble", tick.0 as u32);
    world.resource_mut::<GuideClock>().ticks = tick.0.wrapping_add(1);
    steer_actor(world, entity);
    apply_input(world, input, entity, wobble);
    count_nearby(world, args, entity);
    move_and_contact(world, entity);
    let _crossed = clips::advance(world);
    send_outputs(world, input, entity);
}
// guide:determinism:end

// guide:input
use exact_game_input::{AxisConfig, Bindings, Control};

pub fn control_names() -> impl Iterator<Item = &'static str> {
    Control::ALL.split_whitespace()
}

pub fn bindings() -> Bindings {
    let mut bindings = Bindings::new();
    let axis = AxisConfig::new(0.0, 1.0).unwrap();
    bindings
        .bind_composite(Player(0), "move", ["KeyA", "KeyD", "KeyS", "KeyW"], axis)
        .unwrap();
    bindings.bind_action(Player(0), "chime", "Space").unwrap();
    bindings
        .bind_action(Player(0), "chime", "MouseLeft")
        .unwrap();
    bindings.validate().unwrap();
    bindings
}

fn apply_input(world: &mut World, input: &Input, entity: Entity, wobble: u64) {
    let [x, y] = input.player(Player(0)).axis("move");
    let jitter = if wobble & 1 == 0 { -0.01 } else { 0.01 };
    world.require_mut::<Actor>(entity).velocity = Vec2::new(x + jitter, y);
}
// guide:input:end

// guide:seen
use exact_game_2d::{
    Alignment, Atlas, Blend, Number, Order, PixelArt, Shape as DrawShape, Sprite, Sprites, Text,
};
use exact_game_render_core::Place;

pub fn sprites() -> Sprites {
    Sprites::new(Atlas::flat(1, 1, &[[120, 210, 255, 255]]))
        .shapes()
        .numbers()
        .text()
        .pixel_art(pixel_art())
}

pub fn pixel_art() -> PixelArt {
    PixelArt::new([320, 180])
        .integer_scale([20, 18, 28, 255])
        .snapping()
        .parallax(-10, 0.0)
}

fn guide_present(read: &Read, present: &mut Present, _: &Settings) {
    present.each::<Actor>(read, |_, actor, out| {
        out.look(Sprite::cell(0, Vec2::splat(0.6)).layer(2));
        out.look(Voice::new(HUM).gain_track(Track {
            value: 0.2,
            target: 0.5,
            start: actor.voice_started,
            phase: Default::default(),
            ticks: 30,
            curve: Curve::EaseOut,
        }));
    });
    present.each::<Dot>(read, |_, _, out| {
        out.look(
            DrawShape::circle(0.05, [255, 210, 90, 180])
                .blend(Blend::Alpha)
                .order(Order::Y),
        );
    });
    present.global(|out| {
        let clock = out.resource::<GuideClock>(read);
        out.instance("counter")
            .look(Number::new(clock.ticks as i64, 0.3, [255; 4]))
            .look(Place(at(-1.0, 1.0)));
        out.instance("counter-label")
            .look(Text::new("TICKS", 0.3, [255; 4]).alignment(Alignment::End))
            .look(Place(at(-1.1, 1.0)));
    });
}
// guide:seen:end

// guide:cameras
use exact_game_camera::Follow;

fn guide_view(read: &Read, view: &mut ViewTick) {
    let target = read
        .query::<&Actor>()
        .iter()
        .next()
        .map(|(entity, _)| entity);
    if let Some(target) = target {
        view.rig(|| {
            Follow::new(target, Lens::orthographic(6.0))
                .offset(Vec3::new(0.0, 0.0, 10.0))
                .dead_zone(Vec2::splat(0.15))
                .half_life(4.0)
        });
    } else {
        view.camera(Camera::new(at(0.0, 0.0), Lens::orthographic(6.0)));
    }
    if read.tick() == Tick(1) {
        view.cut_camera();
    }
}
// guide:cameras:end

// guide:spatial
#[derive(Default)]
struct NearbyScratch {
    requests: Vec<Within>,
    found: Vec<Vec<Entity>>,
}
impl Scratch for NearbyScratch {
    fn clear(&mut self) {
        self.requests.clear();
        // within_each overwrites each used result list; preserve their capacities.
    }
}

fn count_nearby(world: &mut World, args: &GuideArgs, entity: Entity) {
    world.propagate();
    collide::refresh(world);
    let center = world.require::<WorldPose>(entity).0.translation;
    let request = Within {
        center,
        radius: 4.0,
        filter: Filter::layers(DOT_LAYER).except(entity),
    };
    let batches = if args.wasteful_query {
        usize::from(args.dots)
    } else {
        1
    };
    world.with_scratch::<NearbyScratch, _>(|world, scratch| {
        scratch.requests.resize(batches, request);
        scratch
            .found
            .resize_with(scratch.found.len().max(batches), Vec::new);
        let found = &mut scratch.found[..batches];
        spatial::of(world).within_each(&scratch.requests, found);
    });
}
// guide:spatial:end

// guide:contact
fn move_and_contact(world: &mut World, entity: Entity) {
    let velocity = world.require::<Actor>(entity).velocity;
    let motion = Vec3::new(velocity.x, velocity.y, 0.0) / world.hz() as f32;
    let _walked = kinematic::walk(world, entity, motion);
    let changes = touching::update(world);
    for contact in changes.iter() {
        if contact.phase == collide::Phase::Began {
            world.require_mut::<Actor>(entity).voice_started = world.tick();
        }
    }
    let _still_touching = world.resource::<touching::Touching>().pairs();
}
// guide:contact:end

// guide:steering
use exact_game_steer::{
    arrive, blend_priority, school_each, wander, Limits as SteerLimits, Plane, SchoolRule, Steer,
};

fn steer_actor(world: &mut World, entity: Entity) {
    world.propagate();
    let pose = world.require::<WorldPose>(entity).0;
    let limits = SteerLimits::new(2.0, 4.0, world.hz()).in_plane(Plane::Xy);
    let goal = arrive(pose, Vec3::new(1.0, 0.0, 0.0), 0.8, 0.1, limits);
    let roam = wander(
        pose,
        |n| world.roll_n(entity, "guide.actor.wander", n),
        limits,
    );
    let chosen = blend_priority(pose, &[goal, roam], 0.01, limits);
    world.require_mut::<Actor>(entity).velocity = Vec2::new(chosen.velocity.x, chosen.velocity.y);
}

pub fn steer_school(world: &mut World, movers: &[Entity], output: &mut [Steer]) {
    let limits = SteerLimits::new(2.0, 4.0, world.hz()).in_plane(Plane::Xy);
    let rule = SchoolRule::new(2.0, 8, limits)
        .with_weights(1.5, 0.5, 0.25)
        .with_filter(Filter::layers(ACTOR_LAYER));
    school_each(&spatial::of(world), movers, &rule, output);
}
// guide:steering:end

// guide:clips
fn animation_library() -> Library {
    let bob = Clip::build("bob", 30)
        .channel(
            "height",
            Kind::Number,
            vec![Key::linear(0, 0.0f32), Key::linear(30, 1.0f32)],
        )
        .marker(15, "top")
        .finish()
        .unwrap();
    Library::new(vec![bob], vec![]).unwrap()
}

pub fn presentation_track(start: Tick) -> Track<f32> {
    Track {
        value: 0.0,
        target: 1.0,
        start,
        phase: Default::default(),
        ticks: 12,
        curve: Curve::EaseInOut,
    }
}
// guide:clips:end

// guide:outputs
fn send_outputs(world: &mut World, input: &Input, entity: Entity) {
    if input.player(Player(0)).pressed("chime") {
        world.emit("score", world.tick().0);
        world.cue(CHIME, Some(entity), ());
        audio::play(world, HUM).at(entity);
    }
}
// guide:outputs:end

// guide:saves
pub fn exercise_state_boundaries() {
    let mut sim = Sim::new::<GuideGame>(GuideArgs::default(), 7, Identity::default()).unwrap();
    sim.hold_confirmation();
    sim.step(2);
    let checkpoint = sim.checkpoint();
    let save = sim.save();
    let mut loaded = Sim::load::<GuideGame>(&save).unwrap();
    sim.step(3);
    loaded.step(3);
    assert_eq!(sim.hash(), loaded.hash());
    sim.restore(&checkpoint).unwrap();
    assert_eq!(sim.tick(), checkpoint.tick());

    let mut recorded = checkpoint.open();
    let mut recorder = exact_game_replay::Recorder::start(&recorded, 1);
    recorded.step(1);
    recorder.observe(&recorded).unwrap();
    let capsule = recorder.finish();
    let mut replay =
        exact_game_replay::Replay::open::<GuideGame>(&capsule, Identity::default()).unwrap();
    replay.step_to(recorded.tick()).unwrap();
    assert_eq!(replay.sim().hash(), recorded.hash());
}
// guide:saves:end

// guide:testing
use exact_game_scenario::{
    Budget, BudgetKind, Condition, ConditionValue, Expect, PlayerStart, Scenario, Start, Step,
};

fn ticked(read: &Read) -> ConditionValue {
    let ticks = read.resource::<GuideClock>().ticks;
    ConditionValue::new(ticks == 3, ticks.to_string())
}

pub fn scenario() -> Scenario {
    let start = Start::new(&GuideArgs::default(), 7, Identity::default())
        .player(PlayerStart::new(Player(0), &["move", "chime"]));
    let scenario = Scenario::new("the guide game ticks", start)
        .step(Step::advance(2))
        .step(Step::save_load())
        .step(Step::rollback(1))
        .expect(Expect::world(Condition::new("three ticks", ticked)))
        .expect(Expect::budget(Budget {
            kind: BudgetKind::RowsWritten,
            at_most: 32,
        }));
    #[cfg(debug_assertions)]
    let scenario = scenario.prove_scratch();
    scenario
}
// guide:testing:end

// guide:page
use exact_game_web::{Renderer, WebGame};

/// The game's identity, which a save carries and a load checks: the number of its
/// logic; it reads no simulation content. Its page and its window give this one.
pub const IDENTITY: Identity = Identity {
    logic: 0x6775_6964_6501,
    content: 0,
};

impl WebGame for GuideGame {
    fn producers(renderer: &mut Renderer) {
        renderer.add(sprites());
    }
    fn identity() -> Identity {
        IDENTITY
    }
}

exact_game_web::export!(GuideGame);
// guide:page:end

// guide:window
use exact_game_native::Options;

/// `fn main() -> std::process::ExitCode { exact_game_native::run(window()) }`
pub fn window() -> Options<GuideGame> {
    let start = exact_game_native::Start::new(IDENTITY, GuideArgs::default());
    let start = start.seed(11).producers(|r| r.add(sprites()));
    Options {
        title: "Guide",
        start,
        bindings: bindings(),
        size: [640.0, 360.0],
    }
}
// guide:window:end

// guide:cost
#[cfg(debug_assertions)]
pub fn assert_spatial_cost(args: GuideArgs) {
    let mut sim = Sim::new::<GuideGame>(args, 7, Identity::default()).unwrap();
    let before = sim.edit(|world| spatial::of(world).work());
    sim.step(1);
    let after = sim.edit(|world| spatial::of(world).work());
    let cells = after.cells - before.cells;
    let bound = 48 + u64::from(args.dots) * 2;
    assert!(
        cells <= bound,
        "visited cells {cells} exceed the one-batch bound {bound}"
    );
}

#[cfg(debug_assertions)]
pub fn check_candidate_cost_at_two_sizes() {
    for dots in [8, 64] {
        assert_spatial_cost(GuideArgs {
            dots,
            ..GuideArgs::default()
        });
    }
}
// guide:cost:end

// guide:paged
pub fn paged_values() -> PagedVec<u32> {
    let mut values: PagedVec<u32> = (0..262_144).collect();
    let checkpoint = values.clone();
    *values.get_mut(17).unwrap() = 9;
    assert_eq!(checkpoint.get(17), Some(&17));
    values
}

pub fn tile_level() -> exact_game_tiles::Layer {
    use exact_game_tiles::{Cell, Layer, SOLID};
    let legend = [
        ('.', Cell::EMPTY),
        (
            '#',
            Cell {
                tile: 1,
                flags: SOLID,
            },
        ),
    ];
    Layer::from_text([0, 0], "....\n.##.\n####", &legend).unwrap()
}

pub fn tile_registration() -> Registration {
    Registration::new()
        .list(exact_game_tiles::list())
        .paged::<exact_game_tiles::Layer>()
}

pub fn tile_picture(read: &Read, present: &mut Present) {
    present.global(|out| {
        let layer = out.resource::<exact_game_tiles::Layer>(read);
        out.instance("ground")
            .look(exact_game_tiles::TileLayer::new(&layer));
    });
}
// guide:paged:end

/// The section names whose examples the guide check keeps synchronized.
pub const SECTIONS: [&str; 17] = [
    "shape",
    "state",
    "determinism",
    "input",
    "seen",
    "cameras",
    "spatial",
    "contact",
    "steering",
    "clips",
    "outputs",
    "saves",
    "testing",
    "page",
    "window",
    "cost",
    "paged",
];

/// Checks that each named source region occurs unchanged in the guide.
pub fn check_examples(guide: &str, source: &str) -> Result<(), String> {
    for section in SECTIONS {
        let open = format!("// guide:{section}\n");
        let close = format!("// guide:{section}:end");
        let Some((_, after_open)) = source.split_once(&open) else {
            return Err(format!("guide source has no '{section}' example"));
        };
        let Some((example, _)) = after_open.split_once(&close) else {
            return Err(format!("guide source has no end for '{section}' example"));
        };
        let block = format!("```rust\n{example}```");
        if !guide.contains(&block) {
            return Err(format!(
                "guide example '{section}' differs from its compiled source"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        bindings, check_examples, exercise_state_boundaries, scenario, GuideArgs, SECTIONS,
    };
    use exact_game_core::{
        data, Delivery, Identity, InputEvent, InputKind, Player, Policy, Settings, Sim, Size, Tick,
        View, ViewId,
    };

    const GUIDE: &str = include_str!("../../GUIDE.md");
    const SOURCE: &str = include_str!("lib.rs");

    #[test]
    fn every_guide_example_is_compiled_and_current() {
        check_examples(GUIDE, SOURCE).unwrap();
        assert!(GUIDE.lines().count() <= 900, "GUIDE.md exceeds 900 lines");
        assert!(
            SOURCE.lines().count() <= 900,
            "guide source exceeds 900 lines"
        );
    }

    #[test]
    fn seeded_non_rust_edit_names_its_section() {
        let section = SECTIONS[0];
        let open = format!("// guide:{section}\n");
        let close = format!("// guide:{section}:end");
        let (_, tail) = SOURCE.split_once(&open).unwrap();
        let (example, _) = tail.split_once(&close).unwrap();
        let block = format!("```rust\n{example}```");
        let mutated = GUIDE.replace(&block, "```rust\nthis is not Rust;\n```");
        assert_eq!(
            check_examples(&mutated, SOURCE).unwrap_err(),
            "guide example 'shape' differs from its compiled source"
        );
    }

    #[test]
    fn guide_game_runs_end_to_end() {
        assert!(bindings().to_text().contains("chime"));
        exercise_state_boundaries();
        scenario().run::<super::GuideGame>().assert();
        #[cfg(debug_assertions)]
        scenario()
            .prove_scratch()
            .run::<super::GuideGame>()
            .assert();
        #[cfg(debug_assertions)]
        super::check_candidate_cost_at_two_sizes();

        let mut sim =
            Sim::new::<super::GuideGame>(GuideArgs::default(), 11, Identity::default()).unwrap();
        sim.input(InputEvent {
            at: Tick(0),
            player: Player(0),
            kind: InputKind::Pressed("chime".into()),
        })
        .unwrap();
        sim.step(1);
        let mut delivery = Delivery::new(sim.lifetime());
        assert_eq!(sim.deliver(&mut delivery, Policy::Live).unwrap().len(), 3);
        sim.edit(|world| {
            super::two_pass_update(world);
            let actor = super::actor(world);
            let _ = super::end_a_guard_before_another_read(world, actor);
            super::follow_other_actors(world, actor);
            let dot = world.query::<&super::Dot>().iter().next().unwrap().0;
            super::remove_dot(world, dot);
            exact_game_collide::refresh(world);
            let mut output = [exact_game_steer::Steer::ZERO];
            super::steer_school(world, &[actor], &mut output);
        });
        sim.present_all(&Settings::default()).unwrap();
        let mut view = View::new(
            ViewId(0),
            Size {
                width: 640.0,
                height: 360.0,
            },
            1.0,
        );
        sim.view(&mut view, &Settings::default());
        assert_eq!(super::presentation_track(Tick(0)).at(Tick(12), 0.0), 1.0);

        let mut session = exact_game_web::Session::new(1, 1);
        session.bytes = data::encode(&GuideArgs::default());
        session.bytes.extend(11u64.to_le_bytes());
        assert_eq!(session.make::<super::GuideGame>(), 0, "{}", session.message);
        assert_eq!(session.attach(0, 640.0, 360.0, 1.0), 0);
        assert_eq!(session.advance(1), 0);
        assert_eq!(session.report(0, 1.0), 0);

        let held = exact_game_native::Command {
            held: true,
            ticks: 30,
            ..Default::default()
        };
        let (_, drawn) = exact_game_native::held::run(&super::window(), &held).unwrap();
        assert_eq!(drawn.report.tick, Tick(30));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn seeded_repeated_spatial_batches_break_the_cost_law() {
        let result = std::panic::catch_unwind(|| {
            super::assert_spatial_cost(GuideArgs {
                wasteful_query: true,
                ..GuideArgs::default()
            });
        });
        let message = result
            .unwrap_err()
            .downcast::<String>()
            .map(|message| *message)
            .unwrap_or_default();
        assert!(message.contains("visited cells"));
    }
}
#[cfg(test)]
mod lending_tests;

#[cfg(test)]
mod paged_example {
    #[test]
    fn guide_pages_and_tile_text_run() {
        assert_eq!(super::paged_values().get(17), Some(&9));
        assert!(super::tile_level().solid_at([0, 0]));
        super::tile_registration();
    }
}
