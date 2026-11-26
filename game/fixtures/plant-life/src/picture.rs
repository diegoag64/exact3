//! The garden's picture: lit solids from saved causes, a sun that crosses the day
//! the clock gives, and a camera that follows the gardener or overlooks the garden.
//!
//! - Each plant and fruit is drawn by its own scope, which reruns when it changes.
//!   While growth is drawn smoothly, the scope of a thing still growing reads the
//!   tick, so it reruns every tick: its work is the things growing, and a growth's
//!   looks change at most 32 times. Drawn by stage, a garden at rest redraws nothing.
//! - The gardener's scope draws them and the outline of the plot underfoot.
//! - The sky's scope reads the tick, so it reruns every tick.

use crate::balance::{self, crop};
use crate::drawn::{shown, Shown};
use crate::farm::Plots;
use crate::garden::{
    fruit_offset, plant_anchor, tile_center, Fruit, Plant, Sky, Weather, MATURE, TILE,
};
use crate::gardener::{Gardener, Gesture};
use crate::hud::{self, Tended, BARREL};
use crate::look::{self, rgb, v, Held, Part, BALL, CUBE, PLANE, ROD};
use crate::schedule::GardenClock;
use exact_game_3d::{Environment, Fill, Fog, Sun};
use exact_game_audio::{BusId, Voice};
use exact_game_core::math::{atan2, sin_cos, Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_post::{Grade, ToneCurve, ToneMap, ViewPost};
use exact_game_render_core::Place;

/// Growth is redrawn in this many steps from start to end.
const STEPS: f32 = 32.0;

/// An instance key: the part of an owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
struct PartOf {
    owner: Entity,
    part: u8,
}

fn draw(out: &mut Out<'_>, owner: Entity, frame: Pose, parts: &[Part]) {
    for (n, part) in parts.iter().enumerate() {
        let key = PartOf {
            owner,
            part: n as u8,
        };
        out.instance(&key)
            .look(Place(part.placed(frame)))
            .look(part.solid());
    }
}

fn at(p: Vec3) -> Pose {
    Pose {
        translation: p,
        ..Pose::IDENTITY
    }
}

fn stepped(fraction: f32) -> f32 {
    (fraction.clamp(0.0, 1.0) * STEPS).floor() / STEPS
}

fn fraction(now: u64, since: u64, until: u64) -> f32 {
    if until <= since {
        return 1.0;
    }
    (now.saturating_sub(since)) as f32 / (until - since) as f32
}

fn plant_parts(p: &Plant, grown: f32) -> Vec<Part> {
    look::plant(p.kind, p.stage, grown, p.watered)
}

fn fruit_frame(read: &Read, e: Entity, f: &Fruit) -> Pose {
    let anchor = read
        .get::<Plant>(f.plant)
        .map(|p| plant_anchor(p.tile) + fruit_offset(f.kind, f.slot));
    let world = read.get::<WorldPose>(e).map(|p| p.0.translation);
    at(world.or(anchor).unwrap_or(Vec3::ZERO))
}

/// Every look of the picture.
pub fn present(read: &Read, present: &mut Present) {
    scenery(read, present);
    sky(read, present);
    // How far a growth from `since` to `until` has come, in its steps, read against the clock.
    let grown = |out: &mut Out<'_>, since, until| {
        let now = read.tick().0 + out.resource::<GardenClock>(read).away;
        stepped(fraction(now, since, until))
    };
    present.each::<Plant>(read, |e, p, out| {
        let grown = if p.stage < MATURE && shown(read).smooth {
            grown(out, p.planted, p.planted + p.grow)
        } else {
            f32::from(p.stage) / f32::from(MATURE)
        };
        draw(out, e, at(plant_anchor(p.tile)), &plant_parts(p, grown));
    });
    present.each::<Fruit>(read, |e, f, out| {
        let ripened = if !f.ripe && shown(read).smooth {
            grown(out, f.set_at, f.ripe_at)
        } else {
            0.5
        };
        let size = exact_game_core::math::sqrt(f.weight / crop(f.kind).weight);
        let part = look::fruit(f.kind, f.ripe, f.muts, size, ripened);
        draw(out, e, fruit_frame(read, e, f), &[part]);
    });
    present.each::<Gardener>(read, |e, g, out| {
        let feet = read.require::<Transform>(e).0.translation;
        let (reach, held) = if g.gesture == Gesture::None {
            (0.0, Held::Nothing)
        } else {
            let t = fraction(read.tick().0, g.began.0, g.began.0 + g.gesture.ticks());
            let (reach, _) = sin_cos(stepped(t) * core::f32::consts::PI);
            let held = match g.gesture {
                Gesture::Water | Gesture::Refill => Held::Can,
                Gesture::Feed => Held::Pouch,
                Gesture::Plant => Held::Seed,
                Gesture::Harvest | Gesture::None => Held::Nothing,
            };
            (reach, held)
        };
        let frame = Pose {
            translation: feet,
            rotation: Quat::from_axis_angle(Vec3::Y, g.heading),
            ..Pose::IDENTITY
        };
        let mut parts = look::gardener(g.stride, g.pace, reach, held);
        let care = hud::care(read, feet);
        if let Some((tile, tended)) = care.plot {
            let colour = match tended {
                Tended::Empty => rgb(80, 220, 230),
                Tended::Growing => rgb(240, 180, 50),
                Tended::Watered => rgb(70, 130, 240),
                Tended::Fed => rgb(170, 90, 220),
                Tended::Ripe => rgb(80, 220, 90),
            };
            // The outline in the gardener's frame: their frame undone, then the plot's edges.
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
                parts.push(edge);
            }
        }
        draw(out, e, frame, &parts);
    });
}

