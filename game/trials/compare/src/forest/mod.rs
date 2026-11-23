//! exact2's forest game, ported: keep the campfire burning and survive the Deer.
//!
//! The port is exact2's `lite` forest, which collides in game code against the
//! tree grid; exact3 has no physics, so exact2's physics path (trunk colliders, the
//! player's capsule, the terrain's heightfield) is left out of both sides: the
//! harness runs exact2 with `lite` set. Also left out of this side, as a renderer's:
//! meshes, materials, the generated pine and terrain models, the camera's lens and
//! the lights' shadow flags; extra torches (the drive uses none).
//!
//! What exact2's engine does for the game and the core does not is game code here
//! ([`kit`]): the world's generator, the camera's follow (after the game's tick, as
//! exact2 runs it), the emitter's saved step, the nearest entity in the plane, and
//! names, which are entities kept in [`Named`]. exact2 publishes the HUD's changed
//! fields to its host; this port emits the HUD as a message when it changed.

pub mod camp;
pub mod creatures;
pub mod grove;
pub mod kit;
pub mod player;

use camp::{Cycle, DirectionalLight, Environment, Fire, PointLight, SpotLight};
use creatures::{Deer, Scene, Visible, Wolf};
use grove::{Grove, Tree};
use kit::{Emitter, Follow, Rng};
use player::{Action, Child, Item, Kind, Player};

use exact_game_core::math::{ceil, round, Vec3};
use exact_game_core::{
    components, Data, Entity, Game, Input, Player as Seat, Registration, Transform, World,
};

/// What a host passes the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct Options {
    pub seed: u64,
    /// Trees in the forest; the world grows to hold them at a constant density.
    pub trees: u32,
    pub wolves: u32,
    pub children: u32,
    pub seeded: Seeded,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            seed: 7,
            trees: 2000,
            wolves: 8,
            children: 2,
            seeded: Seeded::None,
        }
    }
}

/// A way the port is wrong on purpose, for a check to refuse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Seeded {
    #[default]
    None,
    /// A wandering wolf turns without its jitter.
    Jitter,
    /// The tick writes every tree's transform, unchanged: a `&mut` term over a
    /// column that every row of it pays for.
    WriteTrees,
}

/// The entities exact2 finds by name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Named {
    pub player: Entity,
    pub camera: Entity,
    pub flashlight: Entity,
    pub sun: Entity,
    pub moon: Entity,
    pub fire: Entity,
    pub flame: Entity,
    pub embers: Entity,
    pub deer: Entity,
}

/// What the HUD shows: exact2's published record.
#[derive(Clone, Debug, Default, PartialEq, Data)]
pub struct Hud {
    pub day: u32,
    #[data(owned)]
    pub phase: String,
    pub left: u32,
    pub survived: u32,
    pub health: u32,
    pub hunger: u32,
    pub battery: u32,
    pub flashlight: bool,
    pub fuel: u32,
    pub radius: u32,
    pub logs: u32,
    pub scrap: u32,
    pub food: u32,
    #[data(owned)]
    pub prompt: String,
    pub rescued: u32,
    pub children: u32,
    pub dead: bool,
    #[data(owned)]
    pub deer: String,
    pub chasing: u32,
    pub trees: u32,
    pub wolves: u32,
}

components! {
    saved: [
        Tree, Item, Player, Child, Deer, Wolf, Visible, DirectionalLight, PointLight,
        SpotLight, Emitter, Follow,
    ],
    resources: [Grove, Cycle, Fire, Environment, Rng, Named, Hud],
}

pub struct Forest;

impl Game for Forest {
    type Args = Options;

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(w: &mut World, args: &Options) {
        w.insert_resource(Rng::new(args.seed));
        let mut named = Named::default();
        grove::grow(w, args.trees);
        camp::build(w, &mut named);
        let half = w.resource::<Grove>().half;
        player::spawn(w, &mut named, args.children);
        creatures::spawn_deer(w, &mut named, half);
        creatures::spawn_wolves(w, args.wolves, half);
        player::scatter(w, Kind::Scrap, args.trees / 60 + 6, 18.0, half * 0.9);
        player::scatter(w, Kind::Food, args.trees / 50 + 10, 18.0, half * 0.7);
        player::scatter(w, Kind::Log, 3, 6.0, 12.0);
        w.insert_resource(named);
        w.insert_resource(Hud::default());
        hud(w, &named, Action::None, 0, 0);
        // exact2 places its followers once its setup has run.
        kit::follow(w, true);
    }

