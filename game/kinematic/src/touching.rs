//! Triggers: which colliders overlap which sensors, compared with the last update.
//!
//! A pair is two colliders, at least one of them a sensor, either of which
//! touches a layer the other is on, whose shapes overlap
//! ([`exact_game_collide::overlaps`]). Two sensors can be a pair; two colliders
//! that are not sensors never are. A sensor and a source shown to the update
//! ([`update_with`]) are a pair under the source's owner when the sensor touches
//! a layer the source is on and overlaps one of its parts.
//!
//! # What is saved
//!
//! One resource, [`Touching`]: the pairs as of the last update, each its lower
//! entity and its higher with their generations, once, in a paged map. It is the
//! tier's only saved state, so a pair's `Ended` survives both of its entities
//! being despawned, and a load or a rollback continues from it. A game sets it
//! once in `setup` ([`begin`]) and never writes it. A change of a pair writes
//! the pages that pair is on, and a checkpoint shares them all. A game registers
//! a budget for the pairs ([`crate::Limits::PAIRS`]), and an update that would
//! pass it is refused by name before anything is written.
//!
//! # What is derived
//!
//! The pairs by their higher entity, a paged map of its own, so an entity's
//! pairs are found by one range read in each map. It is unsaved: kept with each
//! update, shared with each checkpoint and brought back by a restore, and built
//! from the saved pairs after a load. And what the last update held of each
//! source ([`Changes::changes`]), with its owner and layers, so a sensor that
//! does not move is visited again where the ground beneath it changes, and the
//! pairs of a source that leaves end. It is shared with each checkpoint, so a
//! rollback replays an edit against the source as the checkpoint saw it, and
//! dropped by a load, after which the update looks at everything.
//!
//! # What an update costs
//!
//! An update looks again at the entities whose collider or world pose was marked
//! since the last (a despawned entity is marked where it was), finds the pairs
//! they were in by those range reads, asks the spatial index for their overlaps
//! now in one batch, with no filter of layers (a collider on no layer among
//! them), and the sensors in each box a source changed; keeps those the rule
//! above pairs, tests them, and writes each pair that began or ended. So
//! nothing moved and nothing changed is a look at nothing and no write; a sensor
//! touching many things of which one moves costs the reads for that one; and a
//! pair that changes writes its pages and the derived map's, whatever the
//! number of pairs. After a load or a fork it looks at every collider once, as
//! does the first [`update`] after one shown sources.

use crate::{has, Kinematic, Seed, WorkCell};
use exact_game_collide::{
    self as collide, overlaps, Changes, Collider, Colliders, Contact, Contacts, Filter, Overlap,
    Phase,
};
use exact_game_core::data::{shared_sort_by_with, DecodeError, Reader, SavedField, Shape};
use exact_game_core::data::{SortScratch, Writer};
use exact_game_core::math::Vec3;
use exact_game_core::{engine, PagedDifference, PagedMap, PagedResource};
use exact_game_core::{Data, Entity, World, WorldPose};
use exact_game_spatial::Reader as Read;
use std::any::Any;
use std::rc::Rc;

/// Two entities that touch, the lower first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
#[data(name = "exact.kinematic.pair")]
pub struct Pair {
    /// The lesser entity handle; this does not mean self or subject.
    pub low: Entity,
    /// The greater entity handle; this does not mean other or object.
    pub high: Entity,
}

impl Pair {
    /// The pair of two entities, in its order.
    pub fn of(a: Entity, b: Entity) -> Pair {
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        Pair { low, high }
    }

    /// The pair with its entities swapped, as the derived map holds it.
    fn swapped(self) -> Pair {
        Pair {
            low: self.high,
            high: self.low,
        }
    }
}

/// The pairs that touched at the last update, each once, in pages: the tier's
/// saved state. Written by [`update`] alone.
#[derive(Clone, Default, PartialEq, Data)]
#[data(name = "exact.kinematic.touching")]
pub struct Touching {
    pairs: Pairs,
}

