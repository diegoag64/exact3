//! The garden's picture: lit solids and models from saved causes, GPU-evaluated
//! smooth growth tracks, procedural wind sway, real clustered lantern point
//! lights, GPU-evaluated 3D weather and action particles, four live-switchable
//! looks, and Garden / Close-up / Overview camera framing.

use crate::art;
use crate::balance::{self, crop};
use crate::drawn::{shown, view_style, Shown, VisualLook};
use crate::farm::Plots;
use crate::garden::{plant_anchor, tile_center, Fruit, Plant, Sky, Weather, MATURE, TILE};
use crate::gardener::{Gardener, Gesture};
use crate::hud::{self, Tended, BARREL};
use crate::look::{self, rgb, v, Held, Part, Piece, CUBE, DISC, SOIL_PAD, WATER_MAT};
use crate::schedule::GardenClock;
use crate::tuning::{Daylight, Framing, Night, Tone};
use exact_game_3d::{
    Atmosphere, Emitter3D, Environment, Fill, Fog, GrowTrack, Lamp, ParticleBlend, ParticleShape,
    SpawnShape, Sun,
};
use exact_game_audio::{BusId, Voice};
use exact_game_core::math::{atan2, sin_cos, Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_post::{AmbientOcclusion, Grade, Outline, ToneMap, ViewPost};
use exact_game_render_core::Place;

/// Growth step count for legacy CPU-stepped acceptance seeds.
const STEPS: f32 = 32.0;

/// An instance key: a sub-part of an owner (used for the gardener rig and legacy seeds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
struct PartOf {
    owner: Entity,
    part: u8,
}

/// Declares an instance's place and its look: a model, or a primitive.
fn declare(instance: Instance<'_>, frame: Pose, piece: Piece) {
    let instance = instance.look(Place(frame.compose(piece.pose())));
    match piece {
        Piece::Model(_, model) => drop(instance.look(model)),
        Piece::Part(part) => drop(instance.look(part.solid())),
    }
}

/// Declares a single piece directly on `Owner::Entity` (zero `Owner::Instance` key allocation).
fn declare_entity(out: &mut Out<'_>, frame: Pose, piece: Piece) {
    out.look(Place(frame.compose(piece.pose())));
    match piece {
        Piece::Model(_, model) => drop(out.look(model)),
        Piece::Part(part) => drop(out.look(part.solid())),
    }
}

fn draw(out: &mut Out<'_>, owner: Entity, frame: Pose, pieces: Vec<Piece>) {
    for (n, piece) in pieces.into_iter().enumerate() {
        let part = n as u8;
        declare(out.instance(&PartOf { owner, part }), frame, piece);
    }
}

/// A seed's crop pieces, with no stand-in: every crop's, or the second's.
fn unstood(seeded: crate::Seeded, kind: u8, pieces: &mut [Piece]) {
    use crate::Seeded::{CropStandInOff, StandInsOff};
    let off = seeded == StandInsOff || seeded == CropStandInOff && kind == 1;
    for piece in pieces.iter_mut().filter(|_| off) {
        if let Piece::Model(_, look) = piece {
            look.stand_in = None;
        }
    }
}

fn at(p: Vec3) -> Pose {
    Pose {
        translation: p,
        ..Pose::IDENTITY
    }
}

fn grown(read: &Read, since: u64, until: u64, away: u64) -> f32 {
    let Some(span) = until.checked_sub(since).filter(|span| *span > 0) else {
        return 1.0;
    };
    let (mut lo, mut hi) = (0u64, 32);
    while lo < hi {
        let step = (lo + hi).div_ceil(2);
        let offset = step_offset(span, step);
        if read.before(Tick((since + offset).saturating_sub(away))) {
            hi = step - 1;
        } else {
            lo = step;
        }
    }
    lo as f32 / STEPS
}

/// First elapsed tick whose drawn fraction reaches this step.
fn step_offset(span: u64, step: u64) -> u64 {
    if span < 1 << 20 {
        return (span * step).div_ceil(32);
    }
    let level = step as f32 / STEPS;
    let mut low = 0;
    let mut high = span;
    while low < high {
        let elapsed = low + (high - low) / 2;
        if (elapsed as f32 / span as f32) < level {
            low = elapsed + 1;
        } else {
            high = elapsed;
        }
    }
    low
}

/// Where a fruit is drawn: on its plant's art, turned with it, or where the
/// world placed it once its plant is gone.
fn fruit_frame(read: &Read, e: Entity, f: &Fruit) -> Pose {
    let on = read.get::<Plant>(f.plant).map(|p| {
        let frame = look::plant_frame(plant_anchor(p.tile), p.tile);
        at(frame
            .compose(at(look::fruit_offset(f.kind, f.slot)))
            .translation)
    });
    on.or_else(|| read.get::<WorldPose>(e).map(|p| at(p.0.translation)))
        .unwrap_or(Pose::IDENTITY)
}

/// Every look of the picture.
pub fn present(read: &Read, present: &mut Present) {
    present_growth::<false, true>(read, present, grown);
}

/// Declares the preceding growth step with the correct wake for acceptance checks.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn seed_stale_growth(read: &Read, present: &mut Present) {
    present_growth::<false, false>(read, present, |read, since, until, away| {
        (grown(read, since, until, away) - 1.0 / STEPS).max(0.0)
    });
}

