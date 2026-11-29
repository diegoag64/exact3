//! Plants, their fruit, the backpack's fruit and the weather: what grows, ripens,
//! is watered, fed and picked. Every visit is bounded by one plant's slots; nothing
//! here walks the garden.

use crate::balance::{self, crop, seconds, MAX_SLOTS};
use crate::schedule::{self, below, Event, Schedule};
use crate::{Placement, Seeded};
use exact_game_core::math::{sin_cos, Vec3};
use exact_game_core::{Data, Entity, Transform, World};

/// Metres between tile centres.
pub const TILE: f32 = 2.0;
/// The stage of a mature plant, which bears fruit.
pub const MATURE: u8 = 4;

/// A planted seed. `stage` counts to [`MATURE`].
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Plant {
    pub kind: u8,
    pub tile: [u16; 2],
    /// The effective planting time and growth span, in garden ticks: watering moves
    /// the start forward and shortens the span, so its progress is kept.
    #[data(unit = "ticks")]
    pub planted: u64,
    #[data(unit = "ticks")]
    pub grow: u64,
    pub stage: u8,
    pub watered: bool,
    /// Fed while growing: its first fruit weighs more.
    pub fed: bool,
    pub fruits: [Option<Entity>; MAX_SLOTS],
}

impl Plant {
    /// The garden tick at which the plant reaches its next stage.
    pub fn next_stage(&self) -> u64 {
        self.planted + self.grow * u64::from(self.stage + 1) / u64::from(MATURE)
    }
}

/// A fruit on a plant, unripe until `ripe_at`. Its weight, in kilograms and never
/// rounded, and its mutations are rolled as it ripens.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Fruit {
    pub kind: u8,
    pub plant: Entity,
    pub slot: u8,
    #[data(unit = "ticks")]
    pub set_at: u64,
    #[data(unit = "ticks")]
    pub ripe_at: u64,
    pub ripe: bool,
    pub watered: bool,
    pub fed: bool,
    pub weight: f32,
    pub muts: u8,
}

/// A harvested fruit in the backpack, its weight in kilograms as it ripened.
/// `serial` counts harvests, so the backpack's order is the order it was filled.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Bagged {
    pub serial: u32,
    pub kind: u8,
    pub weight: f32,
    pub muts: u8,
    pub fed: bool,
}

impl Bagged {
    pub fn value(&self) -> u64 {
        balance::value(self.kind, self.weight, self.muts)
    }
}

/// Counts a HUD reads without walking the garden.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Census {
    pub plants: u32,
    pub fruit: u32,
    pub ripe: u32,
    pub mutated: u32,
}

/// The sky.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Sky {
    #[default]
    Clear,
    Rain,
    Snow,
    Storm,
}

/// The weather, until when it holds, and how often it has changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Weather {
    pub sky: Sky,
    #[data(unit = "ticks")]
    pub until: u64,
    pub changes: u32,
}

/// The centre of a tile. Tiles run east along +x and north along −z.
pub fn tile_center(tile: [u16; 2]) -> Vec3 {
    Vec3::new(f32::from(tile[0]) * TILE, 0.0, -f32::from(tile[1]) * TILE)
}

/// Where a plant stands: beside its tile's centre, so the gardener stands clear of it.
pub fn plant_anchor(tile: [u16; 2]) -> Vec3 {
    tile_center(tile) + Vec3::new(0.65, 0.0, -0.35)
}

/// Where a fruit hangs from its plant's anchor.
pub fn fruit_offset(kind: u8, slot: u8) -> Vec3 {
    let c = crop(kind);
    if c.slots == 1 {
        return Vec3::new(0.0, c.height, 0.0);
    }
    let turn = f32::from(slot) / f32::from(c.slots) * core::f32::consts::TAU;
    let (sin, cos) = sin_cos(turn);
    let y = c.height * (0.55 + 0.2 * f32::from(slot % 3));
    Vec3::new(cos * 0.42, y, sin * 0.42)
}

fn placed(position: Vec3) -> Transform {
    let mut t = Transform::default();
    t.0.translation = position;
    t
}