/// The saved pairs in a paged map, saved as the sorted list they were before
/// they were paged: their number, then each pair. So a save holds the same
/// bytes and the same shape as one made before, and loads where one did.
#[derive(Clone, Default, PartialEq)]
struct Pairs(PagedMap<Pair, ()>);

impl std::ops::Deref for Pairs {
    type Target = PagedMap<Pair, ()>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Pairs {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Data for Pairs {
    fn encode(&self, w: &mut Writer) {
        self.0.encode(w);
    }
    /// Refuses pairs out of order or twice, as a map's decode does.
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        PagedMap::decode(r).map(Pairs)
    }
    fn shape() -> Shape {
        Vec::<Pair>::shape()
    }
}

impl SavedField for Pairs {
    const INLINE: bool = false;
}

impl Touching {
    /// The pairs, in order.
    pub fn pairs(&self) -> impl Iterator<Item = &Pair> {
        self.pairs.range(&Pair::default()).map(|(p, _)| p)
    }

    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// Whether two entities touched at the last update.
    pub fn contains(&self, a: Entity, b: Entity) -> bool {
        self.pairs.get(&Pair::of(a, b)).is_some()
    }

    /// The pages the saved pairs' writes have copied, and the rows written, since
    /// the map was made: what a check of an update's cost reads.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn written(&self) -> (u64, u64) {
        let c = self.pairs.work().counters();
        (c.pages_copied(), c.rows_written())
    }

    /// The nodes on a path from the saved pairs' root to a leaf: what a pair
    /// that begins or ends copies of them past a checkpoint.
    #[doc(hidden)]
    pub fn depth(&self) -> usize {
        self.pairs.depth()
    }
}

/// [`Touching::written`] and [`Touching::depth`] of the pairs by their higher
/// entity, which the capability derives; none before an update builds them.
#[doc(hidden)]
#[cfg(debug_assertions)]
pub fn derived_written(w: &World) -> Option<(u64, u64, usize)> {
    let by_high = w.capability::<Kinematic>().derived.by_high.as_ref()?;
    let c = by_high.work().counters();
    Some((c.pages_copied(), c.rows_written(), by_high.depth()))
}

impl PagedResource for Touching {
    fn paged_hash(&self, cached: bool) -> u64 {
        self.pairs.digest(cached)
    }
    /// The first pair in order that one holds and the other does not, read
    /// side by side: a difference names entities, never a rendered value.
    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        let (mut a, mut b) = (self.pairs(), other.pairs());
        loop {
            let (x, y) = (a.next(), b.next());
            if x != y {
                return Some(difference(x, y));
            }
            x?;
        }
    }
}

/// The pairs' first difference from the first pair each side holds past what
/// both hold. A development build or a native host words each side as its two
/// entities, or `absent`. A page's delivery links no text: each side is the
/// map's canonical key and value for the lesser of the two, the one pair only
/// one side holds.
#[allow(unexpected_cfgs)]
fn difference(x: Option<&Pair>, y: Option<&Pair>) -> PagedDifference {
    #[cfg(not(any(
        exact_delivery_refusals,
        exact_kinematic_delivery_refusals,
        all(target_arch = "wasm32", not(debug_assertions))
    )))]
    {
        let text =
            |p: Option<&Pair>| p.map_or("absent".into(), |p| format!("{} {}", p.low, p.high));
        PagedDifference {
            field: vec![0],
            a: text(x),
            b: text(y),
        }
    }
    #[cfg(any(
        exact_delivery_refusals,
        exact_kinematic_delivery_refusals,
        all(target_arch = "wasm32", not(debug_assertions))
    ))]
    {
        let key = match (x, y) {
            (Some(x), Some(y)) => x.min(y),
            (x, y) => x.or(y).expect("the sides differ"),
        };
        let held = |p: Option<&Pair>| (p == Some(key)).then_some(&());
        PagedDifference::keyed(vec![0], (key, held(x)), (key, held(y)))
    }
}

/// Sets the saved pairs, none. A game that asks [`update`] calls it once, in
/// `setup`.
pub fn begin(w: &mut World) {
    w.insert_resource(Touching::default());
}

