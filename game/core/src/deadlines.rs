//! The look store's deadlines in every build (LLP 1183.008.004 G5): when the last
//! track of a look held ends. A list that declares `tracks:` names
//! [`Keep::DEADLINES`], and a world's schema resolves that keeper once from its
//! registration. A game that registers none links none of it: it keeps each
//! look's `until`, which answers none, and a schema's keeper that is absent.
//!
//! A present reads the deadlines of the rows it adds, changes and removes before
//! it publishes anything, and publishes the index with its looks: a look whose
//! `until` panics leaves both as they were. A view's overlay, which each of the
//! view's runs declares whole, is read when a session asks about that view.

use crate::looks::{Looks, RowKey};
use crate::present::Scopes;
use crate::registry::Registration;
use crate::sim::Sim;
use crate::view::View;
use crate::Tick;
use exact_game_data::OrderedMap;
use std::any::Any;
use std::cmp::Reverse;
use std::rc::Rc;

/// What keeps the look store's deadlines: a list that declares `tracks:` names
/// [`Keep::DEADLINES`] (`components!` writes it), and a world's schema keeps the
/// first a registered list names.
pub struct Keep {
    /// Reads the deadlines a present changes, before it publishes.
    pub(crate) stage: fn(&mut Scopes, &Looks, &[(usize, usize)], &Registration),
    /// Publishes what `stage` read, with the looks.
    pub(crate) publish: fn(&mut Scopes, &Looks),
    /// Whether a frame of a view can show a track before its end.
    pub(crate) moving: fn(&Sim, &View) -> bool,
}

impl Keep {
    /// Keeps each row's deadline as presents add, change and remove rows, in
    /// work in proportion to the rows they change, and reads a view's overlay
    /// when a session asks.
    pub const DEADLINES: &'static Keep = &Keep {
        stage,
        publish,
        moving,
    };
}

/// A deadline broken on purpose, for its acceptance check.
#[cfg(debug_assertions)]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeadlineFault {
    /// Each deadline a tick before its track ends.
    OneTickEarly,
    /// A removed look's deadline is kept.
    KeptAfterRemoval,
    /// Every row is read again at each present.
    RereadsEveryRow,
    /// A present's changes are set again at the next present that changes any.
    ReplaysLastBatch,
    /// The index keeps its storage once its rows are removed.
    KeepsStorage,
    /// The deadlines are read after the looks are published.
    ReadAfterPublication,
    /// A paused world's tracks still ask for frames.
    MovesWhilePaused,
    /// A view's overlay keeps no deadline.
    IgnoresOverlay,
}

/// The rows with a deadline, by row and latest first, and what a present staged
/// for them.
#[derive(Default)]
pub(crate) struct Deadlines {
    /// The serial of the last present published.
    since: u64,
    by_row: OrderedMap<RowKey, Tick>,
    by_end: OrderedMap<(Reverse<Tick>, RowKey), ()>,
    /// The most rows the maps have held since they were made.
    peak: usize,
    /// Each row's new deadline, read before publication; none for a removal.
    staged: Vec<(RowKey, Option<Tick>)>,
    /// What is staged is every row: the maps start over.
    restart: bool,
    /// The latest deadline of the rows the latest present left.
    latest: Option<Tick>,
    #[cfg(debug_assertions)]
    fault: Option<DeadlineFault>,
    /// The last changes published, which a seeded keeper sets again.
    #[cfg(debug_assertions)]
    replay: Vec<(RowKey, Option<Tick>)>,
    /// Deadlines read, entries set and entries copied, in a development build.
    #[cfg(debug_assertions)]
    work: u64,
}

/// A map's entries, in fresh storage.
fn copied<K: Ord + Clone, V: Clone>(map: &OrderedMap<K, V>) -> OrderedMap<K, V> {
    let mut out = OrderedMap::new();
    for (key, value) in map.iter() {
        out.insert(key.clone(), value.clone());
    }
    out
}

impl Deadlines {
    fn new(_registration: &Registration) -> Deadlines {
        Deadlines {
            #[cfg(debug_assertions)]
            fault: _registration.deadline_fault,
            ..Deadlines::default()
        }
    }

    /// A copy whose maps are its own, for a store whose state another shares.
    fn copy(&self) -> Deadlines {
        Deadlines {
            since: self.since,
            by_row: copied(&self.by_row),
            by_end: copied(&self.by_end),
            peak: self.by_row.len(),
            latest: self.latest,
            #[cfg(debug_assertions)]
            fault: self.fault,
            #[cfg(debug_assertions)]
            work: self.work,
            ..Deadlines::default()
        }
    }