/// Offsets the growth clock used to declare thresholds in a wake acceptance check.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn seed_shifted_growth(read: &Read, present: &mut Present, shift: i64) {
    present_growth::<false, false>(read, present, |read, since, until, away| {
        grown(read, since, until, away.saturating_add_signed(shift))
    });
}

/// The host also publishes each crop's logical row from its picture scope.
pub(crate) fn garden_picture(read: &Read, present: &mut Present) {
    present_growth::<true, true>(read, present, grown);
}

fn present_growth<const LOGICAL: bool, const GPU_GROW: bool>(
    read: &Read,
    present: &mut Present,
    grow: impl Fn(&Read, u64, u64, u64) -> f32,
) {
    scenery(read, present);
    sky(read, present);
    let seeded = match cfg!(debug_assertions) {
        true => read.resource::<crate::Rules>().seeded,
        false => crate::Seeded::None,
    };
    let growth = |out: &mut Out<'_>, since, until| {
        grow(read, since, until, out.resource::<GardenClock>(read).away)
    };
    let choices = crate::drawn::choices(read);
    present.each::<Plant>(read, |e, p, out| {
        if LOGICAL {
            out.look(crate::present::PlantLook::from(p));
        }
        let frame = look::plant_frame(plant_anchor(p.tile), p.tile);
        let mut pieces = if GPU_GROW {
            let track = if p.stage < MATURE && choices().smooth {
                let away = out.resource::<GardenClock>(read).away;
                let s0 = p.planted + (p.grow * u64::from(p.stage)) / u64::from(MATURE);
                let s1 = p.planted + (p.grow * u64::from(p.stage + 1)) / u64::from(MATURE);
                let dur = s1.saturating_sub(s0).max(1).min(u64::from(u32::MAX)) as u32;
                Some(GrowTrack::new(
                    s0.saturating_sub(away),
                    dur,
                    1.0,
                    look::stage_scale(p.stage, 1.0),
                ))
            } else {
                None
            };
            look::plant_gpu(p.kind, p.stage, p.watered, track)
        } else {
            let within = if p.stage < MATURE && choices().smooth {
                let grown = growth(out, p.planted, p.planted + p.grow);
                grown * f32::from(MATURE) - f32::from(p.stage)
            } else {
                0.0
            };
            look::plant(p.kind, p.stage, within, p.watered)
        };
        unstood(seeded, p.kind, &mut pieces);
        let [soil, crop] = pieces;
        if GPU_GROW {
            // Crop lives directly on Owner::Entity (zero Owner::Instance allocation);
            // mound uses a compact 1-byte instance key.
            declare_entity(out, frame, crop);
            declare(out.instance(&0u8), frame, soil);
        } else {
            draw(out, e, frame, vec![soil, crop]);
        }
    });
    present.each::<Fruit>(read, |e, f, out| {
        if LOGICAL {
            out.look(crate::present::FruitLook::from(f));
        }
        let size = exact_game_core::math::sqrt(f.weight / crop(f.kind).weight);
        let gate = if f.ripe && f.muts & (balance::GOLD | balance::RAINBOW) == balance::GOLD {
            GardenLight::read(read).gate()
        } else {
            0.0
        };
        let mut piece = if GPU_GROW {
            let track = if !f.ripe && choices().smooth {
                let away = out.resource::<GardenClock>(read).away;
                let dur = f
                    .ripe_at
                    .saturating_sub(f.set_at)
                    .max(1)
                    .min(u64::from(u32::MAX)) as u32;
                Some(GrowTrack::new(
                    f.set_at.saturating_sub(away),
                    dur,
                    0.35,
                    0.90,
                ))
            } else {
                None
            };
            look::fruit_gpu(f.kind, f.ripe, f.muts, size, track, gate)
        } else {
            let ripened = if !f.ripe && choices().smooth {
                growth(out, f.set_at, f.ripe_at)
            } else {
                0.5
            };
            look::fruit(f.kind, f.ripe, f.muts, size, ripened, gate)
        };
        unstood(seeded, f.kind, std::slice::from_mut(&mut piece));
        let frame = fruit_frame(read, e, f);
        if GPU_GROW {
            // Single piece: emit directly on Owner::Entity (zero Owner::Instance allocation).
            declare_entity(out, frame, piece);
        } else {
            draw(out, e, frame, vec![piece]);
        }
    });
    present.each::<Gardener>(read, |e, g, out| {
        let feet = read.require::<Transform>(e).0.translation;
        let grounded = feet.y <= 0.05;
        let pace = if grounded { g.pace } else { g.pace * 0.25 };
        let (reach, held) = if g.gesture == Gesture::None {
            (0.0, Held::Nothing)
        } else {
            let t = grow(read, g.began.0, g.began.0 + g.gesture.ticks(), 0);
            let (reach, _) = sin_cos(t * core::f32::consts::PI);
            let held = match g.gesture {
                Gesture::Water | Gesture::Refill => Held::Can,
                Gesture::Feed => Held::Pouch,
                Gesture::Plant => Held::Seed,
                Gesture::Harvest => Held::HarvestArc(t),
                Gesture::None => Held::Nothing,
            };
            (reach, held)
        };
        let frame = Pose {
            translation: feet,
            rotation: Quat::from_axis_angle(Vec3::Y, g.heading),
            ..Pose::IDENTITY
        };
        let mut pieces = look::gardener(g.stride, pace, reach, held);
        let care = hud::care(read, feet);
        if let Some((tile, tended)) = care.plot {
            let colour = match tended {
                Tended::Empty => rgb(80, 220, 230),
                Tended::Growing => rgb(240, 180, 50),
                Tended::Watered => rgb(70, 130, 240),
                Tended::Fed => rgb(170, 90, 220),
                Tended::Ripe => rgb(80, 220, 90),
            };
            let undo = Quat::from_axis_angle(Vec3::Y, -g.heading);
            let centre = tile_center(tile) - feet;
            let edges = [
                (0.0, 0.95, 2.0, 0.1),
                (0.0, -0.95, 2.0, 0.1),
                (0.95, 0.0, 0.1, 2.0),
                (-0.95, 0.0, 0.1, 2.0),
            ];
            for (dx, dz, sx, sz) in edges {
                let at = undo.rotate(centre + v(dx, 0.02, dz));
                let mut edge = Part::scenery(CUBE, colour).at(at, v(sx, 0.04, sz));
                edge.pose.rotation = undo;
                edge.glow = 0.8;
                pieces.push(Piece::Part(edge));
            }
        }
        draw(out, e, frame, pieces);

        // GPU-evaluated 3D action particle burst keyed to gesture start tick.
        if g.gesture != Gesture::None {
            let burst_pos = g.target + v(0.0, 0.35, 0.0);
            let seed = (g.began.0 as u32).wrapping_mul(2_654_435_761) ^ (g.gesture as u32);
            let hz = balance::HZ as f32;
            let emitter = match g.gesture {
                Gesture::Plant => Emitter3D::burst(24, g.began.0, seed)
                    .tick_hz(hz)
                    .spawn(SpawnShape::Cone(0.28))
                    .velocity(v(0.0, 2.2, 0.0), 1.4)
                    .accel(v(0.0, -8.5, 0.0))
                    .life(0.35, 0.65)
                    .colour([0.36, 0.22, 0.12, 0.95], [0.24, 0.14, 0.08, 0.0])
                    .size(0.11, 0.05)
                    .shape(ParticleShape::Droplet),
                Gesture::Water | Gesture::Refill => Emitter3D::burst(36, g.began.0, seed)
                    .tick_hz(hz)
                    .spawn(SpawnShape::Cone(0.32))
                    .velocity(v(0.0, 2.6, 0.0), 1.6)
                    .accel(v(0.0, -7.8, 0.0))
                    .life(0.32, 0.62)
                    .colour([0.45, 1.35, 2.4, 0.92], [0.25, 0.85, 1.8, 0.0])
                    .size(0.09, 0.04)
                    .stretch(2.2)
                    .shape(ParticleShape::Droplet),
                Gesture::Feed => Emitter3D::burst(28, g.began.0, seed)
                    .tick_hz(hz)
                    .spawn(SpawnShape::Sphere(0.35))
                    .velocity(v(0.0, 1.6, 0.0), 1.1)
                    .accel(v(0.0, -1.5, 0.0))
                    .turbulence(0.18)
                    .life(0.45, 0.85)
                    .colour([1.8, 0.75, 2.6, 0.95], [0.55, 2.2, 1.1, 0.0])
                    .size(0.16, 0.06)
                    .shape(ParticleShape::Sparkle)
                    .blend(ParticleBlend::Additive),
                Gesture::Harvest => Emitter3D::burst(38, g.began.0, seed)
                    .tick_hz(hz)
                    .spawn(SpawnShape::Sphere(0.42))
                    .velocity(v(0.0, 2.4, 0.0), 1.7)
                    .accel(v(0.0, -2.2, 0.0))
                    .turbulence(0.14)
                    .life(0.45, 0.85)
                    .colour([3.2, 2.4, 0.55, 1.0], [2.4, 1.1, 0.2, 0.0])
                    .size(0.22, 0.06)
                    .shape(ParticleShape::Sparkle)
                    .blend(ParticleBlend::Additive),
                Gesture::None => unreachable!(),
            };
            out.instance(&2_000_000u32)
                .look(Place(at(burst_pos)))
                .look(emitter);
        }
    });
}

