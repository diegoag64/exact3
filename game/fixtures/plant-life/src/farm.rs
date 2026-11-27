//! The gardener's farm: the wallet, the can and the pouch, the seeds in hand, the
//! backpack's totals, the plots, the shop, and every command a player gives.

use crate::balance::{self, crop, seconds, KINDS};
use crate::garden::{self, fruits_of, Bagged, Census, Fruit, Plant};
use crate::gardener::{self, Gardener, Gesture};
use crate::hud::{self, Note, What};
use crate::paged::Tiles;
use crate::schedule::{self, below, now, Event, Schedule};
use crate::{Command, Seeded, NOTE, PICKED};
use exact_game_core::data::decimal;
use exact_game_core::{Data, Entity, PagedDifference, PagedResource, World};

/// The gardener's purse, tools, seeds and backpack totals.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Farm {
    pub coins: u64,
    /// Doses in the watering can and in the plant-food pouch.
    pub water: u8,
    pub food: u8,
    /// Seeds in hand, by crop kind, and the kind held.
    pub seeds: [u32; KINDS],
    pub held: Option<u8>,
    pub harvested: u64,
    pub earned: u64,
    /// The next market order; also the saved receipt of each bonus paid.
    pub orders: u32,
    /// The backpack: how many fruit, their whole value, how many of each kind, and
    /// the next fruit's serial.
    pub bag: u32,
    pub bag_value: u64,
    pub bag_kinds: [u32; KINDS],
    pub serial: u32,
}

impl Default for Farm {
    fn default() -> Self {
        Farm::new()
    }
}

impl Farm {
    pub fn new() -> Self {
        let mut seeds = [0; KINDS];
        seeds[0] = 1;
        Farm {
            coins: balance::START_COINS,
            water: balance::WATER,
            food: 0,
            seeds,
            held: Some(0),
            harvested: 0,
            earned: 0,
            orders: 0,
            bag: 0,
            bag_value: 0,
            bag_kinds: [0; KINDS],
            serial: 0,
        }
    }
}

/// The garden's side, in tiles, and the plant on each occupied tile, keyed by
/// `z × MAX_SIZE + x`.
#[derive(Clone, Default, PartialEq, Data)]
pub struct Plots {
    pub size: u16,
    pub tiles: Tiles,
}

impl Plots {
    pub fn key(tile: [u16; 2]) -> u32 {
        u32::from(tile[1]) * u32::from(balance::MAX_SIZE) + u32::from(tile[0])
    }

    pub fn inside(&self, tile: [u16; 2]) -> bool {
        tile[0] < self.size && tile[1] < self.size
    }

    /// The plant on a tile.
    pub fn at(&self, tile: [u16; 2]) -> Option<Entity> {
        self.inside(tile)
            .then(|| self.tiles.get(&Plots::key(tile)).copied())
            .flatten()
    }

    /// Whether every tile holds a plant.
    pub fn full(&self) -> bool {
        self.tiles.len() >= usize::from(self.size) * usize::from(self.size)
    }
}

impl PagedResource for Plots {
    fn paged_hash(&self, cached: bool) -> u64 {
        self.tiles.digest(cached) ^ u64::from(self.size).wrapping_mul(0x9e37_79b9_7f4a_7c15)
    }

    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        if self.size != other.size {
            return Some(PagedDifference {
                field: vec![0],
                a: decimal(self.size.into()),
                b: decimal(other.size.into()),
            });
        }
        self.tiles.first_difference(&other.tiles, vec![1])
    }
}

/// The seed shop: stock by kind, when it next restocks, and how often it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Shop {
    pub stock: [u32; KINDS],
    #[data(unit = "ticks")]
    pub next: u64,
    pub restocks: u32,
}

pub fn clear_tile(w: &World, tile: [u16; 2]) {
    w.resource_mut::<Plots>().tiles.remove(&Plots::key(tile));
}