    #[cfg(debug_assertions)]
    fn seeded(&self, fault: DeadlineFault) -> bool {
        self.fault == Some(fault)
    }

    /// The latest deadline, once the store's latest present is published.
    fn latest(&self, looks: &Looks) -> Option<Tick> {
        self.latest.filter(|_| self.since == looks.serial())
    }

    fn set(&mut self, key: RowKey, end: Option<Tick>) {
        #[cfg(debug_assertions)]
        {
            self.work += 1;
            if self.seeded(DeadlineFault::KeptAfterRemoval) && end.is_none() {
                return;
            }
        }
        #[cfg(debug_assertions)]
        let end = match self.seeded(DeadlineFault::OneTickEarly) {
            true => end.map(|e| Tick(e.0.saturating_sub(1))),
            false => end,
        };
        if let Some(old) = self.by_row.remove(&key) {
            self.by_end.remove(&(Reverse(old), key.clone()));
        }
        if let Some(end) = end {
            self.by_row.insert(key.clone(), end);
            self.by_end.insert((Reverse(end), key), ());
            self.peak = self.peak.max(self.by_row.len());
        }
    }

    /// Makes the maps again once they hold a quarter of the rows they were made
    /// for, and gives the staging what the next present needs.
    fn contract(&mut self, batch: usize) {
        #[cfg(debug_assertions)]
        if self.seeded(DeadlineFault::KeepsStorage) {
            return;
        }
        let held = self.by_row.len();
        if self.peak > 4 * held.max(4) {
            (self.by_row, self.by_end) = (copied(&self.by_row), copied(&self.by_end));
            self.peak = held;
            #[cfg(debug_assertions)]
            {
                self.work += 2 * held as u64;
            }
        }
        if self.staged.capacity() > 4 * batch.max(4) {
            self.staged = Vec::new();
        }
    }
}

/// A store's state, made at its first present and unshared before it changes.
fn kept<'a>(
    slot: &'a mut Option<Rc<dyn Any>>,
    registration: Option<&Registration>,
) -> &'a mut Deadlines {
    let shared = slot.as_mut().is_none_or(|s| Rc::get_mut(s).is_none());
    if shared {
        let held = slot.as_deref().and_then(|s| s.downcast_ref::<Deadlines>());
        let made = match (held, registration) {
            (Some(held), _) => held.copy(),
            (None, Some(registration)) => Deadlines::new(registration),
            (None, None) => unreachable!("a present stages before it publishes"),
        };
        *slot = Some(Rc::new(made));
    }
    let state = slot.as_mut().and_then(Rc::get_mut);
    let state = state.and_then(|s| s.downcast_mut::<Deadlines>());
    state.expect("the deadlines' state")
}

/// A store's state, to read.
fn read(slot: &Option<Rc<dyn Any>>) -> Option<&Deadlines> {
    slot.as_deref().and_then(|s| s.downcast_ref::<Deadlines>())
}

/// Reads the deadline of each row the present adds or changes, and each it
/// removes, into the staging; every row's, when the index has missed a present
/// or the store was emptied. Changes nothing a reader sees.
fn stage(scopes: &mut Scopes, looks: &Looks, judging: &[(usize, usize)], r: &Registration) {
    let state = kept(&mut scopes.deadlines, Some(r));
    let mut staged = std::mem::take(&mut state.staged);
    let restart = state.since != looks.serial();
    #[cfg(debug_assertions)]
    let restart = restart || state.seeded(DeadlineFault::RereadsEveryRow);
    staged.clear();
    if restart {
        looks.each_row(|key, value| {
            let end = value.until();
            #[cfg(not(debug_assertions))]
            if end.is_none() {
                return;
            }
            staged.push((key.clone(), end));
        });
    }
    #[cfg(not(debug_assertions))]
    let has_rows = !state.by_row.is_empty();
    let _ = state;
    #[cfg(not(debug_assertions))]
    let existing = has_rows.then(|| read(&scopes.deadlines).unwrap());
    scopes.each_staged(judging, |key, value| {
        let end = value.until();
        #[cfg(not(debug_assertions))]
        if end.is_none() && existing.is_none_or(|d| !d.by_row.contains_key(key)) {
            return;
        }
        staged.push((key.clone(), end));
    });
    looks.each_removal(|key| staged.push((key.clone(), None)));
    let state = kept(&mut scopes.deadlines, Some(r));
    #[cfg(debug_assertions)]
    {
        state.work += staged.len() as u64;
    }
    (state.staged, state.restart) = (staged, restart);
}