fn scenery(read: &Read, present: &mut Present) {
    present.global(|out| {
        let size = out.resource::<Plots>(read).size;
        let span = f32::from(size) * TILE;
        let half = (f32::from(size) - 1.0) * TILE / 2.0;
        let middle = v(half, 0.0, -half);
        let part = |shape, colour, at, size| Part::scenery(shape, colour).at(at, size);
        let meadow = v(4.0 * span + 80.0, 1.0, 4.0 * span + 80.0);
        let (slab, blue, rim) = (rgb(110, 78, 50), rgb(50, 100, 190), rgb(70, 140, 220));
        let mut parts = vec![
            part(PLANE, rgb(95, 150, 70), v(0.0, -0.06, 0.0), meadow),
            part(CUBE, slab, middle - v(0.0, 0.05, 0.0), v(span, 0.1, span)),
            part(ROD, blue, BARREL + v(0.0, 0.45, 0.0), v(0.8, 0.9, 0.8)),
            part(ROD, rim, BARREL + v(0.0, 0.9, 0.0), v(0.7, 0.02, 0.7)),
        ];
        // The seed stall, west of the plots: a counter, posts and a striped roof.
        let stall = v(-5.0, 0.0, -3.0);
        let (counter, post) = (rgb(150, 105, 60), rgb(120, 85, 50));
        let counter = part(CUBE, counter, stall + v(0.0, 0.5, 0.0), v(1.0, 1.0, 2.2));
        parts.push(counter);
        for (x, z) in [(-0.5, -1.1), (-0.5, 1.1), (0.5, -1.1), (0.5, 1.1)] {
            parts.push(part(ROD, post, stall + v(x, 1.1, z), v(0.1, 2.2, 0.1)));
        }
        let (red, white) = (rgb(210, 50, 50), rgb(240, 235, 225));
        for (n, colour) in [red, white, red].into_iter().enumerate() {
            let at = stall + v(0.0, 2.25, -0.8 + 0.8 * n as f32);
            parts.push(part(CUBE, colour, at, v(1.4, 0.1, 0.8)));
        }
        for n in 0..4 {
            let at = stall + v(-0.2, 1.08, -0.75 + 0.5 * n as f32);
            parts.push(part(BALL, look::fruit_colour(n * 3), at, Vec3::splat(0.22)));
        }
        // The fence at the bounds the gardener walks within.
        let posts = (size / 2).clamp(3, 32);
        for side in 0..4 {
            let (sin, cos) = sin_cos(side as f32 * core::f32::consts::FRAC_PI_2);
            let along = v(cos, 0.0, sin);
            let out_of = v(-sin, 0.0, cos) * span;
            for height in [0.45, 0.85] {
                let at = out_of + v(0.0, height, 0.0);
                let mut rail = part(CUBE, rgb(225, 215, 195), at, v(2.0 * span, 0.08, 0.05));
                rail.pose.rotation = Quat::from_axis_angle(Vec3::Y, -atan2(along.z, along.x));
                parts.push(rail);
            }
            for n in 0..posts {
                let t = -1.0 + 2.0 * n as f32 / f32::from(posts);
                let at = out_of + along * (t * span) + v(0.0, 0.55, 0.0);
                parts.push(part(CUBE, rgb(235, 225, 205), at, v(0.12, 1.1, 0.12)));
            }
        }
        for (n, part) in parts.iter().enumerate() {
            out.instance(&(n as u32))
                .look(Place(part.pose))
                .look(part.solid());
        }
    });
}

