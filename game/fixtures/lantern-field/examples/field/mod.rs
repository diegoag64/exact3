//! Lantern Field built from its scene (LLP 1183.004 K11): the game's own tick,
//! presentation and view, with a setup that reads its round's length from the
//! `Tuning` table, spawns the scene `field`, and spawns each moth from the
//! prefab `moth` where the hand-built setup rolls it. `ByHand` is the same
//! registration with the game's own setup, the world this one must equal.
//! The shipped game is unchanged: its page names no scene.

#![allow(dead_code)]

use exact_game_core::math::{Vec2, Vec3};
use exact_game_core::{
    Component, Content, Game, Identity, Input, Present, Read, Registration, Settings, Sim, Tick,
    ViewTick, World,
};
use exact_game_lantern_field::authored::{At, Authored, Tuning};
use exact_game_lantern_field::{Args, LanternField, Round};
use exact_game_physics_kinematic::touching;
use exact_game_scene::{resolve, PrefabId, SceneId, SceneWorld, Scenes};

pub const FIELD: SceneId = SceneId::named("field");
pub const MOTH: PrefabId = PrefabId::named("moth");

/// Lantern Field's bundle as its build bakes it, as hexadecimal text: pinned
/// against the bake by the scene crate's tests.
const BUNDLE: &str = include_str!("../../../../scene/tests/field.bundle.hex");

/// The bundle's bytes.
pub fn bundle() -> Vec<u8> {
    let nibble = |c: u8| (c as char).to_digit(16).expect("hexadecimal") as u8;
    let text = BUNDLE.trim().as_bytes();
    text.chunks(2)
        .map(|p| nibble(p[0]) << 4 | nibble(p[1]))
        .collect()
}

/// Lantern Field's registration with the scene capability and its bundle.
pub fn registration() -> Registration {
    exact_game_scene::register(LanternField::registration()).supplied::<Scenes>(resolve::<Authored>)
}

/// Where the hand-built setup puts moth `i`: a side, and a place along it rolled
/// by the moth's number.
fn moth_place(w: &World, i: u64, args: &Args) -> Vec3 {
    let half = Vec2::new(18.0, 13.0) * args.field_scale as f32 - Vec2::splat(1.0);
    let along = (w.roll(i, "moth.spawn") >> 40) as f32 / (1u64 << 23) as f32 - 1.0;
    let p = match i % 4 {
        0 => Vec2::new(-half.x, along * half.y),
        1 => Vec2::new(half.x, along * half.y),
        2 => Vec2::new(along * half.x, -half.y),
        _ => Vec2::new(along * half.x, half.y),
    };
    Vec3::new(p.x, p.y, 0.0)
}

/// Built from the scene; `SEED`, from one, breaks the spawn as the scene
/// crate's seed of that place in [`SEEDS`] does.
pub struct FromScene<const SEED: u8 = 0>;

/// The spawn seeds a seeded `FromScene` plants, by `SEED - 1`.
#[cfg(debug_assertions)]
pub const SEEDS: [exact_game_scene::SpawnSeed; 3] = {
    use exact_game_scene::SpawnSeed::*;
    [NodeSkipped, NodesReversed, HalfSpawned]
};

impl<const SEED: u8> Game for FromScene<SEED> {
    type Args = Args;
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, args: &Args) {
        #[cfg(debug_assertions)]
        if SEED > 0 {
            exact_game_scene::inject(w, SEEDS[SEED as usize - 1]);
        }
        let tuning = w.resource::<Scenes>().tables().require::<Tuning>("default");
        w.insert_resource(Round {
            ticks_left: tuning.round,
            score_ticks: 0,
            bell_cooldown: 0,
            bell_at: Tick(0),
            ended: false,
            final_sent: false,
            steering_calls: 0,
            spatial_entries: 0,
        });
        touching::begin(w);
        w.spawn_scene(FIELD)
            .expect("checked at bake and when resolved");
        for i in 0..args.moths as u64 {
            let at = At {
                at: moth_place(w, i, args),
            };
            w.spawn_prefab(MOTH, None, &at).expect("checked at bake");
        }
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        LanternField::tick(w, input, args);
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        LanternField::present(w, p, settings);
    }
    fn view(w: &Read, v: &mut ViewTick) {
        LanternField::view(w, v);
    }
}

/// The same registration, with the game's own setup.
pub struct ByHand;

impl Game for ByHand {
    type Args = Args;
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, args: &Args) {
        LanternField::setup(w, args);
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        LanternField::tick(w, input, args);
    }
}

/// A new history of `G` from the bundle, and the source that holds it.
pub fn start<G: Game<Args = Args>>(args: Args, seed: u64) -> (Sim, Content) {
    let source = Content::default();
    let digest = source.add(bundle());
    let starts = [(Scenes::ID, digest)];
    let sim = Sim::new_with::<G>(args, seed, Identity::default(), &source, &starts);
    (sim.expect("Lantern Field starts from its scene"), source)
}