/// Sam's Seeds stall, outside the west fence gate, facing the garden.
const STALL: Vec3 = v(-6.2, 0.0, -2.0);

/// The trees around the meadow, outside the fence: the mature tree, the side
/// (north, west, east), how far along it, metres out and the scale.
const ORCHARD: [(u8, u8, f32, f32, f32); 12] = [
    (7, 0, 0.05, 6.0, 2.3),
    (12, 0, 0.3, 9.0, 2.6),
    (7, 0, 0.55, 5.5, 2.1),
    (9, 0, 0.75, 8.0, 1.9),
    (12, 0, 0.95, 7.0, 2.4),
    (7, 1, 0.85, 6.5, 2.2),
    (9, 1, 0.6, 11.0, 2.0),
    (12, 1, 0.0, 12.0, 2.5),
    (7, 1, 0.25, 7.0, 2.0),
    (7, 2, 0.2, 7.0, 2.3),
    (12, 2, 0.65, 9.0, 2.6),
    (9, 2, 0.95, 6.0, 1.8),
];

/// A hash of `i` and `k` as a fraction: where scenery is scattered.
fn scatter(i: u32, k: u32) -> f32 {
    (i.wrapping_mul(2_654_435_761)
        .wrapping_add(k.wrapping_mul(40_503))
        >> 8) as f32
        / 16_777_216.0
}

