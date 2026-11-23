//! Triggers: which colliders overlap which sensors, compared with the last update.
//!
//! A pair is two colliders, at least one of them a sensor, either of which
//! touches a layer the other is on, whose shapes overlap
//! ([`exact_game_collide::overlaps`]). Two sensors can be a pair; two colliders
//! that are not sensors never are.
//!
//! # What is saved
//!
//! One resource, [`Touching`]: the pairs as of the last update, each its lower
//! entity and its higher with their generations, sorted. It is the tier's only
//! saved state, so a pair's `Ended` survives both of its entities being
//! despawned, and a load or a rollback continues from it. A game sets it once in
//! `setup` ([`begin`]) and never writes it.
//!
//! A pair is 16 bytes, and the list is held whole: it is hashed whole, copied
//! whole by the first update after a checkpoint, and written whole when an update
//! changes it. So it is bounded to fit 64 KiB ([`MOST`] pairs), past which the
//! core's resources are meant to be paged; a game registers a bound of its own,
//! at most that ([`crate::Limits::PAIRS`]), and an update that would pass it is
//! refused by name before anything is written.
//!
//! # What is derived
//!
//! The pairs by their higher entity, so an entity's pairs are found by two
//! searches, one in the saved list and one in this. It is rebuilt from the saved
//! list after a load, a fork and a restore, and kept with each update otherwise.
//!
//! # What an update costs
//!
//! An update looks again at the entities whose collider or world pose was marked
//! since the last (a despawned entity is marked where it was), finds the pairs
//! they were in by those searches, asks the spatial index for their overlaps now
//! in one batch, with no filter of layers (a collider on no layer among them),
//! keeps those the rule above pairs, tests those pairs, and writes the list once
//! if a pair began or ended. So a pair is found from whichever of the two moved,
//! as after a load, which looks at both. So nothing moved is a look at nothing and no write, and a sensor
//! touching many things of which one moves costs the searches for that one. The
//! write is the list's length: in proportion to the pairs, not to what changed,
//! which is what the paged map in the core removes. After a load or a fork it
//! looks at every collider once.

use crate::{count, has, Kinematic, Seed, Work};
use exact_game_collide::{self as collide, overlaps, Collider, Contact, Contacts, Overlap, Phase};
use exact_game_core::engine;
use exact_game_core::{Data, Entity, World, WorldPose};
use exact_game_spatial::Reader;
use std::cell::Cell;

/// The most pairs the saved list holds within 64 KiB: 4 bytes of length and 16
/// a pair.
pub const MOST: usize = (64 * 1024 - 4) / 16;

/// Two entities that touch, the lower first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
#[data(name = "exact.kinematic.pair")]
pub struct Pair {
    pub low: Entity,
    pub high: Entity,
}

impl Pair {
    /// The pair of two entities, in its order.
    pub fn of(a: Entity, b: Entity) -> Pair {
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        Pair { low, high }
    }
}

/// The pairs that touched at the last update, sorted: the tier's saved state.
/// Written by [`update`] alone.
#[derive(Clone, Debug, Default, PartialEq, Data)]
#[data(name = "exact.kinematic.touching")]
pub struct Touching {
    #[data(owned)]
    pairs: Vec<Pair>,
}

impl Touching {
    /// The pairs, sorted.
    pub fn pairs(&self) -> &[Pair] {
        &self.pairs
    }
}

/// Sets the saved list of what touches, empty. A game that asks [`update`] calls
/// it once, in `setup`.
pub fn begin(w: &mut World) {
    w.insert_resource(Touching::default());
}

/// What the tier derives from the saved list, and the scratch of an update.
#[derive(Default)]
pub(crate) struct Derived {
    /// The saved pairs as (higher, lower), sorted; `None` until rebuilt.
    by_high: Option<Vec<(Entity, Entity)>>,
    /// The pairs as of the last update, for the seed that keeps them here.
    outside: Vec<Pair>,
    looked: Vec<u32>,
    live: Vec<Entity>,
    found: Vec<Vec<Overlap>>,
    tested: Vec<Pair>,
    changes: Vec<Contact>,
    list: Vec<Pair>,
}

impl Derived {
    /// Forgets what was derived from the saved list.
    pub(crate) fn forget(&mut self) {
        self.by_high = None;
    }
}

/// The first place in a sorted list whose key is not below `index`, counting
/// each entry the search reads.
fn search<T>(list: &[T], index: u32, key: impl Fn(&T) -> u32, work: &Cell<Work>) -> usize {
    list.partition_point(|x| {
        count(work, |c| c.visited += 1);
        key(x) < index
    })
}

