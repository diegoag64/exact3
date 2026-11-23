//! The look store (LLP 1183.000 F1): what `present` and `view` declared, by owner
//! and look, with the value each row had before the latest present changed it.

use crate::math::Lerp;
use crate::registry::Look;
use crate::Tick;
use exact_game_data::OrderedMap;
use exact_game_store::Entity;
use std::any::Any;
#[cfg(debug_assertions)]
use std::collections::BTreeSet;
use std::rc::Rc;

/// A look without its type.
pub(crate) trait LookValue: Any {
    fn same(&self, other: &dyn LookValue) -> bool;
    fn boxed(&self) -> Box<dyn LookValue>;
    fn as_any(&self) -> &dyn Any;
    #[cfg(debug_assertions)]
    fn until(&self) -> Option<Tick>;
}

impl<L: Look> LookValue for L {
    fn same(&self, other: &dyn LookValue) -> bool {
        other.as_any().downcast_ref::<L>() == Some(self)
    }
    fn boxed(&self) -> Box<dyn LookValue> {
        Box::new(self.clone())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    #[cfg(debug_assertions)]
    fn until(&self) -> Option<Tick> {
        Look::until(self)
    }
}

/// What a look is on: an entity, or an instance a scope declared under a key. An
/// instance is not an entity and takes no entity index.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    Entity(Entity),
    Instance {
        /// The scope that declared it: its group and its place in the group.
        scope: (u32, u32),
        /// The key's canonical bytes.
        key: Rc<[u8]>,
    },
}

/// What a present did to a look row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Changed,
    Removed,
}

/// One row that a present added, changed or removed: its owner and its look's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookChange<'a> {
    pub owner: &'a Owner,
    pub look: u64,
    pub change: Change,
}

/// One entry of the log of what presents did.
#[derive(Clone)]
struct Logged {
    serial: u64,
    key: RowKey,
    change: Change,
}

/// A row's key: its owner and its look's id.
pub(crate) type RowKey = (Owner, u64);

struct Row {
    value: Box<dyn LookValue>,
    /// The value before the present numbered `changed` replaced it.
    before: Option<Box<dyn LookValue>>,
    changed: u64,
}

/// How one application of a scope's declarations changed the store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Delta {
    pub added: u64,
    pub changed: u64,
    pub removed: u64,
    pub kept: u64,
}

/// Looks by owner. A frame interpolates a row between the value it had before the
/// latest present and the value it has now.
///
/// A consumer that draws them keeps the serial it has read up to and asks for
/// what changed since ([`Looks::changes`]), so its work follows the rows a present
/// changed and not the rows there are.
#[derive(Default)]
pub struct Looks {
    rows: OrderedMap<RowKey, Row>,
    /// The number of the latest present, or of the emptying after it.
    serial: u64,
    /// The serial at which the store was last emptied.
    emptied: u64,
    /// What the latest two presents did, in the order they did it.
    log: Vec<Logged>,
    breaks: Vec<Entity>,
    /// Deadlines derived from row values; the latest is the final entry.
    #[cfg(debug_assertions)]
    tracks: BTreeSet<(Tick, RowKey)>,
}

impl Looks {
    /// Starts a present: rows changed by the one before no longer have a value
    /// before, and what the present before that one did is forgotten.
    pub(crate) fn begin(&mut self, breaks: Vec<Entity>) {
        self.serial += 1;
        let forgotten = self.log.partition_point(|e| e.serial + 1 < self.serial);
        self.log.drain(..forgotten);
        self.breaks = breaks;
    }

    /// Empties the store, as a restore does. The serial advances, so a consumer
    /// that read up to any earlier serial starts over.
    pub(crate) fn clear(&mut self) {
        self.rows.clear();
        self.log.clear();
        self.serial += 1;
        self.emptied = self.serial;
        #[cfg(debug_assertions)]
        self.tracks.clear();
    }

    /// Latest end among the looks held; `None` when none declares a deadline.
    #[cfg(debug_assertions)]
    pub fn until(&self) -> Option<Tick> {
        self.tracks.last().map(|(end, _)| *end)
    }

    #[cfg(debug_assertions)]
    pub(crate) fn forget_tracks(&mut self) {
        self.tracks.clear();
    }

    /// Looks whose declared deadlines are later than `now`.
    #[cfg(debug_assertions)]
    pub fn running(&self, now: Tick) -> impl Iterator<Item = (&Owner, u64, Tick)> {
        self.tracks
            .iter()
            .rev()
            .take_while(move |(end, _)| *end > now)
            .map(|(end, (owner, look))| (owner, *look, *end))
    }

