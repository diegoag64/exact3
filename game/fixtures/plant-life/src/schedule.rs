//! Garden time, chance addressed by it, and the schedule of everything that will
//! happen in it. Growth is event-driven: a tick costs the events due in it, not
//! its plants, and a garden brought forward over a span runs the same events in
//! the same order, drawing the same chance, as one that ticked through it.

use crate::paged::Queue;
use crate::Seeded;
use exact_game_core::data::{decimal, fnv1a};
use exact_game_core::{Data, Entity, PagedDifference, PagedResource, World};

/// Garden time is the world's tick plus every span the garden was brought forward
/// while it was closed; `seed` addresses its chance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct GardenClock {
    #[data(unit = "ticks")]
    pub away: u64,
    pub seed: u64,
}

/// The garden's time now, in ticks.
pub fn now(w: &World) -> u64 {
    w.tick().0 + w.resource::<GardenClock>().away
}

fn mix(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// A draw addressed by a purpose, a key and the garden time it is made at. The
/// world's own roll is addressed by its tick, and a garden brought forward makes in
/// one tick the draws a ticking garden spreads over many, so a draw here is
/// addressed by garden time instead.
pub fn draw(w: &World, seeded: Seeded, purpose: &str, key: u64, at: u64) -> u64 {
    if seeded == Seeded::AwayByWorldTick {
        return w.roll_n(key, purpose, 0);
    }
    let seed = w.resource::<GardenClock>().seed;
    [fnv1a(purpose.as_bytes()), key, at]
        .iter()
        .fold(seed, |h, word| {
            mix(h.wrapping_add(0x9e37_79b9_7f4a_7c15) ^ word)
        })
}

/// A draw in `0..n`.
pub fn below(w: &World, seeded: Seeded, purpose: &str, key: u64, at: u64, n: u64) -> u64 {
    draw(w, seeded, purpose, key, at) % n
}

/// An entity as a draw's key.
pub fn key(e: Entity) -> u64 {
    u64::from(e.generation) << 32 | u64::from(e.index)
}

/// When an event is due: its garden tick, then the order it was scheduled in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Data)]
pub struct Due {
    #[data(unit = "ticks")]
    pub at: u64,
    pub seq: u64,
}

/// What becomes due.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub enum Event {
    /// A plant reaches its next stage, if this is still its deadline.
    Grow(Entity),
    /// A fruit ripens and rolls its weight and mutations, if this is still its deadline.
    Ripen(Entity),
    /// The seed shop restocks.
    Restock,
    /// The weather changes.
    Weather,
}

/// Every event to come, in the order it is due. Watering moves a deadline nearer
/// by scheduling again; the event at the old deadline finds itself obsolete.
#[derive(Clone, Default, PartialEq, Data)]
pub struct Schedule {
    pub queue: Queue,
    pub seq: u64,
    /// Events run since the garden began.
    pub processed: u64,
}

impl Schedule {
    pub fn push(&mut self, at: u64, event: Event) {
        self.seq += 1;
        self.queue.insert(Due { at, seq: self.seq }, event);
    }

    /// The next event, if it is due by `until`. Reading writes nothing, so a tick
    /// with nothing due leaves the schedule unchanged.
    pub fn next_due(&self, until: u64) -> Option<Due> {
        let &due = self.queue.first_key()?;
        (due.at <= until).then_some(due)
    }
}

impl PagedResource for Schedule {
    fn paged_hash(&self, cached: bool) -> u64 {
        mix(self.queue.digest(cached) ^ mix(self.seq) ^ mix(self.processed).rotate_left(17))
    }

    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        if let Some(difference) = self.queue.first_difference(&other.queue, vec![0]) {
            return Some(difference);
        }
        let field = |tag: u32, a: u64, b: u64| PagedDifference {
            field: vec![tag],
            a: decimal(a),
            b: decimal(b),
        };
        if self.seq != other.seq {
            return Some(field(1, self.seq, other.seq));
        }
        (self.processed != other.processed).then(|| field(2, self.processed, other.processed))
    }
}

/// What a run of the schedule did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    pub events: u64,
    pub ripened: u32,
}

/// Runs every event due at or before garden tick `until`, in order: what each tick
/// does, and what bringing a closed garden forward does over its whole span.
pub fn run_due(w: &mut World, seeded: Seeded, until: u64) -> Ran {
    if w.resource::<Schedule>().next_due(until).is_none() {
        return Ran::default();
    }
    let mut ran = Ran::default();
    loop {
        let next = w
            .resource_mut::<Schedule>()
            .queue
            .pop_first_if(|d| d.at <= until);
        let Some((due, event)) = next else { break };
        let at = due.at;
        ran.events += 1;
        match event {
            Event::Grow(plant) => crate::garden::grow(w, seeded, plant, at),
            Event::Ripen(fruit) => {
                ran.ripened += u32::from(crate::garden::ripen_due(w, seeded, fruit, at))
            }
            Event::Restock => crate::farm::restock(w, seeded, at),
            Event::Weather => crate::garden::change_weather(w, seeded, at),
        }
    }
    if ran.events > 0 {
        w.resource_mut::<Schedule>().processed += ran.events;
    }
    ran
}