/// Plants a seed of `kind` on a tile at garden tick `now` and schedules its first stage.
pub fn plant(w: &mut World, kind: u8, tile: [u16; 2], now: u64) -> Entity {
    let c = crop(kind);
    let p = Plant {
        kind,
        tile,
        planted: now,
        grow: seconds(u64::from(c.grow_s)),
        stage: 0,
        watered: false,
        fed: false,
        fruits: [None; MAX_SLOTS],
    };
    let e = w.spawn((p, placed(plant_anchor(tile))));
    w.resource_mut::<Schedule>()
        .push(p.next_stage(), Event::Grow(e));
    w.resource_mut::<Census>().plants += 1;
    e
}

/// A stage is due: only the plant's current deadline advances it, so the event
/// that watering made obsolete changes nothing.
pub fn grow(w: &mut World, seeded: Seeded, e: Entity, at: u64) {
    let Some(mut p) = w.get::<Plant>(e).map(|p| *p) else {
        return;
    };
    let current = p.stage < MATURE && at == p.next_stage();
    if !current && seeded != Seeded::ObsoleteGrows {
        return;
    }
    p.stage = (p.stage + 1).min(MATURE);
    if p.stage < MATURE {
        *w.require_mut::<Plant>(e) = p;
        w.resource_mut::<Schedule>()
            .push(p.next_stage(), Event::Grow(e));
        return;
    }
    let placement = w.resource::<crate::Rules>().placement;
    let slots = crop(p.kind).slots;
    for slot in 0..slots {
        bear_with(w, seeded, e, &mut p, placement, slot, at);
    }
    p.fed = false;
    *w.require_mut::<Plant>(e) = p;
}

/// Sets an unripe fruit in a plant's slot and schedules its ripening; a
/// single-harvest crop's fruit ripens as it appears.
pub fn bear(w: &mut World, seeded: Seeded, plant: Entity, slot: u8, at: u64) -> Entity {
    let mut p = *w.require::<Plant>(plant);
    let placement = w.resource::<crate::Rules>().placement;
    let e = bear_with(w, seeded, plant, &mut p, placement, slot, at);
    w.require_mut::<Plant>(plant).fruits[slot as usize] = Some(e);
    e
}

fn bear_with(
    w: &mut World,
    seeded: Seeded,
    plant: Entity,
    p: &mut Plant,
    placement: Placement,
    slot: u8,
    at: u64,
) -> Entity {
    let c = crop(p.kind);
    let ripe_at = at + seconds(u64::from(c.fruit_s));
    let fruit = Fruit {
        kind: p.kind,
        plant,
        slot,
        set_at: at,
        ripe_at,
        ripe: false,
        watered: false,
        fed: p.fed,
        weight: c.weight,
        muts: 0,
    };
    let offset = fruit_offset(p.kind, slot);
    let e = match placement {
        Placement::World => w.spawn((fruit, placed(plant_anchor(p.tile) + offset))),
        Placement::Child => {
            let e = w.spawn((fruit, placed(offset)));
            w.set_parent(e, Some(plant))
                .expect("a fruit's plant is alive and is no child of the fruit");
            e
        }
    };
    p.fruits[slot as usize] = Some(e);
    w.resource_mut::<Census>().fruit += 1;
    if ripe_at <= at {
        ripen(w, seeded, e, at);
    } else {
        w.resource_mut::<Schedule>().push(ripe_at, Event::Ripen(e));
    }
    e
}

/// A ripening is due; it ripens the fruit only if this is still its deadline.
pub fn ripen_due(w: &mut World, seeded: Seeded, e: Entity, at: u64) -> bool {
    let due = w
        .get::<Fruit>(e)
        .is_some_and(|f| !f.ripe && f.ripe_at == at);
    if due {
        ripen(w, seeded, e, at);
    }
    due
}