    /// The number of the latest present. It only grows; a restore advances it too.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Whether a consumer that read up to `since` must start over: drop the rows it
    /// holds and take every row as added. That is so when the store was emptied
    /// after `since` (a restore), or when more than two presents have run since,
    /// because a removed row is remembered through the present after the one that
    /// removed it and no longer.
    pub fn starts_over(&self, since: u64) -> bool {
        since < self.emptied || since + 2 < self.serial
    }

    /// The rows that presents after `since` added, changed and removed, in the
    /// order they did, each once. A consumer calls it after each present, or after
    /// each `Sim::advance` (which presents twice), with the serial it read up to,
    /// and then keeps [`Looks::serial`]. It costs the rows that changed.
    ///
    /// When [`Looks::starts_over`], it yields every row there is, as added.
    pub fn changes(&self, since: u64) -> impl Iterator<Item = LookChange<'_>> {
        let over = self.starts_over(since);
        let all = over.then(|| self.rows.keys()).into_iter().flatten();
        let from = match over {
            true => self.log.len(),
            false => self.log.partition_point(|e| e.serial <= since),
        };
        let added = all.map(|(owner, look)| LookChange {
            owner,
            look: *look,
            change: Change::Added,
        });
        added.chain(self.log[from..].iter().map(|e| LookChange {
            owner: &e.key.0,
            look: e.key.1,
            change: e.change,
        }))
    }

    /// Makes a scope's rows what it declares now: `new` replaces `old`, and what
    /// is no longer declared is removed. Returns the keys declared. `log_kept`
    /// logs a row declared again with an equal value as changed (a seeded fault).
    pub(crate) fn apply(
        &mut self,
        old: &[RowKey],
        new: Vec<(RowKey, Box<dyn LookValue>)>,
        delta: &mut Delta,
        log_kept: bool,
    ) -> Vec<RowKey> {
        let serial = self.serial;
        let mut keys = Vec::with_capacity(new.len());
        let mut log = |key: &RowKey, change| {
            let key = key.clone();
            self.log.push(Logged {
                serial,
                key,
                change,
            })
        };
        for (key, value) in new {
            #[cfg(debug_assertions)]
            {
                if let Some(end) = self.rows.get(&key).and_then(|r| r.value.until()) {
                    self.tracks.remove(&(end, key.clone()));
                }
                if let Some(end) = value.until() {
                    self.tracks.insert((end, key.clone()));
                }
            }
            match self.rows.get_mut(&key) {
                Some(row) if row.value.same(&*value) => {
                    delta.kept += 1;
                    if log_kept {
                        log(&key, Change::Changed);
                    }
                }
                Some(row) => {
                    row.before = Some(std::mem::replace(&mut row.value, value));
                    row.changed = serial;
                    delta.changed += 1;
                    log(&key, Change::Changed);
                }
                None => {
                    let row = Row {
                        value,
                        before: None,
                        changed: serial,
                    };
                    self.rows.insert(key.clone(), row);
                    delta.added += 1;
                    log(&key, Change::Added);
                }
            }
            keys.push(key);
        }
        for key in old.iter().filter(|key| !keys.contains(key)) {
            #[cfg(debug_assertions)]
            if let Some(end) = self.rows.get(key).and_then(|r| r.value.until()) {
                self.tracks.remove(&(end, key.clone()));
            }
            self.rows.remove(key);
            delta.removed += 1;
            log(key, Change::Removed);
        }
        keys
    }

    /// A row's value, and the value it had before the latest present changed it:
    /// `None` when that present left the row as it was, or added it. The owner is
    /// an entity or an instance.
    pub fn row<L: Look>(&self, owner: &Owner) -> Option<(&L, Option<&L>)> {
        let row = self.rows.get(&(owner.clone(), L::ID))?;
        let before = row.before.as_ref().filter(|_| row.changed == self.serial);
        let before = before.and_then(|before| before.as_any().downcast_ref());
        Some((row.value.as_any().downcast_ref()?, before))
    }

    /// An entity's look.
    pub fn get<L: Look>(&self, entity: Entity) -> Option<&L> {
        Some(self.row(&Owner::Entity(entity))?.0)
    }

    /// The value an entity's look had before the latest present changed it. `None`
    /// when the latest present left it as it was, or added it.
    pub fn before<L: Look>(&self, entity: Entity) -> Option<&L> {
        self.row(&Owner::Entity(entity))?.1
    }

    /// Every instance that has the look `L`, with its owner.
    pub fn instances<L: Look>(&self) -> impl Iterator<Item = (&Owner, &L)> {
        self.rows.iter().filter_map(|((owner, id), row)| {
            let instance = matches!(owner, Owner::Instance { .. }) && *id == L::ID;
            instance.then(|| row.value.as_any().downcast_ref().map(|look| (owner, look)))?
        })
    }

    /// How many rows the store holds.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The entities whose pose broke at the latest present: spawned or teleported
    /// since the one before.
    pub fn breaks(&self) -> &[Entity] {
        &self.breaks
    }

    /// The first row whose value differs between two stores, or is in one only.
    pub(crate) fn first_unlike(&self, other: &Looks) -> Option<RowKey> {
        let unlike = |a: &Looks, b: &Looks| {
            a.rows.iter().find_map(|(key, row)| {
                let same = b
                    .rows
                    .get(key)
                    .is_some_and(|other| other.value.same(&*row.value));
                (!same).then(|| key.clone())
            })
        };
        unlike(self, other).or_else(|| unlike(other, self))
    }
}