/// The entries of a sorted list whose key is `index`, found by two searches.
fn range<'a, T>(
    list: &'a [T],
    index: u32,
    key: impl Fn(&T) -> u32 + Copy,
    work: &Cell<Work>,
) -> &'a [T] {
    let from = search(list, index, key, work);
    let to = from + search(&list[from..], index.saturating_add(1), key, work);
    let to = if index == u32::MAX { list.len() } else { to };
    count(work, |c| c.visited += (to - from) as u64);
    &list[from..to]
}

/// Which pairs began and which ended since the last update. It runs the pose
/// step first, so what a tick moved before it is where the tick put it.
///
/// # Panics
/// When the collide crate or this one is not registered, or the saved list is
/// not set ([`begin`]); and, naming the count, the bound and how to raise it,
/// when the pairs would number more than the bound the crate was registered
/// with ([`crate::Limits::PAIRS`]): before anything is written.
pub fn update(w: &mut World) -> Contacts {
    w.propagate();
    collide::refresh(w);
    let me = w.capability_mut::<Kinematic>();
    let (key, since, seeds, most) = (me.key, me.since, me.seeds, me.most);
    let mut d = std::mem::take(&mut me.derived);
    let work = &Cell::new(Work::default());
    let outside = has(seeds, Seed::TouchingOutsideSaved);
    let every = since.is_none() || has(seeds, Seed::LooksAtAll);
    let saved = w.resource::<Touching>();
    let pairs: &[Pair] = match outside {
        true => &d.outside,
        false => &saved.pairs,
    };
    if d.by_high.is_none() || outside {
        let mut by_high: Vec<(Entity, Entity)> = pairs.iter().map(|p| (p.high, p.low)).collect();
        by_high.sort_unstable();
        d.by_high = Some(by_high);
    }
    let by_high = d.by_high.as_deref().unwrap_or_default();
    // Who to look at again, and those of them alive with a collider.
    let marks = engine::marks(w, &key);
    d.looked.clear();
    d.live.clear();
    match since.filter(|_| !every) {
        Some(since) => {
            d.looked.extend(marks.marked::<Collider>(since));
            d.looked.extend(marks.marked::<WorldPose>(since));
            d.live.extend(marks.changed::<Collider>(since));
            d.live.extend(marks.changed::<WorldPose>(since));
        }
        None => {
            w.query::<&Collider>()
                .for_each_entity(|e, _| d.live.push(e));
            d.looked.extend(d.live.iter().map(|e| e.index));
            d.looked
                .extend(pairs.iter().flat_map(|p| [p.low.index, p.high.index]));
        }
    }
    d.looked.sort_unstable();
    d.looked.dedup();
    d.live.sort_unstable();
    d.live.dedup();
    // The pairs they were in, by the searches.
    d.tested.clear();
    for &index in &d.looked {
        count(work, |c| c.looked += 1);
        if has(seeds, Seed::ScansPartners) {
            count(work, |c| c.visited += pairs.len() as u64);
            let theirs = pairs
                .iter()
                .filter(|p| p.low.index == index || p.high.index == index);
            d.tested.extend(theirs);
            continue;
        }
        d.tested.extend(range(pairs, index, |p| p.low.index, work));
        let high = range(by_high, index, |p| p.0.index, work);
        d.tested
            .extend(high.iter().map(|&(high, low)| Pair { low, high }));
    }
    drop(saved);
    // The pairs they are in now, by one batch of the index.
    let view = collide::of(w);
    let reader = view.reader();
    if d.found.len() < d.live.len() {
        d.found.resize_with(d.live.len(), Vec::new);
    }
    let found = &mut d.found[..d.live.len()];
    let every = match has(seeds, Seed::LayeredCandidates) {
        true => collide::Filter::ALL,
        false => collide::Filter::EVERY,
    };
    view.overlapping_each(&d.live, every, found);
    for (e, found) in d.live.iter().zip(found.iter()) {
        let paired = found
            .iter()
            .filter(|o| pairing(&reader, *e, o.entity, seeds));
        d.tested.extend(paired.map(|o| Pair::of(*e, o.entity)));
    }
    d.tested.sort_unstable();
    d.tested.dedup();
    // What changed, then the bound, then one write.
    let saved = reader.resource::<Touching>();
    let pairs: &[Pair] = match outside {
        true => &d.outside,
        false => &saved.pairs,
    };
    d.changes.clear();
    let mut grows = 0i64;
    for &pair in &d.tested {
        count(work, |c| c.pairs += 1);
        let now = pairing(&reader, pair.low, pair.high, seeds) && {
            let (a, b) = (view.placed(pair.low), view.placed(pair.high));
            a.zip(b).is_some_and(|(a, b)| overlaps(&a, &b))
        };
        let was = pairs.binary_search(&pair).is_ok();
        if now != was {
            let phase = if now { Phase::Began } else { Phase::Ended };
            d.changes.push(Contact::new(pair.low, pair.high, phase));
            grows += if now { 1 } else { -1 };
        }
    }
    let total = pairs.len() as i64 + grows;
    let early = has(seeds, Seed::BoundPerChange);
    if total > most as i64 && !early {
        drop(saved);
        drop(view);
        let mut d = d;
        d.by_high = None;
        w.capability_mut::<Kinematic>().derived = d;
        refuse(total as usize, most);
    }
    d.list.clear();
    if !d.changes.is_empty() {
        merge(pairs, &d.changes, &mut d.list);
    }
    drop(saved);
    drop(view);
    if !d.changes.is_empty() {
        count(work, |c| c.written += d.changes.len() as u64);
        count(work, |c| c.published += d.list.len() as u64);
        if outside {
            d.outside.clone_from(&d.list);
        }
        match early {
            true => publish_each(w, &d.changes, most),
            false => std::mem::swap(&mut w.resource_mut::<Touching>().pairs, &mut d.list),
        }
        let by_high = d.by_high.get_or_insert_with(Vec::new);
        for c in &d.changes {
            let entry = (c.high, c.low);
            match (by_high.binary_search(&entry), c.phase) {
                (Err(at), Phase::Began) => by_high.insert(at, entry),
                (Ok(at), Phase::Ended) => {
                    by_high.remove(at);
                }
                _ => unreachable!("a change of the saved list is one of it"),
            }
        }
    }
    let now = engine::marks(w, &key).revision();
    let contacts = Contacts::new(std::mem::take(&mut d.changes));
    let me = w.capability_mut::<Kinematic>();
    me.since = Some(now);
    me.derived = d;
    let (mine, done) = (me.work.get(), work.get());
    me.work.set(Work {
        looked: mine.looked + done.looked,
        visited: mine.visited + done.visited,
        pairs: mine.pairs + done.pairs,
        written: mine.written + done.written,
        published: mine.published + done.published,
    });
    contacts
}