/// West-gated fence hugging the garden bounds `[-3..span+1] × [-(span+1)..3]`,
/// with lanterns every fourth post (and real clustered `Lamp` point lights at
/// dusk/night), plus wind-swaying outer grass tufts and long grass patches.
fn fence(
    span: f32,
    light: Option<([f32; 3], f32)>,
    pieces: &mut Vec<Piece>,
    lamps: &mut Vec<(Vec3, Lamp)>,
) {
    let x0 = -3.0f32;
    let x1 = span + 1.0;
    let z0 = -(span + 1.0);
    let z1 = 3.0f32;
    let model = |m, at, yaw| Piece::model(m, at, yaw, Vec3::ONE);
    // 4 sides: south (z=z1, +x), east (x=x1, -z), north (z=z0, -x), west (x=x0, +z, gated at z=-2)
    let sides = [
        (v(x0, 0.0, z1), v(1.0, 0.0, 0.0), x1 - x0, 0.0f32, false),
        (
            v(x1, 0.0, z1),
            v(0.0, 0.0, -1.0),
            z1 - z0,
            core::f32::consts::FRAC_PI_2,
            false,
        ),
        (
            v(x1, 0.0, z0),
            v(-1.0, 0.0, 0.0),
            x1 - x0,
            core::f32::consts::PI,
            false,
        ),
        (
            v(x0, 0.0, z0),
            v(0.0, 0.0, 1.0),
            z1 - z0,
            -core::f32::consts::FRAC_PI_2,
            true,
        ),
    ];
    for (side, (origin, along, length, yaw, west_gate)) in sides.into_iter().enumerate() {
        let posts = ((length / 2.0).round() as u32).max(2);
        let step = length / posts as f32;
        let out_dir = v(-along.z, 0.0, along.x);
        for n in 0..posts {
            let pos = origin + along * (n as f32 * step);
            let mid = pos + along * (step * 0.5);
            let in_gate = west_gate && (mid.z - (-2.0)).abs() < 1.65;
            if !in_gate || (pos.z - (-2.0)).abs() > 1.0 {
                pieces.push(model(art::FENCE_POST, pos, 0.0));
            }
            if !in_gate {
                pieces.push(model(art::FENCE_RAIL, mid, yaw));
            }
            if n % 4 == 2 && !in_gate {
                let facing = yaw + core::f32::consts::FRAC_PI_2;
                let mut lantern = model(art::LANTERN, pos, facing);
                if let (Piece::Model(_, glass), Some((emission, strength))) = (&mut lantern, light)
                {
                    glass.material = 0;
                    glass.emissive = Some(emission);
                    if lamps.len() < 48 {
                        let glow_at = pos + v(0.0, 2.05, 0.0) - out_dir * 0.35;
                        lamps.push((glow_at, Lamp::new(emission, strength, 11.5)));
                    }
                }
                pieces.push(lantern);
            }
            // Outer grass tufts with GPU wind sway & distance fade
            let i = side as u32 * 256 + n;
            let t = (n as f32 + scatter(i, 1)) / posts as f32;
            let at = origin + along * (t * length) + out_dir * (1.2 + scatter(i, 2) * 8.0);
            if (at.x - STALL.x).abs() < 3.5 && (at.z - STALL.z).abs() < 3.0 {
                continue;
            }
            let tuft = [art::TUFT_0, art::TUFT_1, art::TUFT_2, art::TUFT_3][(i % 4) as usize];
            let scale = Vec3::splat(0.8 + scatter(i, 3) * 0.7);
            let tyaw = scatter(i, 4) * core::f32::consts::TAU;
            let mut p = Piece::model(tuft, at, tyaw, scale);
            if let Piece::Model(_, look) = &mut p {
                *look = look.clone().sway(0.32).distance_range(0.0, 56.0);
            }
            pieces.push(p);
        }
        for n in 0..(posts / 5).max(1) {
            let t = (n as f32 + 0.5) / (posts / 5).max(1) as f32;
            let at = origin + along * (t * length) + out_dir * 9.0 - v(0.0, 0.02, 0.0);
            let grass = [art::GRASS_0, art::GRASS_1][(side + n as usize) % 2];
            let mut p = model(grass, at, yaw);
            if let Piece::Model(_, look) = &mut p {
                *look = look.clone().sway(0.28).distance_range(0.0, 68.0);
            }
            pieces.push(p);
        }
    }
}

