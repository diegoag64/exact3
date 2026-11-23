//! The look store (LLP 1183.000 F1): what `present` and `view` declared, by owner
//! and look, with the value each row had before the latest present changed it.

use crate::math::Lerp;
use crate::registry::Look;
use crate::Tick;
use exact_game_store::Entity;
use exact_game_store::Indexed;
use exact_game_store::PreparedMap;
use std::any::Any;
use std::rc::Rc;

/// A look without its type.
pub(crate) trait LookValue: Any {
    fn same(&self, other: &dyn LookValue) -> bool;
    fn boxed(&self) -> Box<dyn LookValue>;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn clear(&mut self);
    #[cfg(debug_assertions)]
    fn until(&self) -> Option<Tick>;
}

pub(crate) struct Buffer<L>(pub Option<L>);
pub(crate) fn boxed<L: Look>(value: L) -> Box<dyn LookValue> {
    Box::new(Buffer(Some(value)))
}
impl<L: Look> LookValue for Buffer<L> {
    fn same(&self, other: &dyn LookValue) -> bool {
        other.as_any().downcast_ref::<L>() == self.0.as_ref()
    }
    fn boxed(&self) -> Box<dyn LookValue> {
        Box::new(Buffer(self.0.clone()))
    }
    fn as_any(&self) -> &dyn Any {
        self.0.as_ref().expect("a committed look holds its value")
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn clear(&mut self) {
        self.0.take();
    }
    #[cfg(debug_assertions)]
    fn until(&self) -> Option<Tick> {
        self.0.as_ref().and_then(Look::until)
    }
}

impl Clone for Box<dyn LookValue> {
    fn clone(&self) -> Self {
        self.boxed()
    }
}
pub(crate) type Declaration = (RowKey, Box<dyn LookValue>, Resolved);
#[derive(Clone, Default)]
pub(crate) struct Resolved {
    pub slot: Option<usize>,
    pub changed: bool,
    insert: usize,
    spare: Option<Box<dyn LookValue>>,
}

/// What a look is on: an entity, or an instance a scope declared under a key. An
/// instance is not an entity and takes no entity index.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    Entity(Entity),
    Instance {
        /// The owner namespace and entity index; the world uses `u32::MAX`.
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
#[derive(Clone, PartialEq, Eq)]
struct Logged {
    serial: u64,
    key: RowKey,
    change: Change,
}

/// A row's key: its owner and its look's id.
pub(crate) type RowKey = (Owner, u64);

#[derive(Clone)]
struct Row {
    value: Box<dyn LookValue>,
    /// The value before the present numbered `changed` replaced it.
    before: Option<Box<dyn LookValue>>,
    changed: u64,
    scope: Option<(u32, u32)>,
}

impl Row {
    fn before(&self, serial: u64) -> Option<&dyn LookValue> {
        self.before.as_deref().filter(|_| self.changed == serial)
    }
    fn same(&self, other: &Self, serial: u64, other_serial: u64) -> bool {
        self.value.same(&*other.value)
            && match (self.before(serial), other.before(other_serial)) {
                (Some(a), Some(b)) => a.same(b),
                (None, None) => true,
                _ => false,
            }
    }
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
#[derive(Clone, Default)]
pub struct Looks {
    rows: Indexed<RowKey, Row>,
    instances: PreparedMap<Owner, ((u32, u32), usize)>,
    epoch: u64,
    preparing: u64,
    pending: Vec<Logged>,
    removals: Vec<usize>,
    retired: Vec<Row>,
    touched: Vec<u64>,
    serial: u64,
    /// The serial at which the store was last emptied.
    emptied: u64,
    log: Vec<Logged>,
    breaks: Vec<Entity>,
    /// Deadlines derived from row values; the latest is the final entry.
    #[cfg(debug_assertions)]
    pub(crate) tracks: PreparedMap<(Tick, RowKey), ()>,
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
        self.instances = PreparedMap::default();
        self.log.clear();
        self.serial += 1;
        self.emptied = self.serial;
        #[cfg(debug_assertions)]
        {
            self.tracks = PreparedMap::default();
        }
    }

    /// Latest end among the looks held; `None` when none declares a deadline.
    #[cfg(debug_assertions)]
    pub fn until(&self) -> Option<Tick> {
        self.tracks.keys().last().map(|(end, _)| *end)
    }

    /// Looks whose declared deadlines are later than `now`.
    #[cfg(debug_assertions)]
    pub fn running(&self, now: Tick) -> impl Iterator<Item = (&Owner, u64, Tick)> {
        self.tracks
            .keys()
            .collect::<Vec<_>>()
            .into_iter()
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

    /// Applies an overlay row by row; an interrupted view starts its store over.
    pub(crate) fn apply(
        &mut self,
        old: &[RowKey],
        new: Vec<Declaration>,
        delta: &mut Delta,
        log_kept: bool,
    ) -> Vec<RowKey> {
        let mut keys = Vec::with_capacity(new.len());
        for (key, mut value, _) in new {
            self.prepare(self.serial);
            let slot = self.locate(&key);
            let changed = slot.is_none_or(|slot| self.judge(slot, &*value).1);
            let mut resolved = self.prepare_row(&key, &*value, (slot, changed), None, false);
            self.record_declaration(&key, &resolved, delta, log_kept);
            self.reserve_publish();
            self.publish(&mut value, &mut resolved, None);
            self.publish_tail();
            self.retire();
            keys.push(key);
        }
        self.prepare(self.serial);
        for key in old.iter().filter(|key| !keys.contains(key)) {
            self.remove(key, None, delta);
        }
        self.reserve_publish();
        self.publish_tail();
        self.retire();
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

    pub(crate) fn searches(&self) -> u64 {
        self.rows.searches()
    }
    pub(crate) fn locate(&self, key: &RowKey) -> Option<usize> {
        self.rows.locate(key)
    }
    pub(crate) fn judge(&self, slot: usize, value: &dyn LookValue) -> (Option<(u32, u32)>, bool) {
        let row = self.rows.at(slot);
        (row.scope, !row.value.same(value))
    }
    pub(crate) fn instance_scope(&self, owner: &Owner) -> Option<(u32, u32)> {
        self.instances.get(owner).map(|(scope, _)| *scope)
    }
    pub(crate) fn prepare(&mut self, serial: u64) {
        self.epoch += 1;
        self.preparing = serial;
        self.pending.clear();
        self.removals.clear();
        self.retired.clear();
        self.rows.prepare();
    }
    pub(crate) fn prepare_row(
        &mut self,
        key: &RowKey,
        value: &dyn LookValue,
        (slot, changed): (Option<usize>, bool),
        scope: Option<(u32, u32)>,
        late_clone: bool,
    ) -> Resolved {
        let spare = if late_clone {
            None
        } else {
            match slot {
                None => Some(value.boxed()),
                Some(i) if changed && self.rows.at(i).before.is_none() => {
                    Some(self.rows.at(i).value.boxed())
                }
                _ => None,
            }
        };
        #[cfg(debug_assertions)]
        if changed {
            let end = value.until();
            if let Some(old) = slot.and_then(|i| self.rows.at(i).value.until()) {
                self.tracks.remove(self.epoch, &(old, key.clone()));
            }
            if let Some(end) = end {
                self.tracks.insert(self.epoch, (end, key.clone()), ());
            }
        }
        let insert = slot.unwrap_or_else(|| self.rows.prepare_insert(key.clone()));
        if self.touched.len() <= insert {
            self.touched.resize(insert + 1, 0);
        }
        self.touched[insert] = self.epoch;
        if let (Owner::Instance { .. }, Some(scope)) = (&key.0, scope) {
            let count = self
                .instances
                .planned(self.epoch, &key.0)
                .map_or(0, |(_, n)| *n)
                + usize::from(slot.is_none());
            self.instances
                .insert(self.epoch, key.0.clone(), (scope, count));
        }
        Resolved {
            slot,
            changed,
            insert,
            spare,
        }
    }
    pub(crate) fn publish(
        &mut self,
        value: &mut Box<dyn LookValue>,
        resolved: &mut Resolved,
        scope: Option<(u32, u32)>,
    ) {
        match resolved.slot {
            Some(slot) => {
                let row = self.rows.at_mut(slot);
                row.scope = scope;
                if resolved.changed {
                    #[cfg(debug_assertions)]
                    if row.before.is_none() && resolved.spare.is_none() {
                        resolved.spare = Some(row.value.boxed());
                    }
                    std::mem::swap(&mut row.value, value);
                    if let Some(before) = &mut row.before {
                        std::mem::swap(before, value);
                    } else {
                        row.before = resolved.spare.take();
                    }
                    row.changed = self.preparing;
                }
            }
            None => {
                #[cfg(debug_assertions)]
                if resolved.spare.is_none() {
                    resolved.spare = Some(value.boxed());
                }
                self.rows.publish_insert(
                    resolved.insert,
                    Row {
                        value: resolved.spare.take().expect("an insertion is prepared"),
                        before: None,
                        changed: self.preparing,
                        scope,
                    },
                );
            }
        }
    }
    pub(crate) fn reserve_publish(&mut self) {
        #[cfg(debug_assertions)]
        self.tracks.contract(self.epoch, false);
        self.log.reserve(self.pending.len());
        self.retired.reserve(self.removals.len());
    }
    pub(crate) fn publish_tail(&mut self) {
        for slot in self.removals.drain(..) {
            self.retired.push(self.rows.publish_remove(slot));
        }
        self.rows.publish();
        self.instances.commit(self.epoch);
        #[cfg(debug_assertions)]
        self.tracks.commit(self.epoch);
        self.log.append(&mut self.pending);
    }
    pub(crate) fn retire(&mut self) {
        self.rows.retire();
        self.instances.retire();
        #[cfg(debug_assertions)]
        self.tracks.retire();
        self.retired.clear();
    }
    pub(crate) fn record_declaration(
        &mut self,
        key: &RowKey,
        resolved: &Resolved,
        delta: &mut Delta,
        log_kept: bool,
    ) {
        let (count, change) = match (resolved.slot, resolved.changed) {
            (None, _) => (&mut delta.added, Some(Change::Added)),
            (_, true) => (&mut delta.changed, Some(Change::Changed)),
            _ => (&mut delta.kept, log_kept.then_some(Change::Changed)),
        };
        *count += 1;
        if let Some(change) = change {
            self.record(key, change);
        }
    }
    pub(crate) fn remove(&mut self, key: &RowKey, scope: Option<(u32, u32)>, delta: &mut Delta) {
        let Some(slot) = self.rows.locate(key) else {
            return;
        };
        let row = self.rows.at(slot);
        if row.scope != scope || self.touched.get(slot) == Some(&self.epoch) {
            return;
        }
        #[cfg(debug_assertions)]
        if let Some(end) = row.value.until() {
            self.tracks.remove(self.epoch, &(end, key.clone()));
        }
        self.rows.prepare_remove(key);
        self.removals.push(slot);
        if let Some((owner, count)) = self.instances.planned(self.epoch, &key.0).copied() {
            if count == 1 {
                self.instances.remove(self.epoch, &key.0);
                self.instances.contract(self.epoch, false);
            } else {
                self.instances
                    .insert(self.epoch, key.0.clone(), (owner, count - 1));
            }
        }
        delta.removed += 1;
        self.record(key, Change::Removed);
    }
    pub(crate) fn record(&mut self, key: &RowKey, change: Change) {
        self.pending.push(Logged {
            serial: self.preparing,
            key: key.clone(),
            change,
        });
    }

    /// The first row whose value differs between two stores, or is in one only.
    pub(crate) fn first_unlike(&self, other: &Looks) -> Option<RowKey> {
        for (a, b) in self.rows.iter().zip(other.rows.iter()) {
            let (key, row) = a;
            let (other_key, other_row) = b;
            if key != other_key
                || row.changed != other_row.changed
                || !row.same(other_row, self.serial, other.serial)
            {
                return Some(key.clone());
            }
        }
        if self.rows.len() != other.rows.len() {
            return self
                .rows
                .keys()
                .nth(other.rows.len())
                .or_else(|| other.rows.keys().nth(self.rows.len()))
                .cloned();
        }
        for i in 0..self.log.len().max(other.log.len()) {
            if self.log.get(i) != other.log.get(i) {
                return self
                    .log
                    .get(i)
                    .or_else(|| other.log.get(i))
                    .map(|e| e.key.clone());
            }
        }
        if (self.serial, self.emptied, &self.breaks) != (other.serial, other.emptied, &other.breaks)
        {
            return Some(self.rows.keys().next().cloned().unwrap_or_else(|| {
                (
                    Owner::Instance {
                        scope: (0, u32::MAX),
                        key: Rc::from([]),
                    },
                    0,
                )
            }));
        }
        None
    }
}

/// Equal when both hold the same rows with the same values, and the same values
/// before for the rows their latest presents changed.
impl PartialEq for Looks {
    fn eq(&self, other: &Looks) -> bool {
        self.rows.len() == other.rows.len()
            && self
                .rows
                .iter()
                .zip(other.rows.iter())
                .all(|((ka, a), (kb, b))| ka == kb && a.same(b, self.serial, other.serial))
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

#[cfg(test)]
#[path = "tests/look_proof.rs"]
mod proof_tests;