/// Rolls a ripening fruit's weight and mutations against the weather now. Each
/// draw is addressed by the fruit and the garden tick, so feeding, which only
/// multiplies the weight, rerolls nothing. The weight is the base times the draw,
/// then times a giant's and a fed fruit's multiplier: `f32` multiplications of the
/// draw's millionths, divided once, and nothing rounded.
fn ripen(w: &mut World, seeded: Seeded, e: Entity, at: u64) {
    use balance::*;
    let sky = w.resource::<Weather>().sky;
    let mut f = *w.require::<Fruit>(e);
    let key = schedule::key(e);
    let odds =
        |purpose: &str, below_this: u64| below(w, seeded, purpose, key, at, MILLION) < below_this;
    let variant = below(w, seeded, "plant-life.ripen.variant", key, at, MILLION);
    let mut muts = if variant < RAINBOW_BELOW {
        RAINBOW
    } else if variant < GOLD_BELOW {
        GOLD
    } else {
        0
    };
    match sky {
        Sky::Clear => {}
        Sky::Rain => {
            muts |= if odds("plant-life.ripen.wet", RAIN_WET) {
                WET
            } else {
                0
            }
        }
        Sky::Snow => {
            if odds("plant-life.ripen.chilled", SNOW_CHILLED) {
                muts |= CHILLED;
            } else if odds("plant-life.ripen.frozen", SNOW_FROZEN) {
                muts |= FROZEN;
            }
        }
        Sky::Storm => {
            muts |= if odds("plant-life.ripen.wet", STORM_WET) {
                WET
            } else {
                0
            };
            muts |= if odds("plant-life.ripen.shocked", STORM_SHOCKED) {
                SHOCKED
            } else {
                0
            };
        }
    }
    let spread = below(w, seeded, "plant-life.ripen.weight", key, at, WEIGHT_SPAN);
    let draw = (WEIGHT_LOW + spread) as f32 / MILLION as f32;
    let mut weight = crop(f.kind).weight * draw;
    if odds("plant-life.ripen.giant", GIANT) {
        weight *= GIANT_WEIGHT;
    }
    if f.fed {
        weight *= FED_WEIGHT;
    }
    if f.fed && seeded == Seeded::FeedRerolls {
        weight = f32::from_bits(weight.to_bits() + 1);
    }
    f.ripe = true;
    f.muts = muts;
    f.weight = weight;
    *w.require_mut::<Fruit>(e) = f;
    let mut census = w.resource_mut::<Census>();
    census.ripe += 1;
    census.mutated += u32::from(muts != 0);
}

/// The fruit a plant carries now.
pub fn fruits_of<'w>(w: &'w World, plant: &Plant) -> impl Iterator<Item = (Entity, Fruit)> + 'w {
    let slots = plant.fruits;
    slots
        .into_iter()
        .flatten()
        .filter_map(move |e| w.get::<Fruit>(e).map(|f| (e, *f)))
}

/// Whether a dose of water does anything here: a growing plant not yet watered,
/// or unripe fruit not yet watered.
pub fn needs_water(plant: &Plant, mut fruits: impl Iterator<Item = Fruit>) -> bool {
    if plant.stage < MATURE {
        !plant.watered
    } else {
        fruits.any(|f| !f.ripe && !f.watered)
    }
}

/// Whether a dose of plant food does anything here.
pub fn needs_feed(plant: &Plant, mut fruits: impl Iterator<Item = Fruit>) -> bool {
    if plant.stage < MATURE {
        !plant.fed
    } else {
        fruits.any(|f| !f.ripe && !f.fed)
    }
}

/// Whether the plant or any fruit on it carries plant food.
pub fn is_fed(plant: &Plant, mut fruits: impl Iterator<Item = Fruit>) -> bool {
    plant.fed || fruits.any(|f| f.fed)
}

/// Waters a plant: a growing plant keeps its progress and its remaining time falls
/// by a quarter; each unripe fruit's remaining wait falls by a quarter. It schedules
/// the nearer deadline; the old one finds itself obsolete.
///
/// Garden time is ticks, and each quarter is taken of ticks, rounded down, where a
/// clock of milliseconds rounds a millisecond: a deadline can fall a tick earlier
/// than the same rule in milliseconds would put it. A carrot watered as it is
/// planted reaches its next stage 112 ticks later, where milliseconds put it at
/// 3,750 ms, which the 113th tick reaches.
pub fn water(w: &mut World, plant: Entity, now: u64) {
    let mut p = *w.require::<Plant>(plant);
    if p.stage < MATURE {
        p.watered = true;
        p.planted += now.saturating_sub(p.planted) / 4;
        p.grow = p.grow * 3 / 4;
        *w.require_mut::<Plant>(plant) = p;
        w.resource_mut::<Schedule>()
            .push(p.next_stage(), Event::Grow(plant));
        return;
    }
    let fruits: Vec<_> = fruits_of(w, &p).collect();
    for (e, mut f) in fruits {
        if f.ripe || f.watered {
            continue;
        }
        let span = (f.ripe_at - f.set_at) * 3 / 4;
        f.set_at += now.saturating_sub(f.set_at) / 4;
        f.ripe_at = f.set_at + span;
        f.watered = true;
        *w.require_mut::<Fruit>(e) = f;
        w.resource_mut::<Schedule>()
            .push(f.ripe_at, Event::Ripen(e));
    }
}