/// Draws the scenery at the current garden size and lantern brightness step.
pub fn scenery(read: &Read, present: &mut Present) {
    present.global(|out| {
        let lighting = GardenLight::read(read);
        let size = lighting.size;
        let span = f32::from(size) * TILE;
        let half = (f32::from(size) - 1.0) * TILE / 2.0;
        let middle = v(half, 0.0, -half);
        let slab = rgb(110, 78, 50);
        let meadow = ((4.0 * span + 80.0) / 600.0).max(1.0);
        let (ground, barrel) = (middle - v(0.0, 0.06, 0.0), BARREL + v(0.0, 0.45, 0.0));
        let mut pieces = vec![
            Piece::model(art::MEADOW, ground, 0.0, v(meadow, 1.0, meadow)),
            // Plot soil slab with crisp anti-aliased 2 m world-space grid!
            Piece::Part(
                Part::scenery(CUBE, slab)
                    .material(SOIL_PAD)
                    .at(middle - v(0.0, 0.05, 0.0), v(span, 0.1, span)),
            ),
            Piece::model(art::BARREL, barrel, 0.0, v(0.7, 0.9, 0.7)),
            // Glistening clearcoat water disc inside the rain barrel!
            Piece::Part(
                Part::scenery(DISC, [0.16, 0.52, 0.85])
                    .material(WATER_MAT)
                    .at(BARREL + v(0.0, 0.78, 0.0), v(0.58, 0.03, 0.58)),
            ),
        ];
        // Sam's Seeds stall outside the west gate, facing the garden; keeper welcomingly waves.
        let facing = core::f32::consts::FRAC_PI_2;
        pieces.push(Piece::model(art::STALL, STALL, facing, Vec3::ONE));
        let turn = Quat::from_axis_angle(Vec3::Y, facing);
        let keeper = Pose {
            translation: STALL + turn.rotate(v(-0.4, 0.0, -0.62)),
            rotation: turn,
            ..Pose::IDENTITY
        };
        for piece in look::keeper_at(0.35) {
            let pose = keeper.compose(piece.pose());
            let Piece::Model(_, model) = piece else {
                continue;
            };
            pieces.push(Piece::Model(pose, model));
        }
        // Stepping stones leading from Sam's Seeds stall through the west gate to the plots.
        for (n, path) in [art::PATH_0, art::PATH_1, art::PATH_2]
            .into_iter()
            .enumerate()
        {
            let at = STALL + v(2.1 + 1.35 * n as f32, 0.01, 0.45 * n as f32);
            pieces.push(Piece::model(path, at, n as f32, Vec3::ONE));
        }
        let light = (lighting.step > 0).then(|| {
            let night = out.look_row::<Night>("night");
            let gate = lighting.gate();
            let col = night
                .lantern_colour
                .map(|c| c * night.lantern_strength * gate);
            (col, 4.8 * gate)
        });
        let mut lamps = Vec::new();
        fence(span, light, &mut pieces, &mut lamps);
        // Warm overhead lantern at Sam's Seeds stall at dusk/night!
        if let Some((col, strength)) = light {
            lamps.push((
                STALL + v(0.8, 2.3, 0.0),
                Lamp::new(col, strength * 1.15, 11.0),
            ));
        }
        let (x0, x1, z0, z1) = (-3.0, span + 1.0, -(span + 1.0), 3.0);
        for (n, &(kind, side, t, out_of, scale)) in ORCHARD.iter().enumerate() {
            let at = match side {
                0 => v(x0 + t * (x1 - x0), 0.0, z0 - out_of),
                1 => v(x0 - out_of, 0.0, z1 - t * (z1 - z0)),
                _ => v(x1 + out_of, 0.0, z1 - t * (z1 - z0)),
            };
            if (at.x - STALL.x).abs() < 4.5 && (at.z - STALL.z).abs() < 4.0 {
                continue;
            }
            let (tree, yaw) = (art::PLANTS[usize::from(kind)][4], n as f32 * 1.7);
            let top = at + v(0.0, look::MOUND_TOP * scale, 0.0);
            pieces.push(Piece::model(look::mound(kind), at, yaw, Vec3::splat(scale)));
            let mut tree_piece = Piece::model(tree, top, yaw, Vec3::splat(scale));
            if let Piece::Model(_, look) = &mut tree_piece {
                *look = look.clone().sway(0.14);
            }
            pieces.push(tree_piece);
        }
        for (n, piece) in pieces.into_iter().enumerate() {
            declare(out.instance(&(n as u32)), Pose::IDENTITY, piece);
        }
        for (n, (pos, lamp)) in lamps.into_iter().enumerate() {
            out.instance(&(1_000_000u32 + n as u32))
                .look(Place(at(pos)))
                .look(lamp);
        }
    });
}

/// The time of day as the clock's look gives it, a fraction of a day from sunrise.
fn day(now: u64) -> f32 {
    let day = balance::seconds(balance::DAY_S);
    ((now % day + day / 12) % day) as f32 / day as f32
}

/// The part of the clock, weather and garden extent that scenery draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GardenLight {
    size: u16,
    step: u8,
}