/// What the tier derives from the saved pairs, and the scratch of an update.
#[derive(Default)]
pub(crate) struct Derived {
    /// The saved pairs swapped; none until built from them.
    pub(crate) by_high: Option<PagedMap<Pair, ()>>,
    /// The pairs as of the last update, for the seed that keeps them here.
    #[cfg(debug_assertions)]
    outside: Option<PagedMap<Pair, ()>>,
    /// What the last update held of each source shown to it, in the order
    /// first shown: shared with each checkpoint and brought back by a restore.
    /// (A `Vec<Seen>`, behind `dyn Any`, so a game that shows no source links
    /// none of its code through the checkpoint.)
    pub(crate) seen: Option<Rc<dyn Any>>,
    /// The owners of the sources that left at this update.
    left: Vec<Entity>,
    boxes: Vec<(Vec3, Vec3)>,
    near: Vec<Entity>,
    looked: Vec<u32>,
    live: Vec<Entity>,
    found: Vec<Vec<Overlap>>,
    tested: Vec<Pair>,
    changes: Vec<Contact>,
    sort: SortScratch,
}

/// What an update held of a source: its owner, how many sources of that owner
/// were shown before it, its layers then, and what its [`Changes::changes`]
/// keeps, shared by reference. A source is known by its owner and that rank,
/// so sources that share an owner are each held.
#[derive(Clone)]
pub(crate) struct Seen {
    owner: Entity,
    rank: usize,
    on: u32,
    held: Option<Rc<dyn Any>>,
}

/// How many sources the capability holds what it saw of: those shown to the
/// last update.
#[doc(hidden)]
pub fn observed(w: &World) -> usize {
    list(&w.capability::<Kinematic>().derived.seen).len()
}

/// Calls `f` with each pair of a map whose lower entity has the index `index`,
/// read from the first such pair on.
fn each(map: &PagedMap<Pair, ()>, index: u32, work: &WorkCell, mut f: impl FnMut(Pair)) {
    let low = Entity {
        index,
        generation: 0,
    };
    let from = Pair {
        low,
        high: Entity::default(),
    };
    work.bump(|c| c.visited += 1);
    for (p, _) in map.range(&from).take_while(|(p, _)| p.low.index == index) {
        work.bump(|c| c.visited += 1);
        f(*p);
    }
}

/// Puts a pair in a map, or takes it out, as a change says.
fn apply(map: &mut PagedMap<Pair, ()>, pair: Pair, phase: Phase) {
    match phase {
        Phase::Began => map.insert(pair, ()),
        Phase::Ended => map.remove(&pair),
    };
}

/// Which pairs began and which ended since the last update: [`update_with`]
/// with no source. Where an update before it was shown sources, they have
/// left: what was held of them is dropped and this update looks at every
/// collider once, so their pairs end.
pub fn update(w: &mut World) -> Contacts {
    updated::<false>(w, &[])
}

/// Which pairs began and which ended since the last update, sources among them.
/// It runs the pose step first, so what a tick moved before it is where the
/// tick put it. A game shows it the same sources each tick, each known by its
/// owner and its place among the sources of that owner shown, so several may
/// share an owner. One not shown has left: its pairs are tested again and
/// end, and what was held of it is dropped. One whose layers changed is looked at as one first shown: every
/// collider is looked at once.
///
/// # Panics
/// With E0317 on a source whose owner is not alive ([`collide::alive`]).
/// When the collide crate or this one is not registered, or the saved pairs are
/// not set ([`begin`]); and, naming the count, the budget and how to raise it,
/// when the pairs would number more than the budget the crate was registered
/// with ([`crate::Limits::PAIRS`]): before anything is written.
pub fn update_with(w: &mut World, sources: &[&dyn Changes]) -> Contacts {
    updated::<true>(w, sources)
}