/// The shop restocks: each seed appears by its chance, rarer seeds less often, and
/// the market's current request always has one at its ordinary price.
pub fn restock(w: &mut World, seeded: Seeded, at: u64) {
    let mut stock = [0; KINDS];
    for (kind, c) in balance::CROPS.iter().enumerate() {
        let key = kind as u64;
        if below(w, seeded, "plant-life.shop.appear", key, at, 1000) < u64::from(c.appear) {
            stock[kind] = 1 + below(
                w,
                seeded,
                "plant-life.shop.stock",
                key,
                at,
                u64::from(c.max_stock),
            ) as u32;
        }
    }
    if let Some((kind, _, _)) = balance::order(w.resource::<Farm>().orders) {
        stock[kind as usize] = stock[kind as usize].max(1);
    }
    let next = at + seconds(balance::RESTOCK_S);
    let restocks = w.resource::<Shop>().restocks + 1;
    *w.resource_mut::<Shop>() = Shop {
        stock,
        next,
        restocks,
    };
    w.resource_mut::<Schedule>().push(next, Event::Restock);
}

fn note(w: &World, note: Note) {
    w.cue(NOTE, None, note);
}

fn done(w: &World, result: Result<Note, Note>) {
    note(w, result.unwrap_or_else(|why| why));
}

/// Applies one command, at once and in the order it arrived.
pub fn apply(w: &mut World, seeded: Seeded, command: Command) {
    let result = match command {
        Command::Act => act(w, seeded),
        Command::Water => water_here(w, seeded),
        Command::Refill => refill(w),
        Command::Feed => feed_here(w),
        Command::Buy(kind) => buy(w, kind),
        Command::Hold(kind) => hold(w, kind),
        Command::Sell(fruit) => sell(w, Some(fruit)),
        Command::SellAll => sell(w, None),
        Command::Compost(fruit) => compost(w, fruit),
        Command::Deliver => deliver(w),
        Command::HarvestAll => {
            Ok(Note::new(What::HarvestedAll).count(u64::from(harvest_all(w, seeded))))
        }
        Command::Expand => expand(w),
        Command::Away(ticks) => away(w, seeded, ticks),
        Command::Fill(n) => Ok(Note::new(What::Filled).count(u64::from(fill(w, n)))),
    };
    done(w, result);
}

fn known(kind: u8) -> Result<(), Note> {
    (usize::from(kind) < KINDS)
        .then_some(())
        .ok_or(Note::new(What::NoSuchSeed))
}

fn buy(w: &mut World, kind: u8) -> Result<Note, Note> {
    known(kind)?;
    let c = crop(kind);
    if w.resource::<Shop>().stock[kind as usize] == 0 {
        return Err(Note::new(What::OutOfStock).crop(kind));
    }
    if w.resource::<Farm>().coins < c.price {
        return Err(Note::new(What::Costs).crop(kind).coins(c.price));
    }
    w.resource_mut::<Shop>().stock[kind as usize] -= 1;
    let mut farm = w.resource_mut::<Farm>();
    farm.coins -= c.price;
    farm.seeds[kind as usize] += 1;
    farm.held = farm.held.or(Some(kind));
    Ok(Note::new(What::Bought).crop(kind).coins(c.price))
}

fn hold(w: &mut World, kind: u8) -> Result<Note, Note> {
    known(kind)?;
    let mut farm = w.resource_mut::<Farm>();
    if farm.seeds[kind as usize] == 0 {
        return Err(Note::new(What::NoSeeds).crop(kind));
    }
    farm.held = Some(kind);
    Ok(Note::new(What::Holding).crop(kind))
}

/// The plant on the gardener's tile, or the refusal that names where to stand.
fn plant_here(w: &World, stand: What) -> Result<Entity, Note> {
    gardener::tile(w)
        .and_then(|tile| w.resource::<Plots>().at(tile))
        .ok_or(Note::new(stand))
}

/// E on a tile: harvest what is ripe there, or plant the seed in hand.
fn act(w: &mut World, seeded: Seeded) -> Result<Note, Note> {
    let tile = gardener::tile(w).ok_or(Note::new(What::OffThePlots))?;
    let here = w.resource::<Plots>().at(tile);
    match here {
        Some(plant) => match harvest_plant(w, seeded, plant) {
            (_, None) => Err(Note::new(What::NothingRipe)),
            (n, Some(last)) => Ok(Note::new(What::Harvested)
                .count(u64::from(n))
                .fruit(&last)
                .coins(last.value())),
        },
        None => plant_held(w, tile),
    }
}