impl Rebuild for GardenLight {
    const READS: &'static [u64] = &[Weather::ID, GardenClock::ID, Gardener::ID, Plots::ID];
    fn rebuild(w: &mut World, _: Cleared<'_>) {
        Self::update(w, 0);
    }
}

fn sun_position(now: u64) -> (f32, f32, f32) {
    let d = (day(now) * 3600.0).floor() / 3600.0;
    let (sin, cos) = sin_cos(d * core::f32::consts::TAU);
    (sin, cos, (sin.max(0.0) * 4.0).min(1.0))
}

impl GardenLight {
    pub(crate) fn update(w: &mut World, tick_offset: u64) {
        let now = crate::schedule::now(w) + tick_offset;
        let dark = if w.resource::<Weather>().sky == Sky::Storm {
            1.0
        } else {
            1.0 - sun_position(now).2
        };
        let next = Self {
            size: w.resource::<Plots>().size,
            step: (dark * 4.0).round() as u8,
        };
        let owner = w
            .query::<&Gardener>()
            .iter()
            .next()
            .expect("the garden has a gardener")
            .0;
        if w.get::<Self>(owner).is_none_or(|held| *held != next) {
            w.insert(owner, next);
        }
    }

    fn read(read: &Read) -> Self {
        *read
            .query::<&Self>()
            .iter()
            .next()
            .expect("the gardener carries the light step")
            .1
    }

    fn gate(self) -> f32 {
        f32::from(self.step) * 0.25
    }
}