/// An update, with what reads sources compiled in where they are given.
fn updated<const SOURCED: bool>(w: &mut World, sources: &[&dyn Changes]) -> Contacts {
    w.propagate();
    collide::refresh(w);
    let me = w.capability_mut::<Kinematic>();
    let (key, since, seeds, most) = (me.key, me.since, me.seeds(), me.most);
    let mut d = std::mem::take(&mut me.derived);
    let work = WorkCell::default();
    // What each source changed since it was last seen; one first seen may
    // have changed anywhere, and is looked at as after a load.
    let mut fresh = false;
    d.boxes.clear();
    d.left.clear();
    if SOURCED {
        sourced(w, &mut d, sources, seeds, &mut fresh);
    } else if d.seen.is_some() && !has(seeds, Seed::UnsourcedKeepsSeen) {
        // Every source shown before has left. What was held of them goes
        // unread, so none of their code is linked here, and every collider is
        // looked at once: the pairs of those sources end with the rest.
        d.seen = None;
        fresh = true;
    }
    let outside = has(seeds, Seed::TouchingOutsideSaved);
    let every = since.is_none() || fresh || has(seeds, Seed::LooksAtAll);
    let saved = w.resource::<Touching>();
    #[cfg(debug_assertions)]
    let pairs: &PagedMap<Pair, ()> = match outside {
        true => d.outside.get_or_insert_with(PagedMap::new),
        false => &saved.pairs,
    };
    #[cfg(not(debug_assertions))]
    let pairs = &saved.pairs;
    // The pairs by their higher entity: kept, or built after a load, or where
    // they are not the saved pairs' number.
    if outside || d.by_high.as_ref().is_none_or(|b| b.len() != pairs.len()) {
        let mut by_high = PagedMap::new();
        for (p, _) in pairs.range(&Pair::default()) {
            work.bump(|c| c.visited += 1);
            by_high.insert(p.swapped(), ());
        }
        d.by_high = Some(by_high);
    }
    let by_high = d.by_high.as_ref().expect("built");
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
            if SOURCED {
                d.looked.extend(d.left.iter().map(|e| e.index));
            }
        }
        None => {
            w.query::<&Collider>()
                .for_each_entity(|e, _| d.live.push(e));
            for e in &d.live {
                d.looked.push(e.index);
            }
            for (p, _) in pairs.range(&Pair::default()) {
                d.looked.push(p.low.index);
                d.looked.push(p.high.index);
            }
        }
    }
    shared_sort_by_with(&mut d.looked, &mut d.sort, Ord::cmp);
    d.looked.dedup();
    shared_sort_by_with(&mut d.live, &mut d.sort, Ord::cmp);
    d.live.dedup();
    // The pairs they were in, by the range reads.
    d.tested.clear();
    for &index in &d.looked {
        work.bump(|c| c.looked += 1);
        #[cfg(debug_assertions)]
        if has(seeds, Seed::ScansPartners) {
            for (p, _) in pairs.range(&Pair::default()) {
                work.bump(|c| c.visited += 1);
                if p.low.index == index || p.high.index == index {
                    d.tested.push(*p);
                }
            }
            continue;
        }
        each(pairs, index, &work, |p| d.tested.push(p));
        each(by_high, index, &work, |p| d.tested.push(p.swapped()));
    }
    drop(saved);
    // The pairs they are in now, by one batch of the index, and the sensors
    // over what a source changed.
    let view = collide::of(w);
    let reader = view.reader();
    if d.found.len() < d.live.len() {
        d.found.resize_with(d.live.len(), Vec::new);
    }
    let found = &mut d.found[..d.live.len()];
    let every = match has(seeds, Seed::LayeredCandidates) {
        true => Filter::ALL,
        false => Filter::EVERY,
    };
    view.overlapping_each(&d.live, every, found);
    for (i, &e) in d.live.iter().enumerate() {
        for o in &found[i] {
            if pairing(&reader, e, o.entity, seeds) {
                d.tested.push(Pair::of(e, o.entity));
            }
        }
    }
    if SOURCED {
        d.near.clear();
        for &(lo, hi) in &d.boxes {
            view.candidates(lo, hi, Filter::EVERY, &mut d.near);
        }
        shared_sort_by_with(&mut d.near, &mut d.sort, Ord::cmp);
        d.near.dedup();
        work.bump(|c| c.looked += d.near.len() as u64);
        for &e in d.live.iter().chain(&d.near) {
            for s in sources {
                if sensing(&reader, e, *s) {
                    d.tested.push(Pair::of(e, s.owner()));
                }
            }
        }
    }
    shared_sort_by_with(&mut d.tested, &mut d.sort, Ord::cmp);
    d.tested.dedup();
    // What changed, then the budget, then the writes.
    let saved = reader.resource::<Touching>();
    #[cfg(debug_assertions)]
    let pairs: &PagedMap<Pair, ()> = match outside {
        true => d.outside.get_or_insert_with(PagedMap::new),
        false => &saved.pairs,
    };
    #[cfg(not(debug_assertions))]
    let pairs = &saved.pairs;
    d.changes.clear();
    let mut grows = 0i64;
    for &pair in &d.tested {
        work.bump(|c| c.pairs += 1);
        let now = touches::<SOURCED>(&view, &reader, pair, sources, seeds);
        let was = pairs.get(&pair).is_some();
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
        w.capability_mut::<Kinematic>().derived = d;
        refuse(total as usize, most);
    }
    drop(saved);
    drop(view);
    if !d.changes.is_empty() {
        publish(w, &mut d, most, seeds, &work);
    }
    let now = engine::marks(w, &key).revision();
    let contacts = Contacts::new(std::mem::take(&mut d.changes));
    let me = w.capability_mut::<Kinematic>();
    me.since = Some(now);
    me.derived = d;
    me.work.add(&work);
    contacts
}

