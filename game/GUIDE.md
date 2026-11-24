# Write a game

This is the start-to-finish authoring path for the exact3 game engine. It assumes Rust and game-development experience, but no engine source knowledge.

Every Rust block below is the exact text between a named marker in `game/guide/src/lib.rs`. Read the blocks in order as one small game. The guide crate compiles them together, runs their scenario and direct checks, and rejects any block that differs from its source marker while naming its section.

## 1. The shape of a game

The one thing to know is that a game has one saved simulation and any number of read-only presentations of it.

`Args` is host- or scenario-supplied data. `registration` fixes the schema, tick rate, capabilities, and pause field before a world exists. `setup` writes the initial world once. `tick` receives `World`, `Input`, and `Args`; its authority is saved state plus deterministic caches rebuilt from saved state. It may write saved components and resources. `present` receives only `Read` and declares looks; it cannot change the simulation. `view` also receives `Read`, but configures one attached viewer's camera and overlay. What a person sees must be declared in `present`; it is never inferred from a component.

```rust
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
```

What goes wrong: register each list once. A duplicate is refused as “the list `NAME` is registered twice”.

## 2. State

The one thing to know is that `components!` declares both storage and authority.

A saved component belongs to an entity; a resource is one saved value for the world; a look is presentation only; a cue is output. Register the generated `list()`. Spawn bundles with `spawn`, add and remove one component with `insert` and `remove`, and remove an entity with `despawn`. Queries run in entity order.

A borrow or query guard remains live until it is dropped. For a `Copy` component, `for_each_with::<C>` lends each callback one writer and `OtherRows<C>`: `get(entity)` copies another row, and `iter()` walks the other rows for a search. Earlier writes in the loop are visible immediately. Pass that reader into a function to read while holding the writer. Stale generations and missing rows return `None`; the current row is refused with “read it through the writer”. This does not permit an arbitrary `get_mut` guard across a function taking `&World` to read that same component. Pass the lending reader instead; read the same row through the writer. Non-`Copy` components keep guarded access: collect ids or values, end that query, then write in a second pass.

```rust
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
```

What goes wrong: a conflict names both sites, for example: “`Actor` of entity 0v0 is written by the borrow at game.rs:10, so it cannot be read at game.rs:11”. Two queries that may overlap say: “end the first, or add `.without::<…>()` so the two cannot overlap”.

## 3. Chance, time, and determinism

The one thing to know is that a tick gets chance and time from its world, never from its host.

Use `world.tick()`, `world.hz()`, and keyed `roll` or `roll_n`. A roll key is a stable description of the decision, and the entity plus ordinal distinguishes uses. The simulation hash covers tick, rate, seed, chance mix, arguments, entity allocation, saved components and resources, pending input, emitted-output digest, and saved capability state. Looks, cameras, settings, derived caches, wall time, addresses, threads, and host math do not belong in it. State wrapping deliberately must use an operation such as `wrapping_add`; release builds check accidental overflow too.

A tick must not read a clock, random source, filesystem, network, thread schedule, address, `TypeId`, or padding. There is no fallback API for those inputs: make them stamped input, arguments, or saved state.

```rust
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
```

What goes wrong: every profile checks accidental integer overflow and reports “attempt to add with overflow”. The tick interface supplies no host clock or random generator; make such a value stamped input, arguments, or saved state instead.

## 4. Input

The one thing to know is that a game reads named player actions and axes; a host turns physical controls into those names.

Build one `Bindings` table per control scheme. `pressed` and `released` are edges, `held` is a level, and `axis` returns two components. Use `pressed` for fast taps. `Player(0)` is merely the first player; bind every participating player.

Keyboard names are W3C `KeyboardEvent.code` values. Pointer buttons use `MouseLeft`, `MouseRight`, `MouseMiddle`, `MouseBack`, and `MouseForward`; standard-layout pad buttons and axes use `Gamepad*`. `Control::ALL` is the complete table, so tools and documentation print the engine's accepted names rather than keeping another list.

`.pause("paused")` names a boolean field of `Args`. While true, ticks do not run; held releases still land, output waits, and no tick backlog accumulates.

```rust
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
```

What goes wrong: an unknown control names the nearest accepted forms, for example “unknown physical control `KeySpace`; use one of `Space`, …”.

## 5. What is seen

The one thing to know is that `present` declares the complete appearance from saved causes.

A sprite chooses region, size, tint, layer, order, blend, pivot, and flips. A shape chooses kind, fill, outline, layer, order, and blend. A number chooses value and digit styling. `Text` draws short world labels from a baked glyph set. Draw order is blend class, layer, order mode, order value, then a stable owner/part tie-break. Use `Blend::Alpha` for translucent colour.

