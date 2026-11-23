//! The player's body and needs, what they carry, and the lost children (exact2's
//! `player.rs`), with the game's own grid collision: exact2's `lite` path. The
//! capsule controller of its physics path is not ported.

use super::camp::{Fire, SpotLight, MAX_FUEL};
use super::grove::{self, height, Grove};
use super::kit::{nearest_xz, rand, Follow, Move};
use super::Named;
use crate::geom::{at, looking_at, normalize, rotation_y, rotation_z};
use exact_game_core::data::Seq;
use exact_game_core::math::{sin_cos, Pose, Quat, Vec3};
use exact_game_core::{Data, Entity, Transform, World};

pub const PACK: usize = 5;
const CHOP_REACH: f32 = 1.4;
const PICK_REACH: f32 = 1.8;
const FIRE_REACH: f32 = 3.6;
const FLASH_RANGE: f32 = 18.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Data)]
pub enum Kind {
    #[default]
    Log,
    Scrap,
    Food,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Log => "log",
            Kind::Scrap => "scrap",
            Kind::Food => "food",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Item {
    pub kind: Kind,
    pub carried: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Player {
    pub facing: Vec3,
    pub velocity: Vec3,
    pub health: f32,
    pub hunger: f32,
    pub battery: f32,
    pub flashlight: bool,
    pub pack: Seq<Entity, PACK>,
    pub cooldown: f32,
    pub dead: bool,
    pub chopped: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Fate {
    #[default]
    Lost,
    Following,
    Rescued,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Child {
    pub fate: Fate,
}

/// How high an item rests above the ground.
fn lift(kind: Kind) -> f32 {
    match kind {
        Kind::Log => 0.18,
        Kind::Scrap => 0.23,
        Kind::Food => 0.22,
    }
}

pub fn drop_item(w: &mut World, kind: Kind, x: f32, z: f32) -> Entity {
    let rotation = match kind {
        Kind::Log => rotation_z(std::f32::consts::FRAC_PI_2),
        _ => Quat::IDENTITY,
    };
    let pose = Pose {
        translation: Vec3::new(x, height(x, z) + lift(kind), z),
        rotation,
        scale: Vec3::ONE,
    };
    let item = Item {
        kind,
        carried: false,
    };
    w.spawn((Transform(pose), item))
}

/// Scatters items through the forest, clear of the trunks.
pub fn scatter(w: &mut World, kind: Kind, count: u32, near: f32, far: f32) {
    for _ in 0..count {
        let a = rand(w, 0.0, std::f32::consts::TAU);
        let r = rand(w, near, far);
        let (s, c) = sin_cos(a);
        let (x, z) = w.resource::<Grove>().resolve(c * r, s * r, 0.8);
        drop_item(w, kind, x, z);
    }
}

pub fn spawn(w: &mut World, named: &mut Named, children: u32) {
    let player = Player {
        facing: Vec3::new(0.0, 0.0, -1.0),
        health: 100.0,
        hunger: 100.0,
        battery: 100.0,
        ..Player::default()
    };
    named.player = w.spawn((Transform(at(0.0, 0.91, 3.0)), player));
    let spot = SpotLight {
        color: [1.0, 0.95, 0.8],
        intensity: 0.0,
        range: FLASH_RANGE,
        inner: 0.25,
        outer: 0.5,
    };
    named.flashlight = w.spawn((Transform(at(0.0, 1.2, 0.0)), spot));
    let follow = Follow {
        target: named.player,
        offset: Vec3::new(0.0, 12.0, 11.0),
        look_at_offset: Vec3::new(0.0, 0.0, -1.5),
        lag: 0.12,
        initialized: false,
    };
    named.camera = w.spawn((Transform(Pose::IDENTITY), follow));
    let half = w.resource::<Grove>().half;
    for k in 0..children {
        let a = rand(w, 0.0, std::f32::consts::TAU);
        let r = (0.3 + 0.45 * (k as f32 / children.max(1) as f32)) * half;
        let (s, c) = sin_cos(a);
        let (x, z) = w.resource::<Grove>().resolve(c * r, s * r, 1.2);
        w.spawn((Transform(at(x, height(x, z) + 0.6, z)), Child::default()));
    }
}

/// What pressing `use` would do now; also the HUD's prompt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    None,
    Feed,
    Take(Entity, Kind),
    Rescue(Entity),
    Chop(u32),
}

impl Action {
    pub fn prompt(self) -> String {
        match self {
            Action::None => String::new(),
            Action::Feed => "E: feed the fire".into(),
            Action::Take(_, kind) => format!("E: pick up {}", kind.label()),
            Action::Rescue(_) => "E: take the child".into(),
            Action::Chop(_) => "E: chop".into(),
        }
    }
}

pub fn action(w: &World, n: &Named, at: Vec3) -> Action {
    let p = *w.require::<Player>(n.player);
    if p.dead {
        return Action::None;
    }
    let fuel = |e: &Entity| w.get::<Item>(*e).is_some_and(|i| i.kind != Kind::Food);
    if p.pack.iter().any(fuel) && Vec3::new(at.x, 0.0, at.z).length() < FIRE_REACH {
        return Action::Feed;
    }
    if p.pack.len() < PACK {
        if let Some(e) = nearest_xz::<Item>(w, n.player, PICK_REACH, |i| !i.carried) {
            return Action::Take(e, w.require::<Item>(e).kind);
        }
    }
    if let Some(e) = nearest_xz::<Child>(w, n.player, 2.0, |c| c.fate == Fate::Lost) {
        return Action::Rescue(e);
    }
    match w.resource::<Grove>().nearest(at.x, at.z, CHOP_REACH) {
        Some((cell, _)) => Action::Chop(cell),
        None => Action::None,
    }
}

/// Stacks the carried items on the player's back.
fn restack(w: &mut World, n: &Named) {
    let pack = w.require::<Player>(n.player).pack;
    for (k, e) in pack.iter().enumerate() {
        let mut t = w.require_mut::<Transform>(*e);
        t.0.translation = Vec3::new(0.0, -0.1 + k as f32 * 0.32, 0.42);
        t.0.rotation =
            rotation_y(std::f32::consts::FRAC_PI_2) * rotation_z(std::f32::consts::FRAC_PI_2);
    }
}

pub fn interact(w: &mut World, n: &Named, act: Action, eat: bool) {
    let player = n.player;
    match act {
        Action::Feed => {
            let pack = std::mem::take(&mut w.require_mut::<Player>(player).pack);
            let mut keep = Seq::new();
            for &e in pack.iter() {
                let kind = w.require::<Item>(e).kind;
                if kind == Kind::Food {
                    keep.push(e).expect("the pack holds what it held");
                    continue;
                }
                {
                    let mut f = w.resource_mut::<Fire>();
                    f.fuel = (f.fuel + if kind == Kind::Log { 12.0 } else { 20.0 }).min(MAX_FUEL);
                    f.fed += 1;
                }
                w.despawn(e);
            }
            w.require_mut::<Player>(player).pack = keep;
            restack(w, n);
        }
        Action::Take(e, _) => {
            w.require_mut::<Item>(e).carried = true;
            w.set_parent(e, Some(player))
                .expect("an item goes to the player");
            let full = w.require_mut::<Player>(player).pack.push(e);
            full.expect("the pack has room: `action` checked");
            restack(w, n);
        }
        Action::Rescue(e) => {
            w.require_mut::<Child>(e).fate = Fate::Following;
        }
        Action::Chop(cell) => {
            let felled = {
                let mut g = w.resource_mut::<Grove>();
                let c = cell as usize;
                g.hp[c] = g.hp[c].saturating_sub(1);
                g.hp[c] == 0
            };
            w.require_mut::<Player>(player).cooldown = 0.35;
            if felled {
                // `fell` expects a standing tree: the last blow's hp comes back.
                w.resource_mut::<Grove>().hp[cell as usize] = 1;
                let stump = grove::fell(w, cell);
                for k in 0..2 {
                    let off = k as f32 * 1.4 - 0.7;
                    let (x, z) = w
                        .resource::<Grove>()
                        .resolve(stump.x + off, stump.z + 0.9, 0.3);
                    drop_item(w, Kind::Log, x, z);
                }
                w.require_mut::<Player>(player).chopped += 1;
            }
        }
        Action::None => {}
    }
    if eat {
        let p = *w.require::<Player>(player);
        let food = p
            .pack
            .iter()
            .copied()
            .find(|&e| w.require::<Item>(e).kind == Kind::Food);
        if let Some(e) = food {
            {
                let mut p = w.require_mut::<Player>(player);
                let mut kept = Seq::new();
                for &x in p.pack.iter().filter(|&&x| x != e) {
                    kept.push(x).expect("fewer than it held");
                }
                p.pack = kept;
                p.hunger = (p.hunger + 35.0).min(100.0);
            }
            w.despawn(e);
            restack(w, n);
        }
    }
}

/// Walks, collides with the trunks, and drains or restores the player's needs.
pub fn walk(w: &mut World, n: &Named, wish: Vec3, safe: f32) {
    let dt = w.dt();
    let p = n.player;
    let dead = w.require::<Player>(p).dead;
    let wish = if dead { Vec3::ZERO } else { wish };
    let mut v = w.require::<Player>(p).velocity;
    let stride = Move {
        speed: 6.0,
        accel: 30.0,
        brake: 40.0,
    };
    stride.step(&mut v, wish, dt);
    let at = w.require::<Transform>(p).0.translation;
    let (x, z) = w
        .resource::<Grove>()
        .resolve(at.x + v.x * dt, at.z + v.z * dt, 0.35);
    w.require_mut::<Transform>(p).0.translation = Vec3::new(x, height(x, z) + 0.9, z);
    w.require_mut::<Player>(p).velocity = v;
    let at = w.require::<Transform>(p).0.translation;
    let mut p = w.require_mut::<Player>(p);
    let planar = Vec3::new(p.velocity.x, 0.0, p.velocity.z);
    if planar.length() > 0.5 {
        p.facing = normalize(planar);
    }
    p.cooldown = (p.cooldown - dt).max(0.0);
    if p.dead {
        return;
    }
    p.hunger = (p.hunger - dt * 0.45).max(0.0);
    let warm = Vec3::new(at.x, 0.0, at.z).length() < safe;
    if p.hunger <= 0.0 {
        p.health -= dt * 2.0;
    } else if warm && p.hunger > 40.0 {
        p.health = (p.health + dt * 1.5).min(100.0);
    }
    if p.flashlight {
        p.battery = (p.battery - dt * 2.5).max(0.0);
        if p.battery <= 0.0 {
            p.flashlight = false;
        }
    } else if warm {
        p.battery = (p.battery + dt * 4.0).min(100.0);
    }
    if p.health <= 0.0 {
        p.health = 0.0;
        p.dead = true;
    }
}

/// The flashlight: a spot at chest height along the facing, tipped down to meet
/// the ground ahead.
pub fn flashlight(w: &mut World, n: &Named, toggle: bool) {
    let (on, facing) = {
        let mut p = w.require_mut::<Player>(n.player);
        if toggle && !p.dead && (p.flashlight || p.battery > 5.0) {
            p.flashlight = !p.flashlight;
        }
        (p.flashlight, p.facing)
    };
    let at3 = w.require::<Transform>(n.player).0.translation;
    let from = at3 + facing * 0.4 + Vec3::Y * 0.5;
    let aim = at3 + facing * 12.0 - Vec3::Y * 0.6;
    let pose = looking_at(at(from.x, from.y, from.z), aim, Vec3::Y);
    *w.require_mut::<Transform>(n.flashlight) = Transform(pose);
    w.require_mut::<SpotLight>(n.flashlight).intensity = if on { 250_000.0 } else { 0.0 };
}

/// Lost children wait; followers trail the player and are rescued in the light.
pub fn children(w: &World, player: Vec3, safe: f32) -> u32 {
    let dt = w.dt();
    let g = w.resource::<Grove>();
    let mut rescued = 0;
    w.query::<(&mut Transform, &mut Child)>()
        .for_each(|(mut pose, mut child)| {
            if child.fate == Fate::Following {
                let at = pose.0.translation;
                let to = Vec3::new(player.x - at.x, 0.0, player.z - at.z);
                let d = to.length();
                if d > 2.0 {
                    let v = to / d * (d - 2.0).min(6.5) * 1.2;
                    let (vx, vz) = g.steer(at.x, at.z, v.x, v.z, 0.25);
                    let (x, z) = g.resolve(at.x + vx * dt, at.z + vz * dt, 0.25);
                    pose.0.translation = Vec3::new(x, height(x, z) + 0.6, z);
                }
                let at = pose.0.translation;
                if Vec3::new(at.x, 0.0, at.z).length() < safe.max(3.0) {
                    child.fate = Fate::Rescued;
                }
            }
            if child.fate == Fate::Rescued {
                rescued += 1;
            }
        });
    rescued
}