/// What each source shown to an update changed since the last, into the
/// update's boxes; the owners of those that left (shown fewer sources of
/// that owner than before), whose observations past them it drops;
/// and whether one is seen anew (first shown, or its layers changed), which
/// has the update look at everything. The kept observations are copied only
/// where one changes and a checkpoint shares them.
fn sourced(w: &World, d: &mut Derived, sources: &[&dyn Changes], seeds: u64, fresh: &mut bool) {
    let (unseen, kept) = (
        has(seeds, Seed::SourceChangeUnseen),
        has(seeds, Seed::SourceLeftUnseen),
    );
    let by_owner = has(seeds, Seed::SourcesByOwner);
    let of = |owner: Entity, shown: &[&dyn Changes]| match by_owner {
        true => usize::from(shown.iter().any(|x| x.owner() == owner)),
        false => shown.iter().filter(|x| x.owner() == owner).count(),
    };
    let gone = |s: &Seen| !kept && s.rank >= of(s.owner, sources);
    if list(&d.seen).iter().any(gone) {
        let left = list(&d.seen).iter().filter(|s| gone(s));
        d.left.extend(left.map(|s| s.owner));
        list_mut(&mut d.seen).retain(|s| !gone(s));
    }
    for (i, s) in sources.iter().enumerate() {
        collide::alive(w, *s);
        let (owner, on) = (s.owner(), s.on());
        let rank = match by_owner {
            true => 0,
            false => of(owner, &sources[..i]),
        };
        let all = list(&d.seen);
        let at = all.iter().position(|x| x.owner == owner && x.rank == rank);
        let was = at.map(|at| &all[at]);
        let mut held = was
            .filter(|x| x.on == on || kept)
            .and_then(|x| x.held.clone());
        let boxes = &mut d.boxes;
        *fresh |= !s.changes(&mut held, &mut |_, lo, hi| {
            if !unseen {
                boxes.push((lo, hi));
            }
        });
        let same = |x: &Seen| {
            x.on == on
                && x.held
                    .as_ref()
                    .zip(held.as_ref())
                    .is_some_and(|(a, b)| Rc::ptr_eq(a, b))
        };
        let keep = kept || was.is_some_and(same);
        let seen = Seen {
            owner,
            rank,
            on,
            held,
        };
        match at {
            Some(_) if keep => {}
            Some(at) => list_mut(&mut d.seen)[at] = seen,
            None => list_mut(&mut d.seen).push(seen),
        }
    }
}

/// The kept observations, none before a source is shown.
fn list(seen: &Option<Rc<dyn Any>>) -> &[Seen] {
    let list = seen.as_ref().and_then(|s| s.downcast_ref::<Vec<Seen>>());
    list.map_or(&[], |l| l)
}