fn sky(read: &Read, present: &mut Present) {
    present.global(|out| {
        let now = read.tick().0 + out.resource::<GardenClock>(read).away;
        let sky = out.resource::<Weather>(read).sky;
        let style = view_style(read);
        let look = style.visual_look();
        let overview = shown(read).overview;
        let key = match sky {
            Sky::Clear => "clear",
            Sky::Rain => "rain",
            Sky::Snow => "snow",
            Sky::Storm => "storm",
        };
        let light = out.look_row::<Daylight>(key);
        let night = out.look_row::<Night>("night");
        let (mut sin, mut cos, mut daylight) = sun_position(now);
        // Golden hour holds a low dramatic warm sun angle for lush golden shadows.
        if look == VisualLook::GoldenHour {
            sin = 0.24;
            cos = -0.92;
            daylight = 0.55;
        }
        // Subtle deterministic storm lightning pulse (brief 4-tick flash every ~10s).
        let lightning = if sky == Sky::Storm {
            let phase = (now / 4) % 75;
            if phase == 11 {
                1.6
            } else if phase == 12 {
                0.7
            } else {
                0.0
            }
        } else {
            0.0
        };
        let overcast = 1.0 - light.cloud_cover;
        let towards_sun = Vec3::new(cos, sin, 0.35);
        let between = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * daylight);
        let sun = if sin > night.begins_below_horizon {
            let mut sun_col = between(light.sun_horizon, light.sun_noon);
            if look == VisualLook::GoldenHour {
                sun_col = [1.0, 0.72, 0.38];
            }
            let strength = light.sun_strength * daylight + 0.01 + lightning * 2.2;
            Sun::new(-towards_sun, strength)
                .colour(sun_col)
                .shadows(light.sun_shadows)
        } else {
            Sun::new(
                Vec3::new(cos, sin, -0.35),
                night.moon_strength + lightning * 1.8,
            )
            .colour(night.moon_colour)
            .shadows(light.sun_shadows)
        };
        out.instance("sun").look(sun);
        if sky != Sky::Clear {
            let gain = if sky == Sky::Storm { 0.2 } else { 0.1 };
            out.instance("weather").look(
                Voice::new(crate::host::RAIN)
                    .bus(BusId::named("effects"))
                    .gain(gain),
            );
        }
        out.instance("fill").look(Fill {
            colour: light.fill_colour,
            ..Fill::new(
                Vec3::new(
                    light.fill_direction[0],
                    light.fill_direction[1],
                    light.fill_direction[2],
                ),
                light.fill_night + (light.fill_day - light.fill_night) * daylight + lightning * 0.4,
            )
        });
        let k = 0.04 + 0.86 * daylight * (0.5 + 0.5 * overcast) + lightning * 0.35;
        let blend = |clear: [f32; 3], cloud: f32| {
            clear.map(|c| (c * (1.0 - light.cloud_cover) + cloud * light.cloud_cover) * k)
        };
        let fog_scale = if overview { 0.32 } else { 1.0 };
        out.instance("sky").look(Environment {
            zenith: blend(light.sky_zenith, light.sky_grey[0]),
            horizon: blend(light.sky_horizon, light.sky_grey[1]),
            ground: blend(light.sky_ground, light.sky_grey[2]),
            sun_disc: if sin > 0.0 { light.sun_disc } else { 0.0 },
            ambient: light.ambient,
            fog: Fog {
                density: light.fog_density * fog_scale,
                falloff: light.fog_falloff,
                base: light.fog_base,
            },
        });

        // GPU Atmosphere: wind sway, warm sunrise/dusk horizon glow, Fresnel rim, linear fog.
        let (wind_strength, wind_speed) = match sky {
            Sky::Clear => (0.06, 2.0),
            Sky::Rain => (0.14, 3.2),
            Sky::Snow => (0.09, 1.5),
            Sky::Storm => (0.26, 4.6),
        };
        let dusk_factor = ((1.0 - (sin.abs() * 3.2).min(1.0)) * (1.0 - light.cloud_cover * 0.6))
            .max(if look == VisualLook::GoldenHour {
                0.9
            } else {
                0.0
            });
        let (rim_colour, rim_strength) = match look {
            VisualLook::ArtPass => ([0.95, 0.88, 0.72], 0.16 * daylight),
            VisualLook::GoldenHour => ([1.3, 0.82, 0.35], 0.32),
            VisualLook::Storybook => ([1.1, 1.05, 0.92], 0.48),
            VisualLook::Classic => ([0.0; 3], 0.0),
        };
        out.instance("atmo").look(Atmosphere {
            wind: [0.82, 0.57, wind_strength, wind_speed],
            dusk_colour: [1.35, 0.52, 0.18],
            dusk_strength: dusk_factor * 0.85,
            linear_fog: if overview {
                [0.0, 0.0, 0.0]
            } else {
                [38.0, 120.0, 0.25]
            },
            tick_hz: balance::HZ as f32,
            rim_colour,
            rim_strength,
            clouds: [0.0; 4],
        });

        // Ambient 3D GPU particle stream (rain, snow, storm, night fireflies, golden pollen).
        let size = f32::from(out.resource::<Plots>(read).size);
        let span = size * TILE;
        let centre = v((size - 1.0) * TILE * 0.5, 0.0, -(size - 1.0) * TILE * 0.5);
        let box_half = (span * 0.65).clamp(8.0, 26.0);
        let hz = balance::HZ as f32;
        let weather_fx = match sky {
            Sky::Rain => Some((
                centre + v(0.0, 8.5, 0.0),
                Emitter3D::stream(320, 101)
                    .tick_hz(hz)
                    .spawn(SpawnShape::Box(v(box_half, 3.5, box_half)))
                    .velocity(v(1.2, -13.5, 0.7), 1.0)
                    .accel(Vec3::ZERO)
                    .life(0.65, 1.05)
                    .colour([0.82, 0.94, 1.18, 0.68], [0.70, 0.86, 1.08, 0.0])
                    .size(0.052, 0.052)
                    .stretch(11.0)
                    .shape(ParticleShape::Streak),
            )),
            Sky::Storm => Some((
                centre + v(0.0, 9.0, 0.0),
                Emitter3D::stream(420, 202)
                    .tick_hz(hz)
                    .spawn(SpawnShape::Box(v(box_half, 3.8, box_half)))
                    .velocity(v(3.4, -15.5, 1.8), 1.4)
                    .accel(Vec3::ZERO)
                    .life(0.55, 0.92)
                    .colour([0.82, 0.94, 1.22, 0.82], [0.68, 0.84, 1.12, 0.0])
                    .size(0.06, 0.06)
                    .stretch(13.0)
                    .shape(ParticleShape::Streak),
            )),
            Sky::Snow => Some((
                centre + v(0.0, 9.0, 0.0),
                Emitter3D::stream(240, 303)
                    .tick_hz(hz)
                    .spawn(SpawnShape::Box(v(box_half, 4.0, box_half)))
                    .velocity(v(0.5, -1.6, 0.3), 0.35)
                    .accel(Vec3::ZERO)
                    .turbulence(0.65)
                    .life(3.8, 6.2)
                    .colour([1.15, 1.22, 1.35, 0.88], [1.0, 1.08, 1.2, 0.0])
                    .size(0.11, 0.08)
                    .shape(ParticleShape::SoftDisc),
            )),
            Sky::Clear if daylight < 0.35 => Some((
                centre + v(0.0, 1.3, 0.0),
                Emitter3D::stream(64, 404)
                    .tick_hz(hz)
                    .spawn(SpawnShape::Box(v(box_half * 0.85, 1.1, box_half * 0.85)))
                    .velocity(v(0.0, 0.12, 0.0), 0.25)
                    .accel(Vec3::ZERO)
                    .turbulence(0.55)
                    .life(3.2, 5.8)
                    .colour([2.8, 2.2, 0.55, 0.95], [2.0, 1.2, 0.2, 0.0])
                    .size(0.12, 0.06)
                    .shape(ParticleShape::SoftDisc)
                    .blend(ParticleBlend::Additive),
            )),
            Sky::Clear if look == VisualLook::GoldenHour => Some((
                centre + v(0.0, 2.2, 0.0),
                Emitter3D::stream(56, 505)
                    .tick_hz(hz)
                    .spawn(SpawnShape::Box(v(box_half * 0.85, 1.8, box_half * 0.85)))
                    .velocity(v(0.45, 0.08, 0.22), 0.22)
                    .accel(Vec3::ZERO)
                    .turbulence(0.45)
                    .life(4.0, 6.5)
                    .colour([2.1, 1.6, 0.75, 0.65], [1.8, 1.2, 0.45, 0.0])
                    .size(0.09, 0.05)
                    .shape(ParticleShape::SoftDisc)
                    .blend(ParticleBlend::Additive),
            )),
            _ => None,
        };
        if let Some((pos, emitter)) = weather_fx {
            out.instance("weather_fx")
                .look(Place(at(pos)))
                .look(emitter);
        }
    });
}