The built-in text set is monospaced 5x7 printable ASCII. Lines break only at `\n`; start, centre, and end alignment are about the look's anchor. A missing character uses the set's replacement cell and appears in the look report. `Text` holds at most 128 UTF-8 bytes inline. It does no shaping, reordering, or localization. Put longer reading text or another script in an app node pinned to the world.

An edit writes each glyph whose cell or position changed and the summary when its bounds or counts changed: at most the resulting text's character count plus one. Replacing an equal-advance character writes one glyph; inserting at the front, changing a proportional advance, changing a kerned pair, or changing a centred line's length may move the suffix or the whole line. An unchanged text writes nothing.

A game-provided `GlyphSet` is an RGBA image plus one cell, finite advance, and pen offset per character, a line height and baseline, a replacement character, and an optional sorted pair-kerning table. Register it through `Sprites::glyph_set`; converting a font file and rasterizing it happen in a tool, not in the engine.

Pixel-art grids are attached by `ViewId` and are off by default. `PixelArt::new([320, 180]).integer_scale(bars)` chooses the largest whole surface multiple and centres it. `.snapping()` rounds camera and look placement on the virtual grid at draw time. `.parallax(layer, factor)` scales camera translation for that producer's layer, where `1` is the world and `0` is fixed to the view. Register the path with `Sprites::pixel_art(options.clone())`, then call `options.attach(&mut renderer, view.id())` for each pixel-art view. World poses and interpolation stay unchanged, and an ordinary view of the same world keeps ordinary projection.

Write a `Track` once when its cause happens instead of rewriting a look every tick. Today the only built-in look fields that directly take tracks are `audio::Voice.gain` and `audio::Voice.pitch`; `gain_track` and `pitch_track` set them. Built-in `Sprite`, `Shape`, and `Number` have no tracked fields. A custom look may hold tracks, but its producer must evaluate them. Declare its track fields with `tracks: [Flash(alpha, scale), Glow(0)]` instead of `looks:`. The macro generates the development-only `Look::until` as their latest finite deadline; it returns `None` for an empty field list or an end beyond the tick range. Name every field: tracks before a semicolon and ordinary fields after it, for example `tracks: [Flash(alpha, scale; tint)]`. An omitted field fails compilation by name; track types are checked in both profiles. Full type paths match, and a type listed in both sections is emitted once. Ordinary `looks: [Still]` declarations retain their empty implementation and `None` deadline.

`each::<C>` reruns for an owner when its declared component changes. `out.resource` declares a resource dependency. `each_always` and `global` always rerun. Reads made outside a scope are not dependencies. One scope owns all looks it declares for that owner; do not declare the same look of one owner from two scopes.

```rust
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
```

What goes wrong: opaque translucent colour says “Shape fill has alpha below 255 with Blend::Opaque: choose Blend::Alpha”. An undeclared scope read says “the look `NAME` of OWNER differs when every scope runs: its scope reads something it does not declare; read a resource through `out.resource`, or use `each_always`”.

## 6. Cameras

The one thing to know is that camera motion belongs to a view, not to saved game state.

Call `view.camera` for a hand-set camera for this run. Install a stateful rig with `view.rig`; a `Follow` rig can add offset, dead zone, smoothing, look-ahead, and bounds. `cut_camera` marks the current change as a cut so interpolation does not sweep through it. Each viewer owns its rig and camera history independently.

```rust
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
```

What goes wrong: invalid rig geometry fails at construction. A dead zone outside the unit rectangle says “dead zone fractions must be in 0.0..=1.0”.

## 7. Where things are

The one thing to know is that a spatial query costs the occupants of every cell it reaches, not only its answers.

Choose `Grid::CELL` near the common query radius and collider size at the game's actual density. A much larger cell scans crowds; a much smaller cell makes one request reach many keys. `COARSE` moves very broad boxes to a shared coarse list. `Layers` are bits; `Filter::layers(mask)` keeps shared bits and `.except(entity)` removes an owner.

Use the batched forms—`within_each`, `in_box_each`, `nearest_each`, `ray_each`, and `ray_first_each`—as the ordinary path. Supply one result vector per request. Single-request `*_into` forms also reuse a vector; convenience forms such as `within` allocate. Keep game buffers with `world.with_scratch::<T, _>(|world, scratch| ...)`, where `T: Scratch + Default`. The first use each tick calls `clear`; later uses share that tick's contents. An unused scratch is not cleared. The callback can propagate and query the world. Use distinct wrapper types for distinct buffers; nesting the same type is refused.