/// Feeds a plant: a growing plant's first fruit, or its unripe fruit, will weigh more.
pub fn feed(w: &mut World, plant: Entity) {
    let p = *w.require::<Plant>(plant);
    if p.stage < MATURE {
        w.require_mut::<Plant>(plant).fed = true;
        return;
    }
    let fruits: Vec<_> = fruits_of(w, &p).collect();
    for (e, f) in fruits {
        if !f.ripe {
            w.require_mut::<Fruit>(e).fed = true;
        }
    }
}

/// Picks a ripe fruit: it leaves its slot, which bears again on a crop that regrows,
/// and a single-harvest plant is removed. Returns what goes into the backpack.
pub fn pick(w: &mut World, seeded: Seeded, fruit: Entity, now: u64) -> Option<Fruit> {
    let f = w.get::<Fruit>(fruit).map(|f| *f).filter(|f| f.ripe)?;
    w.despawn(fruit);
    {
        let mut census = w.resource_mut::<Census>();
        census.fruit -= 1;
        census.ripe -= 1;
        census.mutated -= u32::from(f.muts != 0);
    }
    if w.get::<Plant>(f.plant).is_some() {
        w.require_mut::<Plant>(f.plant).fruits[f.slot as usize] = None;
        if crop(f.kind).regrows() {
            bear(w, seeded, f.plant, f.slot, now);
        } else {
            remove_plant(w, f.plant);
        }
    }
    Some(f)
}

/// Removes a plant, its fruit and its claim on its tile.
pub fn remove_plant(w: &mut World, plant: Entity) {
    let Some(p) = w.get::<Plant>(plant).map(|p| *p) else {
        return;
    };
    let fruits: Vec<_> = fruits_of(w, &p).collect();
    for (e, f) in fruits {
        w.despawn(e);
        let mut census = w.resource_mut::<Census>();
        census.fruit -= 1;
        census.ripe -= u32::from(f.ripe);
        census.mutated -= u32::from(f.ripe && f.muts != 0);
    }
    crate::farm::clear_tile(w, p.tile);
    w.despawn(plant);
    w.resource_mut::<Census>().plants -= 1;
}

/// The weather changes: a clear sky turns to rain, snow or a storm for one to two
/// minutes, and any other turns clear for three to seven.
pub fn change_weather(w: &mut World, seeded: Seeded, at: u64) {
    use balance::*;
    let weather = *w.resource::<Weather>();
    let key = u64::from(weather.changes);
    let between = |purpose: &str, span: [u64; 2]| {
        span[0] + below(w, seeded, purpose, key, at, span[1] - span[0] + 1)
    };
    let (sky, length) = if weather.sky == Sky::Clear {
        let roll = below(w, seeded, "plant-life.weather.sky", key, at, MILLION);
        let sky = if roll < RAIN_BELOW {
            Sky::Rain
        } else if roll < SNOW_BELOW {
            Sky::Snow
        } else {
            Sky::Storm
        };
        (sky, between("plant-life.weather.stormy", STORMY_S))
    } else {
        (Sky::Clear, between("plant-life.weather.clear", CLEAR_S))
    };
    let until = at + seconds(length);
    *w.resource_mut::<Weather>() = Weather {
        sky,
        until,
        changes: weather.changes + 1,
    };
    w.resource_mut::<Schedule>().push(until, Event::Weather);
}

/// The first weather's arrival, three to seven clear minutes after the garden begins.
pub fn first_weather(w: &mut World, seeded: Seeded) {
    let span = balance::CLEAR_S;
    let length = span[0]
        + below(
            w,
            seeded,
            "plant-life.weather.first",
            0,
            0,
            span[1] - span[0] + 1,
        );
    let until = seconds(length);
    w.resource_mut::<Weather>().until = until;
    w.resource_mut::<Schedule>().push(until, Event::Weather);
}