/// Sets what the present staged into the index, as the present publishes its
/// looks.
fn publish(scopes: &mut Scopes, looks: &Looks) {
    let state = kept(&mut scopes.deadlines, None);
    if std::mem::take(&mut state.restart) {
        (state.by_row, state.by_end, state.peak) = Default::default();
    }
    let mut staged = std::mem::take(&mut state.staged);
    let batch = staged.len();
    #[cfg(debug_assertions)]
    if state.seeded(DeadlineFault::ReplaysLastBatch) && batch > 0 {
        let replay = std::mem::replace(&mut state.replay, staged.clone());
        replay
            .into_iter()
            .for_each(|(key, end)| state.set(key, end));
    }
    staged.drain(..).for_each(|(key, end)| state.set(key, end));
    state.staged = staged;
    state.contract(batch);
    state.since = looks.serial();
    state.latest = state.by_end.first_key_value().map(|((end, _), _)| end.0);
}

/// The latest deadline among a view's overlay: as many rows as its last run
/// declared.
fn view_until(looks: &Looks) -> Option<Tick> {
    let mut latest = None;
    looks.each_row(|_, value| latest = latest.max(value.until()));
    latest
}

/// Whether a frame of `view` between the ticks last presented can show a track
/// before its end: the world is not paused, and the latest deadline of the
/// world's looks or of the view's overlay is at or after the tick last run. A
/// track that ends at tick 40 moves through tick 40, and not once tick 41 has
/// run.
fn moving(sim: &Sim, view: &View) -> bool {
    let (paused, overlay) = (sim.is_paused(), true);
    #[cfg(debug_assertions)]
    let (paused, overlay) = {
        let fault = sim.world.schema.registration.deadline_fault;
        let seeded = |f| fault == Some(f);
        let paused = paused && !seeded(DeadlineFault::MovesWhilePaused);
        (paused, overlay && !seeded(DeadlineFault::IgnoresOverlay))
    };
    let last = sim.tick().0.saturating_sub(1);
    let moves = |end: Option<Tick>| end.is_some_and(|end| end.0 >= last);
    !paused && (moves(sim.looks_until()) || overlay && moves(view_until(view.looks())))
}

impl Sim {
    /// The latest [`crate::Look::until`] among the looks the latest present left:
    /// when every track has ended. `None` when none has a deadline, or when no
    /// list that declares `tracks:` is registered.
    pub fn looks_until(&self) -> Option<Tick> {
        read(&self.scopes.deadlines).and_then(|kept| kept.latest(self.looks()))
    }

    /// Whether a frame of `view` can show a track before its end, while the
    /// world is not paused: none in a game that registers no tracked list.
    #[inline]
    pub fn tracks_moving(&self, view: &View) -> bool {
        let keep = self.world.schema.tracks.first();
        keep.is_some_and(|keep| (keep.moving)(self, view))
    }

    /// The looks [`Sim::tracks_moving`] waits for in the world's looks, latest
    /// first.
    #[cfg(debug_assertions)]
    pub(crate) fn running(&self) -> impl Iterator<Item = (&crate::Owner, u64, Tick)> {
        let last = Tick(self.tick().0.saturating_sub(1));
        let moving = !self.is_paused() && self.looks_until().is_some_and(|end| end >= last);
        let kept = read(&self.scopes.deadlines).filter(|_| moving);
        let rows = kept.into_iter().flat_map(|kept| kept.by_end.keys());
        let rows = rows.take_while(move |(end, _)| end.0 >= last);
        rows.map(|(end, (owner, look))| (owner, *look, end.0))
    }

    /// The deadlines read, entries set and entries copied, in a development
    /// build.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn deadline_work(&self) -> u64 {
        read(&self.scopes.deadlines).map_or(0, |kept| kept.work)
    }

    /// The rows the deadlines' storage was made for: the index's and the
    /// staging's.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn deadline_storage(&self) -> usize {
        let kept = read(&self.scopes.deadlines);
        kept.map_or(0, |kept| kept.peak + kept.staged.capacity())
    }
}

impl Registration {
    /// Breaks the deadlines a tracked list installed, on purpose, for a check to
    /// refuse.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_deadlines(mut self, fault: DeadlineFault) -> Self {
        self.deadline_fault = Some(fault);
        self
    }
}

/// What the deadlines publish: the latest, and each row's, latest first.
#[cfg(test)]
pub(crate) fn seen(scopes: &Scopes, looks: &Looks) -> (Option<Tick>, Vec<(RowKey, Tick)>) {
    let kept = read(&scopes.deadlines);
    let rows = kept.map_or(Vec::new(), |kept| {
        let rows = kept.by_end.keys();
        rows.map(|(end, key)| (key.clone(), end.0)).collect()
    });
    (kept.and_then(|kept| kept.latest(looks)), rows)
}