fn plant_held(w: &mut World, tile: [u16; 2]) -> Result<Note, Note> {
    let kind = w
        .resource::<Farm>()
        .held
        .ok_or(Note::new(What::NoSeedInHand))?;
    if w.resource::<Farm>().seeds[kind as usize] == 0 {
        return Err(Note::new(What::NoSeeds).crop(kind));
    }
    let e = garden::plant(w, kind, tile, now(w));
    w.resource_mut::<Plots>().tiles.insert(Plots::key(tile), e);
    let mut farm = w.resource_mut::<Farm>();
    farm.seeds[kind as usize] -= 1;
    if farm.seeds[kind as usize] == 0 {
        farm.held = (0..KINDS as u8).find(|&k| farm.seeds[k as usize] > 0);
    }
    drop(farm);
    gardener::gesture(w, Gesture::Plant, garden::plant_anchor(tile));
    w.cue(crate::PLANTED, Some(e), ());
    Ok(Note::new(What::Planted).crop(kind))
}

fn stow(w: &mut World, f: &Fruit) -> (Entity, Bagged) {
    let mut farm = w.resource_mut::<Farm>();
    let item = Bagged {
        serial: farm.serial,
        kind: f.kind,
        weight: f.weight,
        muts: f.muts,
        fed: f.fed,
    };
    farm.serial += 1;
    farm.harvested += 1;
    farm.bag += 1;
    farm.bag_value += item.value();
    farm.bag_kinds[f.kind as usize] += 1;
    drop(farm);
    (w.spawn((item,)), item)
}

/// Picks fruit into the backpack. A plant's harvest cues each fruit it picks, a
/// gesture for each; the whole garden's harvest is one note. A tick's cues are
/// numbered by a scan of those before them, so cueing every fruit of a garden
/// would cost the square of its harvest. Returns how many it picked, and the last.
fn harvest(
    w: &mut World,
    seeded: Seeded,
    fruits: Vec<Entity>,
    cued: bool,
) -> (u32, Option<Bagged>) {
    let now = now(w);
    let mut picked = 0;
    let mut last = None;
    for fruit in fruits {
        let at = w
            .get::<exact_game_core::WorldPose>(fruit)
            .map(|p| p.0.translation);
        if let Some(f) = garden::pick(w, seeded, fruit, now) {
            let (e, item) = stow(w, &f);
            if cued {
                w.cue(PICKED, Some(e), at.unwrap_or_default());
            }
            picked += 1;
            last = Some(item);
        }
    }
    (picked, last)
}

/// Harvests every ripe fruit on one plant: how many, and the last picked, which
/// its note names.
fn harvest_plant(w: &mut World, seeded: Seeded, plant: Entity) -> (u32, Option<Bagged>) {
    let p = *w.require::<Plant>(plant);
    let ripe: Vec<_> = fruits_of(w, &p)
        .filter(|(_, f)| f.ripe)
        .map(|(e, _)| e)
        .collect();
    if !ripe.is_empty() {
        gardener::gesture(w, Gesture::Harvest, garden::plant_anchor(p.tile));
    }
    harvest(w, seeded, ripe, true)
}

/// Harvests every ripe fruit in the garden, in entity order.
pub fn harvest_all(w: &mut World, seeded: Seeded) -> u32 {
    let mut ripe = Vec::new();
    w.query::<&Fruit>().for_each_entity(|e, f| {
        if f.ripe {
            ripe.push(e);
        }
    });
    harvest(w, seeded, ripe, false).0
}

fn unstow(w: &mut World, fruit: Entity) -> Option<Bagged> {
    let item = w.get::<Bagged>(fruit).map(|b| *b)?;
    w.despawn(fruit);
    let mut farm = w.resource_mut::<Farm>();
    farm.bag -= 1;
    farm.bag_value -= item.value();
    farm.bag_kinds[item.kind as usize] -= 1;
    Some(item)
}

/// Sells one fruit, or with `None` the whole backpack.
fn sell(w: &mut World, fruit: Option<Entity>) -> Result<Note, Note> {
    let total = match fruit {
        Some(fruit) => unstow(w, fruit).ok_or(Note::new(What::FruitGone))?.value(),
        None => {
            let mut all = Vec::new();
            w.query::<&Bagged>().for_each_entity(|e, _| all.push(e));
            all.into_iter()
                .filter_map(|e| unstow(w, e))
                .map(|b| b.value())
                .sum()
        }
    };
    let mut farm = w.resource_mut::<Farm>();
    farm.coins += total;
    farm.earned += total;
    Ok(Note::new(What::Sold).coins(total))
}