/// The camera's pose: Garden follow, Close-up crop inspection, or Overview.
pub fn camera(read: &Read, view: &ViewTick<'_>) -> (Pose, Vec3, Framing) {
    let Shown { overview, .. } = shown(read);
    let style = view_style(read);
    let framing = view.look_row::<Framing>(if overview { "overview" } else { "garden" });
    let mut target = None;
    read.query::<(&Gardener, &Transform)>()
        .for_each(|(_, t)| target = Some(t.0.translation));
    let feet = target.unwrap_or(Vec3::ZERO);
    let size = f32::from(read.resource::<Plots>().size);
    let (eye, aim) = if overview {
        let middle = v((size - 1.0) * TILE / 2.0, 0.0, -(size - 1.0) * TILE / 2.0);
        let reach = size * TILE + 4.0;
        (
            middle
                + v(
                    0.0,
                    reach * framing.eye_height,
                    reach * framing.eye_distance,
                ),
            middle + v(0.0, framing.look_height, 0.0),
        )
    } else if style.closeup {
        (feet + v(0.0, 2.25, 3.6), feet + v(0.0, 0.85, 0.0))
    } else {
        (
            feet + v(0.0, framing.eye_height, framing.eye_distance),
            feet + v(0.0, framing.look_height, 0.0),
        )
    };
    let to = aim - eye;
    let pitch = atan2(to.y, Vec3::new(to.x, 0.0, to.z).length());
    let pose = Pose {
        translation: eye,
        rotation: Quat::from_axis_angle(Vec3::X, pitch),
        ..Pose::IDENTITY
    };
    (pose, feet, framing)
}

/// The view both hosts draw: the camera, SSAO, Bloom, look-specific colour
/// grading, and Filmic tone mapping.
pub fn view(read: &Read, view: &mut ViewTick) {
    let (pose, _, framing) = camera(read, view);
    let tone = view.look_row::<Tone>("default");
    let look = view_style(read).visual_look();
    view.camera(Camera::new(
        pose,
        Lens::perspective(framing.lens_angle, framing.near_plane),
    ));
    match look {
        VisualLook::ArtPass => {
            view.post(AmbientOcclusion::medium());
            view.post(tone.bloom);
            view.post(Grade {
                exposure: tone.exposure + 0.1,
                contrast: tone.contrast * 1.04,
                saturation: tone.saturation * 1.08,
                lift: tone.lift,
                gain: tone.gain,
            });
            view.post(ToneMap { curve: tone.curve });
        }
        VisualLook::GoldenHour => {
            view.post(AmbientOcclusion::medium());
            view.post(exact_game_post::Bloom {
                threshold: 0.72,
                intensity: 0.36,
                radius: 2.4,
            });
            view.post(Grade {
                exposure: tone.exposure + 0.25,
                contrast: tone.contrast * 1.08,
                saturation: tone.saturation * 1.22,
                lift: tone.lift + 0.015,
                gain: tone.gain * 1.05,
            });
            view.post(ToneMap { curve: tone.curve });
        }
        VisualLook::Storybook => {
            view.post(AmbientOcclusion::low());
            view.post(Outline {
                width: 1.0,
                colour: [28, 22, 18, 255],
                threshold: 0.008,
            });
            view.post(exact_game_post::Bloom {
                threshold: 0.82,
                intensity: 0.28,
                radius: 2.0,
            });
            view.post(Grade {
                exposure: tone.exposure + 0.18,
                contrast: tone.contrast * 1.06,
                saturation: tone.saturation * 1.28,
                lift: tone.lift + 0.02,
                gain: tone.gain,
            });
            view.post(ToneMap { curve: tone.curve });
        }
        VisualLook::Classic => {
            view.post(tone.bloom);
            view.post(Grade {
                exposure: tone.exposure,
                contrast: tone.contrast,
                saturation: tone.saturation,
                lift: tone.lift,
                gain: tone.gain,
            });
            view.post(ToneMap { curve: tone.curve });
        }
    }
}

#[cfg(all(test, debug_assertions))]
mod growth_offsets {
    use super::step_offset;

    fn first_mismatch(offset: impl Fn(u64, u64) -> u64) -> Option<(u64, u64, u64)> {
        let spans = (1..=512).chain(
            [1 << 20, 1 << 24, 1 << 27]
                .into_iter()
                .flat_map(|cut| cut - 8..=cut + 8),
        );
        for span in spans {
            let drawn = |tick: u64| (tick as f32 / span as f32 * 32.0).floor() as u64;
            for step in 1..=32 {
                let at = offset(span, step);
                if drawn(at - 1) >= step || drawn(at) < step {
                    return Some((span, step, at));
                }
            }
        }
        None
    }

    #[test]
    fn each_offset_is_the_first_tick_of_the_float_step() {
        assert_eq!(first_mismatch(step_offset), None);
        let integer = first_mismatch(|span, step| (span * step).div_ceil(32));
        assert!(integer.is_some(), "integer rounding passed every long span");
    }
}