/// The time of day as the clock's look gives it, a fraction of a day from sunrise.
fn day(now: u64) -> f32 {
    let day = balance::seconds(balance::DAY_S);
    ((now % day + day / 12) % day) as f32 / day as f32
}

fn sky(read: &Read, present: &mut Present) {
    present.global(|out| {
        let now = read.tick().0 + out.resource::<GardenClock>(read).away;
        let sky = out.resource::<Weather>(read).sky;
        // A step of a 3,600th of a day: about every five ticks.
        let d = (day(now) * 3600.0).floor() / 3600.0;
        let (sin, cos) = sin_cos(d * core::f32::consts::TAU);
        let up = sin.max(0.0);
        let overcast = match sky {
            Sky::Clear => 1.0,
            Sky::Rain | Sky::Snow => 0.4,
            Sky::Storm => 0.25,
        };
        let daylight = (up * 4.0).min(1.0);
        let towards_sun = Vec3::new(cos, sin, 0.35);
        let sun = if sin > -0.05 {
            Sun::new(-towards_sun, 3.4 * daylight * overcast + 0.01)
                .colour([1.0, 0.85 + 0.15 * daylight, 0.7 + 0.3 * daylight])
                .shadows(true)
        } else {
            Sun::new(Vec3::new(cos, sin, -0.35), 0.25)
                .colour([0.6, 0.7, 1.0])
                .shadows(true)
        };
        out.instance("sun").look(sun);
        // Rain, snow and storms are heard while they last.
        if sky != Sky::Clear {
            let gain = if sky == Sky::Storm { 0.2 } else { 0.1 };
            out.instance("weather").look(
                Voice::new(crate::host::RAIN)
                    .bus(BusId::named("effects"))
                    .gain(gain),
            );
        }
        out.instance("fill").look(Fill {
            colour: [0.75, 0.85, 1.0],
            ..Fill::new(
                Vec3::new(0.5, -0.6, -0.6),
                0.25 + 0.45 * daylight * overcast,
            )
        });
        let k = 0.04 + 0.86 * daylight * (0.5 + 0.5 * overcast);
        let grey = 1.0 - overcast;
        let blend =
            |clear: [f32; 3], cloud: f32| clear.map(|c| (c * (1.0 - grey) + cloud * grey) * k);
        out.instance("sky").look(Environment {
            zenith: blend([0.22, 0.38, 0.75], 0.45),
            horizon: blend([0.7, 0.76, 0.84], 0.6),
            ground: blend([0.3, 0.27, 0.2], 0.25),
            sun_disc: if sin > 0.0 { 0.03 } else { 0.0 },
            ambient: 1.0,
            fog: Fog {
                density: 0.004 + 0.01 * grey,
                falloff: 0.05,
                base: 0.0,
            },
        });
    });
}

/// The camera's pose: behind and above the gardener, or over the whole garden
/// while the overview is chosen; and where the gardener stands.
pub fn camera(read: &Read) -> (Pose, Vec3) {
    let Shown { overview, .. } = shown(read);
    let mut target = None;
    read.query::<(&Gardener, &Transform)>()
        .for_each(|(_, t)| target = Some(t.0.translation));
    let feet = target.unwrap_or(Vec3::ZERO);
    let size = f32::from(read.resource::<Plots>().size);
    let (eye, aim) = if overview {
        let middle = v((size - 1.0) * TILE / 2.0, 0.0, -(size - 1.0) * TILE / 2.0);
        let reach = size * TILE + 4.0;
        (middle + v(0.0, reach * 0.95, reach * 0.75), middle)
    } else {
        (feet + v(0.0, 6.0, 7.5), feet + v(0.0, 0.8, 0.0))
    };
    let to = aim - eye;
    let pitch = atan2(to.y, Vec3::new(to.x, 0.0, to.z).length());
    let pose = Pose {
        translation: eye,
        rotation: Quat::from_axis_angle(Vec3::X, pitch),
        ..Pose::IDENTITY
    };
    (pose, feet)
}

/// The view both hosts draw: the camera, exposed and tone-mapped.
pub fn view(read: &Read, view: &mut ViewTick) {
    view.camera(Camera::new(camera(read).0, Lens::perspective(0.9, 0.1)));
    view.post(Grade::default());
    view.post(ToneMap {
        curve: ToneCurve::Filmic,
    });
}