/// Composts exactly the chosen fruit into one dose of plant food; a fruit no longer
/// in the backpack or a full pouch spends nothing.
fn compost(w: &mut World, fruit: Entity) -> Result<Note, Note> {
    if w.resource::<Farm>().food >= balance::FOOD {
        return Err(Note::new(What::PouchFull));
    }
    let item = unstow(w, fruit).ok_or(Note::new(What::FruitGone))?;
    w.resource_mut::<Farm>().food += 1;
    Ok(Note::new(What::Composted).fruit(&item).coins(item.value()))
}

/// Delivers the market's whole current request, the earliest harvested first, and
/// keeps every other fruit. Each fruit pays its full value; the request adds its bonus.
fn deliver(w: &mut World) -> Result<Note, Note> {
    let farm = *w.resource::<Farm>();
    let (kind, count, bonus) = balance::order(farm.orders).ok_or(Note::new(What::OrdersDone))?;
    if farm.bag_kinds[kind as usize] < count {
        return Err(Note::new(What::Bring).crop(kind).count(u64::from(count)));
    }
    let mut chosen: Vec<(u32, Entity)> = Vec::new();
    w.query::<&Bagged>().for_each_entity(|e, b| {
        if b.kind != kind {
            return;
        }
        if chosen.len() < count as usize {
            chosen.push((b.serial, e));
        } else if let Some(latest) = chosen
            .iter_mut()
            .max_by_key(|c| c.0)
            .filter(|c| c.0 > b.serial)
        {
            *latest = (b.serial, e);
        }
    });
    let paid = bonus
        + chosen
            .into_iter()
            .filter_map(|(_, e)| unstow(w, e))
            .map(|b| b.value())
            .sum::<u64>();
    let mut farm = w.resource_mut::<Farm>();
    farm.orders += 1;
    farm.coins += paid;
    farm.earned += paid;
    let next = balance::order(farm.orders);
    drop(farm);
    // The introductory requests do not wait on a rare seed's stock roll: the shop
    // offers one at its ordinary price.
    if let Some((next, _, _)) = next {
        let mut shop = w.resource_mut::<Shop>();
        shop.stock[next as usize] = shop.stock[next as usize].max(1);
    }
    Ok(Note::new(What::Delivered)
        .crop(kind)
        .count(u64::from(count))
        .coins(paid)
        .bonus(bonus))
}

fn expand(w: &mut World) -> Result<Note, Note> {
    let size = w.resource::<Plots>().size;
    if size >= balance::MAX_SIZE {
        return Err(Note::new(What::MaxSize));
    }
    let cost = balance::expand_cost(size);
    if w.resource::<Farm>().coins < cost {
        return Err(Note::new(What::ExpandCosts).coins(cost));
    }
    w.resource_mut::<Farm>().coins -= cost;
    resize(w, size + balance::EXPAND_BY);
    Ok(Note::new(What::Expanded)
        .count(u64::from(size + balance::EXPAND_BY))
        .coins(cost))
}

/// Grows the garden to `size` tiles a side; every plant keeps its tile.
pub fn resize(w: &mut World, size: u16) {
    let size = size.min(balance::MAX_SIZE);
    if size > w.resource::<Plots>().size {
        w.resource_mut::<Plots>().size = size;
    }
}

/// Plants `n` free seeds, growing the garden to fit, and at most as many as the
/// largest garden has plots left: the stress row. Kinds cycle through the
/// catalogue so every growth path runs. Returns how many it planted.
pub fn fill(w: &mut World, n: u32) -> u32 {
    let plants = w.resource::<Census>().plants;
    let n = n.min(u32::from(balance::MAX_SIZE).pow(2).saturating_sub(plants));
    let mut need = 1u16;
    while u32::from(need) * u32::from(need) < plants + n && need < balance::MAX_SIZE {
        need += 1;
    }
    resize(w, need);
    let now = now(w);
    let size = w.resource::<Plots>().size;
    let mut planted = 0;
    'tiles: for z in 0..size {
        for x in 0..size {
            if planted == n {
                break 'tiles;
            }
            if w.resource::<Plots>().at([x, z]).is_some() {
                continue;
            }
            let kind = (planted as usize % KINDS) as u8;
            let e = garden::plant(w, kind, [x, z], now);
            w.resource_mut::<Plots>()
                .tiles
                .insert(Plots::key([x, z]), e);
            planted += 1;
        }
    }
    planted
}