Scratch is never saved, hashed, captured or available to presentation. `clear` must erase everything a tick could read from an earlier tick. A buffer may retain contents only if every use overwrites them before reading, as `SchoolScratch` does. Capacity survives. Saved causes belong in components and resources, never scratch. The spatial index remains a separate derived capability with its own rebuild proof.

In development, `sim.prove_scratch(n)` compares every tick with a reference made by saving and loading, rebuilding derived and capability state, then resetting scratch to `Default`. This costs a save/load, a second tick and two hashes per checked tick, so a development scenario can leave it on at that cost. `Settings { prove_scratch: true, ..Settings::default() }` does this during advance; a scenario opts in with `.prove_scratch()`. A mismatch names the first tick and every scratch type used there; when several were used the report does not isolate the culprit. These controls are absent from delivery builds.

In a development build, keep the read handle and call `view.work()` before and after a query to read a snapshot of rows, cells, runs, entries, selections and growths. It exposes no reset or mutation authority and is absent from delivery builds.

```rust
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
```

What goes wrong: a nonpositive or nonfinite cell fails with “a grid's cell is a positive, finite number of world units”.

## 8. Movement and contact

The one thing to know is that colliders describe space, while the kinematic tier moves characters and remembers trigger pairs.

Give an entity `Transform` and `Collider`. A sensor does not block; its `on` and `touches` masks decide trigger eligibility. `walk` continuously moves a root `Character` by this tick's motion and returns grounding, hit, and penetration facts. Call `touching::begin` once in setup and `touching::update` once per tick. The saved `Touching` list means “overlapped at the last update”; returned contacts say `Began` or `Ended`.

For direct tests use batched `raycast_each`, `overlap_each`, `overlapping_each`, and `sweep_each`; filters choose layers, exclusions, and sensor treatment.

```rust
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
```

What goes wrong: bad character data names the entity and asks for “a radius above zero, a height of at least twice its radius, a slope from zero to below a right angle, a step and a snap of at least zero, a skin above zero and below its radius, and a plane, if any, of a finite normal that is not zero”.

## 9. Steering

The one thing to know is that steering computes a desired velocity and facing; the game decides how to apply them.

Construct `Limits` with speed, turn rate, and tick rate, then optionally choose the XY or XZ plane. Behaviours include seek, arrive, flee, pursue, evade, wander, follow, and avoid. Use a weighted blend when all suggestions contribute; use a priority blend when the first meaningful suggestion wins. A school reads all member poses before the caller applies any output, so pass the full entity slice and an equally sized output slice.

```rust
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
```

What goes wrong: an invalid arrival radius says “arrive: `slow_radius` (…) must be 0 or greater than `reached` (…); set `slow_radius` above `reached` or to 0.0”.

## 10. Clips and tracks

The one thing to know is to put animation in saved time only when a tick needs its result.

A tick-known clip lives in the content resource `Library`, is identified by name hash, and advances through saved `Playing`; its library digest belongs in each save's content identity. Channels hold keys, markers report crossed moments, and an optional root channel moves the entity. A presentation-only clip is art: keep it outside `Library` and sample it with `sample` or `Cursor`. `Track` and `Spring` evaluate in closed form without per-tick integration, and `Track::retarget` starts exactly between ticks.

```rust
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
```

What goes wrong: a zero-length clip is refused with “clip `NAME`: a length of 0 ticks; make it 1 to 65535”.

## 11. What leaves a tick

The one thing to know is that output leaves only after confirmation and is delivered once per history.

`emit(topic, value)` makes a durable typed message. `cue(kind, source, value)` describes an ephemeral event. Speculative ticks retain both; `confirm` makes them eligible, and one `Delivery` cursor consumes each once under its policy. Continuing effects belong in looks, not repeated cues.

Sound follows that split. `audio::play` emits the `exact.audio.play` cue for a one-shot. A continuing sound is a `Voice` look; a `Listener` look places the listener.

```rust
fn send_outputs(world: &mut World, input: &Input, entity: Entity) {
    if input.player(Player(0)).pressed("chime") {
        world.emit("score", world.tick().0);
        world.cue(CHIME, Some(entity), ());
        audio::play(world, HUM).at(entity);
    }
}
```

What goes wrong: a recorder refuses speculative observation as “observe requires confirmation; use the rollback recorder”.

## 12. Saves, checkpoints, and replays

The one thing to know is that these preserve different boundaries.