    fn tick(w: &mut World, input: &Input, args: &Options) {
        let n = *w.resource::<Named>();
        let pad = input.player(Seat(0));
        let (used, eat, light) = (pad.pressed("use"), pad.pressed("eat"), pad.pressed("light"));
        let was_dead = w.require::<Player>(n.player).dead;
        let at = w.require::<Transform>(n.player).0.translation;
        let act = player::action(w, &n, at);
        let ready = w.require::<Player>(n.player).cooldown <= 0.0;
        if used && ready || eat {
            let act = if used && ready { act } else { Action::None };
            player::interact(w, &n, act, eat);
        }
        let safe = w.resource::<Fire>().radius();
        let [x, y] = pad.axis("move");
        player::walk(w, &n, Vec3::new(x, 0.0, -y), safe);
        player::flashlight(w, &n, light);
        let at = w.require::<Transform>(n.player).0.translation;
        if camp::step(w, &n, at) {
            let half = w.resource::<Grove>().half;
            player::scatter(w, Kind::Food, 4, 18.0, half * 0.6);
            w.emit("dawn", ());
        }
        let scene = {
            let p = *w.require::<Player>(n.player);
            Scene {
                player: at,
                facing: p.facing,
                flashlight: p.flashlight,
                night: w.resource::<Cycle>().night(),
                safe: w.resource::<Fire>().radius(),
                dead: p.dead,
            }
        };
        let outcome = creatures::step(w, &scene, args.seeded);
        if outcome.damage > 0.0 {
            let mut p = w.require_mut::<Player>(n.player);
            if !p.dead {
                p.health -= outcome.damage;
                if p.health <= 0.0 {
                    p.health = 0.0;
                    p.dead = true;
                }
            }
        }
        if w.require::<Player>(n.player).dead && !was_dead {
            w.emit("died", ());
        }
        let rescued = player::children(w, at, scene.safe);
        kit::emit_step(w);
        let act = player::action(w, &n, w.require::<Transform>(n.player).0.translation);
        hud(w, &n, act, rescued, outcome.chasing);
        if args.seeded == Seeded::WriteTrees {
            w.query::<(&Tree, &mut Transform)>()
                .for_each(|(_, mut t)| *t = Transform(t.0));
        }
        // What exact2's engine runs after the game's tick.
        kit::follow(w, false);
    }
}

/// The HUD, emitted when it changed.
fn hud(w: &World, n: &Named, act: Action, rescued: u32, chasing: u32) {
    let c = *w.resource::<Cycle>();
    let f = *w.resource::<Fire>();
    let p = *w.require::<Player>(n.player);
    let count = |kind: Kind| {
        let of = |e: &&Entity| w.get::<Item>(**e).is_some_and(|i| i.kind == kind);
        p.pack.iter().filter(of).count() as u32
    };
    let mind = w.require::<Deer>(n.deer).mind;
    let hud = Hud {
        day: c.day,
        phase: c.phase().into(),
        left: ceil(c.left()) as u32,
        survived: c.survived,
        health: ceil(p.health) as u32,
        hunger: ceil(p.hunger) as u32,
        battery: ceil(p.battery) as u32,
        flashlight: p.flashlight,
        fuel: ceil(f.fuel) as u32,
        radius: round(f.radius()) as u32,
        logs: count(Kind::Log),
        scrap: count(Kind::Scrap),
        food: count(Kind::Food),
        prompt: act.prompt(),
        rescued,
        children: w.query::<&Child>().iter().count() as u32,
        dead: p.dead,
        deer: format!("{mind:?}"),
        chasing,
        trees: w.resource::<Grove>().standing,
        wolves: w.query::<&Wolf>().iter().count() as u32,
    };
    if *w.resource::<Hud>() != hud {
        w.emit("hud", hud.clone());
        *w.resource_mut::<Hud>() = hud;
    }
}

/// Fells the first standing tree, as exact2's `scale.rs` fells one.
pub fn fell_first(w: &mut World) {
    let cell = {
        let g = w.resource::<Grove>();
        (0..g.hp.len())
            .find(|&c| g.hp[c] > 0)
            .expect("a tree stands") as u32
    };
    w.resource_mut::<Grove>().hp[cell as usize] = 1;
    grove::fell(w, cell);
}