/// The longest span a garden is brought forward by at once: thirty days of ticks.
/// A host measures a span away by its clock; one longer than this is not a span
/// it measured, and would run years of weather and restocks in one tick.
pub const MAX_AWAY: u64 = seconds(30 * 24 * 60 * 60);

/// The garden was closed for `ticks`: it is brought forward over the span at once,
/// running every event in it as a ticking garden would. A span past [`MAX_AWAY`],
/// or one that would take garden time past its end, is refused before anything
/// changes.
pub fn away(w: &mut World, seeded: Seeded, ticks: u64) -> Result<Note, Note> {
    let too_long = Note::new(What::AwayTooLong).count(MAX_AWAY);
    let away = w.resource::<schedule::GardenClock>().away;
    let total = away
        .checked_add(ticks)
        .filter(|total| ticks <= MAX_AWAY && w.tick().0.checked_add(*total).is_some())
        .ok_or(too_long)?;
    let before = w.resource::<Census>().ripe;
    w.resource_mut::<schedule::GardenClock>().away = total;
    let ran = if seeded == Seeded::AwayDropsEvents {
        schedule::Ran::default()
    } else {
        schedule::run_due(w, seeded, now(w))
    };
    let ripe = w.resource::<Census>().ripe;
    Ok(Note::new(What::Away)
        .count(ticks)
        .coins(ran.events)
        .bonus(u64::from(ripe.saturating_sub(before))))
}

fn water_here(w: &mut World, seeded: Seeded) -> Result<Note, Note> {
    if w.resource::<Farm>().water == 0 {
        return Err(Note::new(What::CanEmpty));
    }
    let plant = plant_here(w, What::StandToWater)?;
    let p = *w.require::<Plant>(plant);
    let needed = garden::needs_water(&p, fruits_of(w, &p).map(|(_, f)| f));
    if !needed && seeded != Seeded::WaterTwice {
        return Err(Note::new(What::AlreadyWatered));
    }
    garden::water(w, plant, now(w));
    w.resource_mut::<Farm>().water -= 1;
    gardener::gesture(w, Gesture::Water, garden::plant_anchor(p.tile));
    w.cue(crate::WATERED, Some(plant), ());
    Ok(Note::new(What::Watered).crop(p.kind))
}

fn refill(w: &mut World) -> Result<Note, Note> {
    let position = gardener::position(w);
    if !hud::at_barrel(position) {
        return Err(Note::new(What::Barrel).way(hud::bearing(hud::BARREL - position)));
    }
    if w.resource::<Farm>().water == balance::WATER {
        return Err(Note::new(What::CanFull));
    }
    w.resource_mut::<Farm>().water = balance::WATER;
    gardener::gesture(w, Gesture::Refill, hud::BARREL);
    w.cue(crate::REFILLED, None, ());
    Ok(Note::new(What::Refilled).count(u64::from(balance::WATER)))
}

fn feed_here(w: &mut World) -> Result<Note, Note> {
    if w.resource::<Farm>().food == 0 {
        return Err(Note::new(What::NoFood));
    }
    let plant = plant_here(w, What::StandToFeed)?;
    let p = *w.require::<Plant>(plant);
    if !garden::needs_feed(&p, fruits_of(w, &p).map(|(_, f)| f)) {
        return Err(Note::new(What::AlreadyFed));
    }
    garden::feed(w, plant);
    w.resource_mut::<Farm>().food -= 1;
    gardener::gesture(w, Gesture::Feed, garden::plant_anchor(p.tile));
    w.cue(crate::FED, Some(plant), ());
    Ok(Note::new(What::Fed).crop(p.kind))
}

/// Whether the gardener entity exists; a world is made with one.
pub fn gardener_entity(w: &World) -> Entity {
    let mut found = None;
    w.query::<&Gardener>().for_each_entity(|e, _| {
        found = found.or(Some(e));
    });
    found.expect("a garden has its gardener")
}