A save is canonical durable bytes and may be loaded by a compatible build. A checkpoint shares pages with one live history and is for cheap rollback; it is not a save. `restore` stays in the same history, while `checkpoint.open()` starts a new one. A replay capsule starts from a save or arguments and records confirmed input plus periodic hashes; `Replay` validates identity, schema, input shapes, chance mix, and tick rate before playback.

Hold confirmation before speculative work.

```rust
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
```

What goes wrong: restoring past output that already left is refused as “a checkpoint at tick … is at or before the confirmed tick …: what left the world then cannot be taken back; open the checkpoint as a new history”. A mismatched capsule says “capsule schema differs; use the recorded schema”.

## 13. Testing a game

The one thing to know is that a scenario is data: a frozen start, ordered drives, and read-only observations.

Start from arguments, a save, or a capsule. Drives press, release, hold, point, message, advance, wait, save/load, rollback/resimulation, or record/replay. Expectations inspect world conditions, cues, messages, looks, budgets, or pinned world/output digests. A wait is bounded and reports the last observed value. Retain seeded failures and show the scenario rejects each. `scenario.drive()` encodes a new-world start, fixed input steps and pin ticks; `drive::<G>` is the common native and wasm entry. State cost laws as counted ceilings and test at sizes at least eightfold apart.

```rust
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
```

What goes wrong: constructing with `Scenario::named` but no start is refused as “scenario has no start; construct it with `Scenario::new`”.

## 14. A page

The one thing to know is that `export!` supplies the wasm ABI, while the JavaScript shell owns the browser clock, device, surface, and raw event mapping.