/// The sorted list with the changes made: those that ended taken out, those
/// that began put in.
fn merge(pairs: &[Pair], changes: &[Contact], out: &mut Vec<Pair>) {
    let mut changes = changes.iter().peekable();
    for &pair in pairs {
        while let Some(c) = changes.next_if(|c| Pair::of(c.low, c.high) < pair) {
            out.push(Pair::of(c.low, c.high));
        }
        match changes.next_if(|c| Pair::of(c.low, c.high) == pair) {
            Some(_) => {}
            None => out.push(pair),
        }
    }
    out.extend(changes.map(|c| Pair::of(c.low, c.high)));
}

/// The seeded publish: each change written as it comes, the bound checked as
/// it goes.
fn publish_each(w: &mut World, changes: &[Contact], most: usize) {
    let mut saved = w.resource_mut::<Touching>();
    for c in changes {
        let pair = Pair::of(c.low, c.high);
        match (saved.pairs.binary_search(&pair), c.phase) {
            (Err(at), Phase::Began) => {
                if saved.pairs.len() >= most {
                    let n = saved.pairs.len() + 1;
                    drop(saved);
                    refuse(n, most);
                }
                saved.pairs.insert(at, pair);
            }
            (Ok(at), Phase::Ended) => {
                saved.pairs.remove(at);
            }
            _ => {}
        }
    }
}

#[track_caller]
fn refuse(n: usize, most: usize) -> ! {
    panic!(
        "the trigger pairs would number {n}, past the {most} the crate was registered with; \
         raise `Limits::PAIRS` in the type the game registers exact-game-physics-kinematic \
         with (each pair is 16 bytes of one saved list, which holds at most {MOST} within 64 \
         KiB), or give sensors fewer layers to touch"
    )
}

/// Whether two entities are a pair if they overlap: both alive with a collider
/// and a world pose, at least one a sensor, and either touching a layer the
/// other is on.
fn pairing(r: &Reader, a: Entity, b: Entity, seeds: u32) -> bool {
    let (Some(ca), Some(cb)) = (r.get::<Collider>(a), r.get::<Collider>(b)) else {
        return false;
    };
    if r.get::<WorldPose>(a).is_none() || r.get::<WorldPose>(b).is_none() {
        return false;
    }
    if has(seeds, Seed::SensorPairsIgnored) {
        return match (ca.sensor, cb.sensor) {
            (true, false) => ca.touches & cb.on != 0,
            (false, true) => cb.touches & ca.on != 0,
            _ => false,
        };
    }
    (ca.sensor || cb.sensor) && (ca.touches & cb.on != 0 || cb.touches & ca.on != 0)
}