impl Clone for Looks {
    fn clone(&self) -> Looks {
        let row = |row: &Row| Row {
            value: row.value.boxed(),
            before: row
                .before
                .as_ref()
                .filter(|_| row.changed == self.serial)
                .map(|b| b.boxed()),
            changed: row.changed,
        };
        let mut rows = OrderedMap::new();
        for (key, value) in self.rows.iter() {
            rows.insert(key.clone(), row(value));
        }
        Looks {
            rows,
            serial: self.serial,
            emptied: self.emptied,
            log: self.log.clone(),
            breaks: self.breaks.clone(),
            #[cfg(debug_assertions)]
            tracks: self.tracks.clone(),
        }
    }
}

/// Equal when both hold the same rows with the same values, and the same values
/// before for the rows their latest presents changed.
impl PartialEq for Looks {
    fn eq(&self, other: &Looks) -> bool {
        let before = |looks: &Looks, row: &Row| {
            row.before
                .as_ref()
                .filter(|_| row.changed == looks.serial)
                .map(|b| b.boxed())
        };
        self.rows.len() == other.rows.len()
            && self
                .rows
                .iter()
                .zip(other.rows.iter())
                .all(|((ka, a), (kb, b))| {
                    ka == kb
                        && a.value.same(&*b.value)
                        && match (before(self, a), before(other, b)) {
                            (Some(x), Some(y)) => x.same(&*y),
                            (None, None) => true,
                            _ => false,
                        }
                })
    }
}

/// How a track moves from its value to its target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    /// The value until the end, then the target.
    Step,
}

impl Curve {
    fn ease(self, t: f32) -> f32 {
        match self {
            Curve::Linear => t,
            Curve::EaseIn => t * t,
            Curve::EaseOut => t * (2.0 - t),
            Curve::EaseInOut => t * t * (3.0 - 2.0 * t),
            Curve::Step => (t >= 1.0) as u8 as f32,
        }
    }
}

/// A look value that moves on its own: a value, a target, a start tick, a duration
/// in ticks and a curve. It is written once, when its cause happens; a frame
/// evaluates it, and nothing rewrites it each tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track<T> {
    pub value: T,
    pub target: T,
    pub start: Tick,
    pub ticks: u32,
    pub curve: Curve,
}

impl<T: Lerp> Track<T> {
    /// A track that stays at one value.
    pub fn constant(value: T) -> Self {
        Track {
            value,
            target: value,
            start: Tick(0),
            ticks: 0,
            curve: Curve::Linear,
        }
    }

    /// The tick the track reaches its target at.
    pub fn ends(&self) -> Tick {
        Tick(self.start.0 + self.ticks as u64)
    }

    /// The track's value at a tick and a phase between it and the next, in `0..1`.
    pub fn at(&self, tick: Tick, phase: f32) -> T {
        let elapsed = tick.0.saturating_sub(self.start.0) as f32 + phase;
        let t = if tick < self.start {
            0.0
        } else if elapsed >= self.ticks as f32 {
            1.0
        } else {
            elapsed / self.ticks as f32
        };
        self.value.lerp(self.target, self.curve.ease(t))
    }
}
