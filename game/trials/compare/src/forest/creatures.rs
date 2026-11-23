//! The Deer and the wolves: small state machines over the grove's steering
//! (exact2's `creatures.rs`). Neither has a physics body; both walk the terrain
//! and slide around trunks through the grove's cells.

use super::grove::{height, Grove};
use super::kit::rand;
use super::{Named, Seeded};
use crate::geom::{at, normalize_or, rotation_y};
use exact_game_core::math::{atan2, sin, sin_cos, Pose, Vec3};
use exact_game_core::{Data, Entity, Transform, World};

/// What the Deer is doing. It exists only at night.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Mind {
    /// Daytime: hidden in the far forest.
    #[default]
    Hidden,
    /// Night: closing in, or circling the light when the player is inside it.
    Stalk,
    /// Running the player down.
    Chase,
    /// Frozen by the flashlight.
    Stunned,
    /// Running away after a stun or a strike.
    Flee,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Deer {
    pub mind: Mind,
    /// Seconds left in a timed state.
    pub timer: f32,
    /// Flashlight exposure, in seconds.
    pub glare: f32,
    pub heading: f32,
    pub stuns: u32,
    pub strikes: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Pack {
    #[default]
    Wander,
    Chase,
    Flee,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Wolf {
    pub mode: Pack,
    pub timer: f32,
    pub heading: f32,
    pub home: Vec3,
    pub cooldown: f32,
}

/// Whether a renderer shows an entity: written by the tick, so saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Visible(pub bool);

/// What the creatures need to know about the player and the fire this tick.
pub struct Scene {
    pub player: Vec3,
    pub facing: Vec3,
    pub flashlight: bool,
    pub night: bool,
    /// The fire's safe radius: the light the creatures do not enter.
    pub safe: f32,
    pub dead: bool,
}

/// Damage dealt to the player this tick, the Deer's distance, and how many chase.
#[derive(Default)]
pub struct Outcome {
    pub damage: f32,
    pub deer_distance: f32,
    pub chasing: u32,
}

pub const DEER_REACH: f32 = 1.4;
const FLASH_RANGE: f32 = 14.0;
/// 40°, wide enough for eight-way keyboard aim.
const FLASH_COS: f32 = 0.766;

pub fn spawn_deer(w: &mut World, named: &mut Named, half: f32) {
    let body = (
        Transform(at(0.0, -50.0, half * 0.8)),
        Visible(false),
        Deer::default(),
    );
    let deer = w.spawn(body);
    named.deer = deer;
    for x in [-0.17, 0.17] {
        let eye = w.spawn(Transform(at(x, 1.25, 0.42)));
        w.set_parent(eye, Some(deer)).expect("an eye has its deer");
    }
    for x in [-0.35, 0.35] {
        let antler = Pose {
            scale: Vec3::new(0.08, 0.9, 0.08),
            ..at(x, 1.85, 0.0)
        };
        let antler = w.spawn(Transform(antler));
        w.set_parent(antler, Some(deer))
            .expect("an antler has its deer");
    }
}

pub fn spawn_wolves(w: &mut World, count: u32, half: f32) {
    let mut home = Vec3::ZERO;
    for k in 0..count {
        // Packs of four share a den somewhere outside the clearing.
        if k % 4 == 0 {
            let a = rand(w, 0.0, std::f32::consts::TAU);
            let r = rand(w, 0.25, 0.9) * half;
            let (s, c) = sin_cos(a);
            home = Vec3::new(c * r, 0.0, s * r);
        }
        let x = home.x + rand(w, -4.0, 4.0);
        let z = home.z + rand(w, -4.0, 4.0);
        let heading = rand(w, 0.0, std::f32::consts::TAU);
        let wolf = Wolf {
            home,
            heading,
            ..Wolf::default()
        };
        w.spawn((Transform(at(x, height(x, z) + 0.45, z)), wolf));
    }
}

fn planar(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Moves a creature: steers around trunks, resolves overlaps, stays out of the
/// light and follows the ground. Returns the new position and heading.
fn walk(
    g: &Grove,
    from: Vec3,
    want: Vec3,
    (radius, safe, lift): (f32, f32, f32),
    dt: f32,
) -> (Vec3, f32) {
    let (vx, vz) = g.steer(from.x, from.z, want.x, want.z, radius);
    let (mut x, mut z) = g.resolve(from.x + vx * dt, from.z + vz * dt, radius);
    let r = exact_game_core::math::sqrt(x * x + z * z);
    if safe > 0.0 && r < safe && r > 1e-3 {
        x *= safe / r;
        z *= safe / r;
    }
    let heading = match vx * vx + vz * vz > 1e-6 {
        true => atan2(vx, vz),
        false => f32::NAN,
    };
    (Vec3::new(x, height(x, z) + lift, z), heading)
}

fn lit(s: &Scene, to: Vec3, range: f32) -> bool {
    let d = to.length();
    s.flashlight && d < range && normalize_or(-to, Vec3::ZERO).dot(s.facing) > FLASH_COS
}

pub fn step(w: &World, s: &Scene, seeded: Seeded) -> Outcome {
    let dt = w.dt();
    let g = w.resource::<Grove>();
    let mut out = Outcome {
        deer_distance: f32::INFINITY,
        ..Outcome::default()
    };
    let outside = s.player.length() > s.safe;
    // The Deer. Visibility is written only when it changes.
    let mut show: Option<(Entity, bool)> = None;
    w.query::<(&mut Transform, &mut Deer)>()
        .for_each_entity(|e, (mut pose, mut deer)| {
            if !s.night {
                if deer.mind != Mind::Hidden {
                    let (stuns, strikes) = (deer.stuns, deer.strikes);
                    *deer = Deer {
                        stuns,
                        strikes,
                        ..Deer::default()
                    };
                    show = Some((e, false));
                    pose.0.translation.y = -50.0;
                }
                return;
            }
            if deer.mind == Mind::Hidden {
                // Emerge at the edge of the light, on the far side from the player.
                let away = normalize_or(planar(-s.player), Vec3::Z);
                let at = away * (s.safe + 22.0);
                let (x, z) = g.resolve(at.x, at.z, 0.5);
                pose.0.translation = Vec3::new(x, height(x, z) + 1.6, z);
                deer.mind = Mind::Stalk;
                show = Some((e, true));
            }
            let to = planar(s.player - pose.0.translation);
            let d = to.length();
            out.deer_distance = d;
            let lit = lit(s, to, FLASH_RANGE);
            if lit && matches!(deer.mind, Mind::Stalk | Mind::Chase) {
                deer.glare += dt;
                if deer.glare >= 0.6 {
                    deer.mind = Mind::Stunned;
                    deer.timer = 3.5;
                    deer.glare = 0.0;
                    deer.stuns += 1;
                }
            } else {
                deer.glare = (deer.glare - dt * 0.5).max(0.0);
            }
            deer.timer -= dt;
            let dir = normalize_or(to, Vec3::ZERO);
            let want = match deer.mind {
                Mind::Hidden => Vec3::ZERO,
                Mind::Stalk => {
                    if !outside || s.dead {
                        // Circle at the edge of the light.
                        let p = planar(pose.0.translation);
                        let r = p.length().max(1e-3);
                        let tangent = Vec3::new(-p.z, 0.0, p.x) / r;
                        let inward = (s.safe + 5.0 - r) * 0.8;
                        tangent * 2.0 + p / r * inward
                    } else {
                        if d < 16.0 && deer.timer < -3.0 {
                            deer.mind = Mind::Chase;
                            deer.timer = 7.0;
                        }
                        dir * 3.2
                    }
                }
                Mind::Chase => {
                    if !outside || deer.timer <= 0.0 {
                        deer.mind = Mind::Stalk;
                    }
                    out.chasing += 1;
                    dir * 6.6
                }
                Mind::Stunned => {
                    if deer.timer <= 0.0 {
                        deer.mind = Mind::Flee;
                        deer.timer = 5.0;
                    }
                    Vec3::ZERO
                }
                Mind::Flee => {
                    if deer.timer <= 0.0 {
                        deer.mind = Mind::Stalk;
                    }
                    -dir * 7.5
                }
            };
            if deer.mind == Mind::Chase && d < DEER_REACH && outside && !s.dead {
                out.damage += 35.0;
                deer.strikes += 1;
                deer.mind = Mind::Flee;
                deer.timer = 6.0;
            }
            // The beam slows it as well as stunning it.
            let want = if lit { want * 0.35 } else { want };
            let shape = (0.5, s.safe + 1.5, 1.6);
            let (p, heading) = walk(&g, pose.0.translation, want, shape, dt);
            pose.0.translation = p;
            if heading.is_finite() {
                deer.heading = heading;
            }
            if deer.mind != Mind::Stunned {
                pose.0.rotation = rotation_y(deer.heading);
            }
        });
    if let Some((e, shown)) = show {
        w.require_mut::<Visible>(e).0 = shown;
    }
    let sense = if s.night { 22.0 } else { 12.0 };
    w.query::<(&mut Transform, &mut Wolf)>()
        .for_each(|(mut pose, mut wolf)| {
            let to = planar(s.player - pose.0.translation);
            let d = to.length();
            wolf.timer -= dt;
            wolf.cooldown = (wolf.cooldown - dt).max(0.0);
            if lit(s, to, 9.0) && wolf.mode == Pack::Chase {
                wolf.mode = Pack::Flee;
                wolf.timer = 2.5;
            }
            match wolf.mode {
                Pack::Wander if d < sense && outside && !s.dead => wolf.mode = Pack::Chase,
                Pack::Chase if !outside || d > sense * 1.6 || s.dead => {
                    wolf.mode = Pack::Wander;
                    wolf.timer = 0.0;
                }
                Pack::Flee if wolf.timer <= 0.0 => wolf.mode = Pack::Wander,
                _ => {}
            }
            let want = match wolf.mode {
                Pack::Wander => {
                    if wolf.timer <= 0.0 {
                        // A deterministic turn per wolf, drawn from its own state.
                        let turn = wolf.heading * 12.9898 + pose.0.translation.x * 0.37;
                        let jitter = match seeded {
                            Seeded::Jitter => 0.0,
                            _ => sin(turn) * 1.4,
                        };
                        let home = planar(wolf.home - pose.0.translation);
                        wolf.heading = match home.length() > 18.0 {
                            true => atan2(home.x, home.z),
                            false => wolf.heading + jitter,
                        };
                        wolf.timer = 2.0 + jitter.abs();
                    }
                    let (sn, cs) = sin_cos(wolf.heading);
                    Vec3::new(sn, 0.0, cs) * 1.6
                }
                Pack::Chase => {
                    out.chasing += 1;
                    normalize_or(to, Vec3::ZERO) * 5.4
                }
                Pack::Flee => -normalize_or(to, Vec3::ZERO) * 6.0,
            };
            if wolf.mode == Pack::Chase && d < 1.3 && wolf.cooldown <= 0.0 {
                out.damage += 8.0;
                wolf.cooldown = 1.4;
            }
            let shape = (0.4, s.safe + 1.0, 0.45);
            let (p, heading) = walk(&g, pose.0.translation, want, shape, dt);
            pose.0.translation = p;
            if heading.is_finite() {
                if wolf.mode != Pack::Wander {
                    wolf.heading = heading;
                }
                pose.0.rotation = rotation_y(heading);
            }
        });
    out
}