/// The kept observations to write: copied first where a checkpoint shares them.
fn list_mut(seen: &mut Option<Rc<dyn Any>>) -> &mut Vec<Seen> {
    if seen.as_mut().and_then(Rc::get_mut).is_none() {
        *seen = Some(Rc::new(list(seen).to_vec()));
    }
    let only = seen.as_mut().and_then(Rc::get_mut).expect("held once");
    only.downcast_mut().expect("a list of observations")
}

/// Writes the update's changes to the saved pairs and to the pairs by their
/// higher entity.
fn publish(w: &mut World, d: &mut Derived, most: usize, seeds: u64, work: &WorkCell) {
    let whole = has(seeds, Seed::PublishesWhole);
    let mut saved = w.resource_mut::<Touching>();
    work.bump(|c| c.written += d.changes.len() as u64);
    #[cfg(debug_assertions)]
    if has(seeds, Seed::TouchingOutsideSaved) {
        for c in &d.changes {
            let outside = d.outside.get_or_insert_with(PagedMap::new);
            apply(outside, Pair::of(c.low, c.high), c.phase);
        }
    }
    if has(seeds, Seed::BoundPerChange) {
        drop(saved);
        #[cfg(debug_assertions)]
        publish_each(w, &d.changes, most);
    } else if whole {
        let mut all: PagedMap<Pair, ()> = PagedMap::new();
        for (p, _) in saved.pairs.range(&Pair::default()) {
            all.insert(*p, ());
        }
        for c in &d.changes {
            apply(&mut all, Pair::of(c.low, c.high), c.phase);
        }
        work.bump(|c| c.published += all.len() as u64);
        saved.pairs = Pairs(all);
    } else {
        for c in &d.changes {
            apply(&mut saved.pairs, Pair::of(c.low, c.high), c.phase);
        }
        work.bump(|c| c.published += d.changes.len() as u64);
    }
    let by_high = d.by_high.get_or_insert_with(PagedMap::new);
    for c in &d.changes {
        apply(by_high, Pair::of(c.low, c.high).swapped(), c.phase);
    }
    let _ = most;
}

/// The seeded publish: each change written as it comes, the budget checked as
/// it goes.
#[cfg(debug_assertions)]
fn publish_each(w: &mut World, changes: &[Contact], most: usize) {
    for c in changes {
        let len = w.resource::<Touching>().len();
        if c.phase == Phase::Began && len >= most {
            refuse(len + 1, most);
        }
        apply(
            &mut w.resource_mut::<Touching>().pairs,
            Pair::of(c.low, c.high),
            c.phase,
        );
    }
}

#[track_caller]
fn refuse(n: usize, most: usize) -> ! {
    crate::refusal::pairs_limit(n, most)
}

/// Whether two entities are a pair if they overlap: both alive with a collider
/// and a world pose, at least one a sensor, and either touching a layer the
/// other is on.
fn pairing(r: &Read, a: Entity, b: Entity, seeds: u64) -> bool {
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

/// Whether an entity is a sensor that touches a layer a source is on, and not
/// the source's owner.
fn sensing(r: &Read, e: Entity, s: &dyn Changes) -> bool {
    e != s.owner()
        && r.get::<Collider>(e)
            .is_some_and(|c| c.sensor && c.touches & s.on() != 0)
}

/// Whether a pair touches now: two colliders the rule pairs that overlap, or a
/// sensor that overlaps a source its other entity owns.
fn touches<const SOURCED: bool>(
    view: &Colliders,
    r: &Read,
    pair: Pair,
    sources: &[&dyn Changes],
    seeds: u64,
) -> bool {
    let colliders = pairing(r, pair.low, pair.high, seeds) && {
        let (a, b) = (view.placed(pair.low), view.placed(pair.high));
        a.zip(b).is_some_and(|(a, b)| overlaps(&a, &b))
    };
    colliders
        || SOURCED
            && sources.iter().any(|s| {
                let other = match s.owner() {
                    o if o == pair.low => pair.high,
                    o if o == pair.high => pair.low,
                    _ => return false,
                };
                sensing(r, other, *s) && view.placed(other).is_some_and(|p| s.overlaps(&p))
            })
}