Implement `WebGame::producers` and `WebGame::identity`, which has no default (the window's start gives the same identity), then invoke `exact_game_web::export!(Game)` once. The current shell does not read `Bindings`. Its keyboard table is `ArrowRight/KeyD → right`, `ArrowLeft/KeyA → left`, and `Space → gust`; pointer events are forwarded as raw `Pointer` input. Keep that table synchronized manually with the actions your tick reads.

A page opened with a live clock advances from `performance.now()`. Switch to `game.clock("held")` before deterministic `advance(n)`. Build delivery with `bun game/web/build.mjs --check`. It uses `nightly-2026-08-21`, rebuilds `std` for size, and uses immediate-abort panics. The nightly Brotli record is 154,255 bytes and the hard ceiling is 163,840; the build prints the measured raw, gzip, and Brotli bytes and refuses a moved record.

```rust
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
```

What goes wrong: explicit advance under the live clock says “clock live; fix: hold it before explicit advance”.

## 15. A window

The one thing to know is that the native host runs the same world as the page, and a held run draws the same frames every time.

`exact_game_native::run` takes the game's `Options` (its start, made from the game's `Identity` and its arguments, with its seed and the producers that draw it; its `Bindings`; its view's size in points) and reads the command line. A save carries the identity, and a load of another game's save is refused. With no flags it opens a window. The window's thread only forwards events; a world thread owns the world and the device, ticks, draws and presents in turn, and rests, submitting nothing, while nothing changes. Keys reach the world through the game's `Bindings` by their W3C names, and a pointer arrives in sixty-fourths of a point of the view.

`--held --ticks N` opens no window and runs no clock. `--input FILE` gives it a script, one step a line: `30 key KeyD down`, `40 pointer 100 80 down` (pixels of the view, negative outside it), `45 focus lost`, `50 size 400x300 2` (points at a scale), `55 args <hex>` (the game's arguments in the core's encoding, which is how a paused game resumes), `60 draw 0.5`. `--hash`, `--screenshot PNG`, `--report JSON` and `--save FILE` give what it ran to; a save is written with `FILE.devices` beside it, the keys and buttons held, and `--load FILE` starts from both, so a key held across the save is released as it would have been. `--offscreen --seconds T` runs the live clock on an offscreen target and prints the frames' timings.

```rust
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
```

What goes wrong: a script given without `--held` is refused as “a script needs a held clock; fix: add --held”.

## 16. When it is slow or large

The one thing to know is to measure the stage that owns the work before changing architecture.

First inspect scenario budgets and core counters for rows written, rows propagated, and pages copied; renderer measurement separates `sync` from `frame`; the delivery build reports code, data, and compressed bytes. Then check the common expensive mistakes:

1. A cell far from the common query radius scans crowds or many keys. Match the cell to radius and density, then batch.
2. A look rewritten every tick makes presentation and uploads dirty. Save its cause once and use a track or a scope dependency.
3. Allocation every tick obscures and enlarges work. Use `World::with_scratch` for game buffers and `school_each_buffered` for schools. Spatial cells retain empty run capacity and reuse it for new layer masks. Cell slots and run vectors keep their peak capacities until the index is rebuilt or dropped; a shrinking world does not give them back. New occupancy peaks can still allocate. The allocation law warms the whole digest script, restores and replays it, and checks the maximum over its warm ticks.

The executable law below checks visited cells for one spatial batch at 8 and 64 dots. Its retained seed repeats the batch once per dot.

```rust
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
```

What goes wrong: the repeated-batch seed is refused because its visited cells exceed the fixed 48 plus two per dot.

## 16. Paged state and tiles

`PagedVec<T>` and `PagedMap<K, V>` hold plain `Data + Copy` values; keys also implement `Ord`. Reads borrow a value, and vector writers mark on mutable dereference. Clones retain page references. `get`, `insert`, `remove` and key-ordered `iter` are the map interface. A vector's `push` into a shared partial tail copies that tail; at a page boundary it copies no existing page.

For a resource containing paged fields, implement both `PagedResource::paged_hash` and `paged_difference`, covering every saved field, and call `Registration::paged` after registering its list. `PagedDifference::vector` and the map's `first_difference` carry enclosing field tags. `Sim::first_difference` compares retained paged roots; the free `first_difference` compares external saves. Both name the index or key, comparing a common prefix before reporting a missing value. A paged registration suppresses the whole-resource warning.

`==` and `changes` answer from canonical saved contents, so a tick may use both. Vector equality includes NaNs and length; maps compare pairs independently of their physical slots. Changes visit exactly differing or missing indexes or keys in ascending order, omitting write-backs and moved unchanged keys. Shared subtrees cost one probe; unshared equal vectors compare every row once. A different cached hash proves inequality; an equal hash still requires comparison. A map whose mutation unwinds refuses further operations; open a checkpoint. Removing a key reuses its physical slot and retires an empty tail page. A map's contents are its entries as a save writes them, the key as it was inserted and its value: where `K`'s order reads less of a key than its encoding holds, replacing a stored key by one the order calls equal is a difference, and an `insert` over a stored key writes the value and keeps the key. What is not content must not reach a tick's state: a development build's work counters measure what one process shared and copied, and two borrowed rows' addresses say which pages a history shares; neither survives a load.

For sequential work, `read_page(start)` borrows a dense slice to the page's end. `write_page(start)` lends a guard for that span: its first mutable dereference copies the page if shared and marks the span once. Neither guard allows a structural change while it lives.

Tile queries cross cells along the motion, cache each chunk, and refuse after 65,536 candidate cells; shorten the query on refusal. Rays use collision ray semantics. `solid_at` excludes one-way platforms; `platform_at` asks whether one is present. Overlap blocks a platform only from above. Hits sort by distance, entity, then cell; a collider precedes tiles of the same entity.

A tile layer has sparse 8 by 8 chunks in signed cell coordinates, with y increasing upward. Text lists its top row first. Tile ids are one-based atlas cells; zero is invisible. Flags are `SOLID`, `ONE_WAY`, `FLIP_X` and `FLIP_Y`. `set`, `get`, `fill` and `rectangle` read or write saved cells. Empty cells are implicit. The vector and text examples below run in the guide's check.

```rust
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
```

Insert the layer during setup. Declare its `TileLayer` look from `present`, then add `Tiles::new(atlas)` to the renderer. The producer retains page marks and rebuilds only changed chunks. Layer and `Order` use the sprite ordering rules. Keep `Tiles::report_index()` before moving the producer into the renderer, then call `chunk_report(&report.seen, &index)` for chunk rectangles and tile counts.

`solid_at`, `overlap`, `ray` and `sweep_box` answer in cell/world units. Their contacts use the collision crate's normal, distance, point, depth and exactness, with the cell coordinate alongside. `Obstacles { layer, entity, on }` lets `kinematic::walk_against` use the same character solver for tiles and world colliders. One-way tiles accept downward crossings from above. Collision coordinates must remain within 4,194,304 cells of the origin so adjacent cell edges stay distinct in the collision interface.

Text errors identify a bad legend, ragged rows, an unknown cell spelling or coordinate overflow; correct that input before installing the layer. Numeric tile refusals name these fixes: `E0401` orders rectangle bounds, `E0402` removes unknown flags, `E0403` supplies a valid collision shape, `E0404` reduces collision coordinates, `E0405` supplies a finite ray and positive direction length, and `E0406` splits a layer whose draw-part ids are exhausted.
