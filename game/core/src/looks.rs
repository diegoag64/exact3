//! The look store (LLP 1183.000 F1): what `present` and `view` declared, by owner
//! and look, with the value each row had before the latest present changed it.

use crate::math::{Lerp, Pose, Quat, Vec2, Vec3};
use crate::registry::Look;
use crate::{Data, Tick};
use exact_game_store::{Entity, Indexed, PreparedMap};
use std::any::Any;
use std::rc::Rc;

/// A look without its type.
pub(crate) trait LookValue: Any {
    fn same(&self, other: &dyn LookValue) -> bool;
    fn boxed(&self) -> Box<dyn LookValue>;
    fn as_any(&self) -> &dyn Any;
    fn clear(&mut self);
    #[cfg(debug_assertions)]
    fn until(&self) -> Option<Tick>;
}

pub(crate) type Erased = Box<dyn LookValue>;

pub(crate) struct Buffer<L>(pub Option<L>);
pub(crate) fn boxed<L: Look>(value: L) -> Erased {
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
    fn clear(&mut self) {
        self.0.take();
    }
    #[cfg(debug_assertions)]
    fn until(&self) -> Option<Tick> {
        self.0.as_ref().and_then(Look::until)
    }
}

/// A row's value and value before, as the look `L`.
#[inline(always)]
fn typed<'r, L: Look>(
    (value, before): (&'r dyn Any, Option<&'r dyn Any>),
) -> Option<(&'r L, Option<&'r L>)> {
    Some((value.downcast_ref()?, before.and_then(|b| b.downcast_ref())))
}

impl Clone for Box<dyn LookValue> {
    fn clone(&self) -> Self {
        self.boxed()
    }
}
pub(crate) type Declaration = (RowKey, Erased, Resolved);
#[derive(Clone, Default)]
pub(crate) struct Resolved {
    pub slot: usize,
    pub born: u64,
    added: bool,
    pub changed: bool,
    pub spare: Option<Box<dyn LookValue>>,
    /// Whether the value staged equals the row at `slot` of birth `born`, when it
    /// was compared as it was staged.
    pub same: Option<bool>,
}

/// A look's entity or keyed instance; instances never allocate entity indexes.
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

impl Owner {
    /// The ordinal encoded by `ViewTick::ordered_instance` for `channel`.
    #[doc(hidden)]
    pub fn ordered_ordinal(&self, channel: &str) -> Option<u32> {
        let Self::Instance { key, .. } = self else {
            return None;
        };
        let length = u32::from_le_bytes(key.get(..4)?.try_into().ok()?) as usize;
        let name = key.get(4..4 + length)?;
        let ordinal = key.get(4 + length..8 + length)?;
        (name == channel.as_bytes())
            .then(|| u32::from_le_bytes(ordinal.try_into().expect("four ordinal bytes")))
    }
}

/// What a present did to a look row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Changed,
    Removed,
}

/// One row that a present added, changed or removed: its owner and its look's id.
///
/// It borrows the store it came from, and [`LookChange::value`] reads its row
/// there, at the slot the present recorded, without a search. Where the row is
/// stays inside the change: it cannot be copied out, built, or given another
/// owner or look (`tests/look_change.md`).
#[derive(Clone, Copy)]
pub struct LookChange<'a> {
    owner: &'a Owner,
    look: u64,
    change: Change,
    looks: &'a Looks,
    slot: RowAt,
}

impl<'a> LookChange<'a> {
    /// The row's owner.
    #[inline]
    pub fn owner(&self) -> &'a Owner {
        self.owner
    }

    /// The row's look id.
    #[inline]
    pub fn look(&self) -> u64 {
        self.look
    }

    /// Whether the row was added, changed or removed.
    #[inline]
    pub fn change(&self) -> Change {
        self.change
    }

    /// The row's value now, and its value before when the latest present changed
    /// it. `None` when `L` is not the change's look, or when a later present
    /// removed the row (its removal follows in the log).
    #[inline]
    pub fn value<L: Look>(&self) -> Option<(&'a L, Option<&'a L>)> {
        typed(self.erased(L::ID)?)
    }

    /// The row's value and value before, untyped, when `look` is the change's.
    fn erased(&self, look: u64) -> Option<(&'a dyn Any, Option<&'a dyn Any>)> {
        let row = self.row().filter(|_| look == self.look)?;
        Some(self.looks.erased(row))
    }

    fn row(&self) -> Option<&'a Row> {
        if self.slot.born == 0 {
            return self.looks.rows.get(&(self.owner.clone(), self.look));
        }
        // While the store is borrowed nothing removes or inserts a row. A slot a
        // present frees is filled no sooner than the next present, and by its end
        // the log holds no change older than the present that freed it: a slot a
        // change names holds its row, or nothing when a later present removed it.
        let row = self.looks.rows.probe(self.slot.slot)?;
        debug_assert_eq!(row.born, self.slot.born, "a change's slot holds its row");
        Some(row)
    }
}

/// The compile-fail cases of [`LookChange`], each beside its compiling twin.
#[cfg(doctest)]
#[doc = include_str!("tests/look_change.md")]
pub struct LookChangeRefusals;

impl std::fmt::Debug for LookChange<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (owner, look, change) = (self.owner, self.look, self.change);
        f.debug_struct("LookChange")
            .field("owner", owner)
            .field("look", &look)
            .field("change", &change)
            .finish()
    }
}

/// A row's slot in the look store and the epoch it was inserted at, which together
/// name one row's life. A `born` of zero names none: the row is searched for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowAt {
    slot: usize,
    born: u64,
}

impl RowAt {
    const NONE: RowAt = RowAt { slot: 0, born: 0 };
}

/// One entry of the log of what presents did.
#[derive(Clone, PartialEq, Eq)]
struct Logged {
    serial: u64,
    key: RowKey,
    change: Change,
    at: RowAt,
}

/// A row's key: its owner and its look's id.
pub(crate) type RowKey = (Owner, u64);

#[derive(Clone)]
struct Row {
    value: Box<dyn LookValue>,
    /// Insertion epoch: a retained slot is valid only for this row lifetime.
    born: u64,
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

/// Looks by owner, retaining each changed row's previous value for interpolation.
/// Consumers keep the serial they read and use [`Looks::changes`] to visit only
/// changed rows.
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
    /// Advances the serial and expires previous values and old change records.
    pub(crate) fn begin(&mut self, breaks: Vec<Entity>) {
        self.serial += 1;
        let forgotten = self.log.partition_point(|e| e.serial + 1 < self.serial);
        self.log.drain(..forgotten);
        self.breaks = breaks;
    }

    /// Empties the store and advances the serial so every consumer starts over.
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

    /// Whether `since` predates a clear or the two-present log window. Such a
    /// consumer must discard its rows and read every current row as added.
    pub fn starts_over(&self, since: u64) -> bool {
        since < self.emptied || since + 2 < self.serial
    }

    /// Changes after `since`, in publication order. Read after each present or
    /// `Sim::advance`, then retain [`Looks::serial`]. An advance may present twice;
    /// this log includes both. When [`Looks::starts_over`], yields every current
    /// row as added. Work follows the returned records.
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
            looks: self,
            slot: RowAt::NONE,
        });
        added.chain(self.log[from..].iter().map(|e| LookChange {
            owner: &e.key.0,
            look: e.key.1,
            change: e.change,
            looks: self,
            slot: e.at,
        }))
    }

    /// A row's value, and its value before when the latest present changed it.
    fn erased<'r>(&self, row: &'r Row) -> (&'r dyn Any, Option<&'r dyn Any>) {
        let before = row.before(self.serial).map(LookValue::as_any);
        (row.value.as_any(), before)
    }

    /// As [`Looks::row`], untyped.
    fn searched(&self, owner: &Owner, look: u64) -> Option<(&dyn Any, Option<&dyn Any>)> {
        Some(self.erased(self.rows.get(&(owner.clone(), look))?))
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
            let changed = slot.is_none_or(|slot| self.judge(slot, Some(&*value)).1);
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

    /// A row's current value and its value before the latest present changed it.
    /// The previous value is absent for added or unchanged rows.
    pub fn row<L: Look>(&self, owner: &Owner) -> Option<(&L, Option<&L>)> {
        typed(self.searched(owner, L::ID)?)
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

    /// Index steps the store has taken finding rows, in a development build.
    #[doc(hidden)]
    pub fn searches(&self) -> u64 {
        self.rows.searches()
    }
    pub(crate) fn locate(&self, key: &RowKey) -> Option<usize> {
        self.rows.locate(key)
    }
    pub(crate) fn resolve(
        &self,
        key: &RowKey,
        hint: &Resolved,
        stale: bool,
        search: bool,
    ) -> Option<usize> {
        if !search
            && hint.born != 0
            && self
                .rows
                .probe(hint.slot)
                .is_some_and(|row| stale || row.born == hint.born)
        {
            Some(hint.slot)
        } else {
            self.locate(key)
        }
    }
    /// A row's scope, and whether `value` differs from it.
    pub(crate) fn judge(
        &self,
        slot: usize,
        value: Option<&dyn LookValue>,
    ) -> (Option<(u32, u32)>, bool) {
        let row = self.rows.at(slot);
        (row.scope, value.is_some_and(|value| !row.value.same(value)))
    }
    /// The value of the row a declaration's retained slot names; `None` when the
    /// slot no longer names that row. `any` is a seeded fault: any row.
    pub(crate) fn prejudged(&self, hint: &Resolved, any: bool) -> Option<&dyn LookValue> {
        if hint.born == 0 {
            return None;
        }
        let row = self.rows.probe(hint.slot);
        let row = row.filter(|row| any || hint.born == row.born)?;
        Some(&*row.value)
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
            slot: insert,
            born: slot.map_or(self.epoch, |i| self.rows.at(i).born),
            added: slot.is_none(),
            changed,
            spare,
            same: None,
        }
    }
    pub(crate) fn publish(
        &mut self,
        value: &mut Box<dyn LookValue>,
        resolved: &mut Resolved,
        scope: Option<(u32, u32)>,
    ) {
        if !resolved.added {
            let row = self.rows.at_mut(resolved.slot);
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
        } else {
            #[cfg(debug_assertions)]
            if resolved.spare.is_none() {
                resolved.spare = Some(value.boxed());
            }
            self.rows.publish_insert(
                resolved.slot,
                Row {
                    born: resolved.born,
                    value: resolved.spare.take().expect("an insertion is prepared"),
                    before: None,
                    changed: self.preparing,
                    scope,
                },
            );
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn seed_publication_birth(&self, resolved: &mut Resolved) {
        if resolved.added {
            resolved.born = self.preparing;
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
        let (count, change) = match (resolved.added, resolved.changed) {
            (true, _) => (&mut delta.added, Some(Change::Added)),
            (_, true) => (&mut delta.changed, Some(Change::Changed)),
            _ => (&mut delta.kept, log_kept.then_some(Change::Changed)),
        };
        *count += 1;
        if let Some(change) = change {
            let at = RowAt {
                slot: resolved.slot,
                born: resolved.born,
            };
            self.record(key, change, at);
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
        self.record(key, Change::Removed, RowAt::NONE);
    }
    pub(crate) fn record(&mut self, key: &RowKey, change: Change, at: RowAt) {
        self.pending.push(Logged {
            serial: self.preparing,
            key: key.clone(),
            change,
            at,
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
#[data(name = "core.Curve")]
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
    /// Eases `t`. The usual domain is `0..=1`; outside it the polynomial curves
    /// continue their polynomial and `Step` changes at one.
    pub fn ease(self, t: f32) -> f32 {
        match self {
            Curve::Linear => t,
            Curve::EaseIn => t * t,
            Curve::EaseOut => t * (2.0 - t),
            Curve::EaseInOut => t * t * (3.0 - 2.0 * t),
            Curve::Step => (t >= 1.0) as u8 as f32,
        }
    }
}

/// A fraction of one tick in 16-bit fixed point. Its value is in `0..1` and has
/// the same bits on every architecture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
#[data(name = "core.Phase")]
pub struct Phase(u16);

impl Phase {
    pub const ZERO: Phase = Phase(0);
    /// Makes a phase from its fixed-point bits.
    pub const fn from_bits(bits: u16) -> Phase {
        Phase(bits)
    }
    /// Its fixed-point bits.
    pub const fn bits(self) -> u16 {
        self.0
    }
    /// Its fraction as an exactly representable `f32`.
    pub fn as_f32(self) -> f32 {
        self.0 as f32 / 65536.0
    }
}

/// A value a track may retarget. Every scalar field must be finite.
pub trait TrackValue: Lerp {
    /// Whether every scalar field is finite.
    fn is_finite(self) -> bool;
}
impl TrackValue for f32 {
    fn is_finite(self) -> bool {
        self.is_finite()
    }
}
impl<T: TrackValue, const N: usize> TrackValue for [T; N] {
    fn is_finite(self) -> bool {
        self.into_iter().all(TrackValue::is_finite)
    }
}
macro_rules! finite_fields {
    ($ty:ty; $($field:ident),+) => { impl TrackValue for $ty {
        fn is_finite(self) -> bool { $(self.$field.is_finite())&&+ }
    } };
}
finite_fields!(Vec2; x, y);
finite_fields!(Vec3; x, y, z);
finite_fields!(Quat; x, y, z, w);
finite_fields!(Pose; translation, rotation, scale);

/// A track behaviour broken on purpose for its acceptance check.
#[cfg(debug_assertions)]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TrackFault {
    FloatBoundary = 1,
    ZeroDurationValue,
    NonFiniteTarget,
}

/// A look value that moves on its own: a value, a target, a start tick, a duration
/// in ticks and a curve. It is written once, when its cause happens; a frame
/// evaluates it, and nothing rewrites it each tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track<T> {
    pub value: T,
    pub target: T,
    pub start: Tick,
    /// The fixed-point phase within `start` at which the track begins.
    pub phase: Phase,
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
            phase: Phase::ZERO,
            ticks: 0,
            curve: Curve::Linear,
        }
    }

    /// The tick the track reaches its target at.
    pub fn ends(&self) -> Tick {
        Tick(self.start.0 + self.ticks as u64 + u64::from(self.phase != Phase::ZERO))
    }

    /// The finite end, or None when it lies beyond the tick range.
    pub fn deadline(&self) -> Option<Tick> {
        self.start.0.checked_add(u64::from(self.ticks)).map(Tick)
    }

    /// The track's value at a tick and a phase between it and the next, in `0..1`.
    pub fn at(&self, tick: Tick, phase: f32) -> T {
        self.sample::<false>(tick, phase, 0)
    }

    /// The track's value at a caller's full-precision fraction of the next tick.
    pub fn at_fraction(&self, tick: Tick, fraction: f32) -> T {
        self.sample::<true>(tick, fraction, 0)
    }

    /// [`Track::at`] with a behaviour broken on purpose.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn at_seeded(&self, tick: Tick, phase: f32, fault: TrackFault) -> T {
        self.sample::<false>(tick, phase, fault as u8)
    }

    fn sample<const PRECISE: bool>(&self, tick: Tick, phase: f32, _fault: u8) -> T {
        if tick < self.start {
            self.value
        } else {
            let whole = tick.0 - self.start.0;
            if whole > u64::from(u32::MAX) {
                return self.target;
            }
            let phase_units = (phase * 65_536.0) as u64;
            let elapsed = whole * 65_536 + phase_units;
            let start = u64::from(self.phase.bits());
            if elapsed < start {
                return self.value;
            }
            let elapsed = elapsed - start;
            let duration = u64::from(self.ticks) * 65_536;
            #[cfg(debug_assertions)]
            if _fault == TrackFault::FloatBoundary as u8
                && whole as f32 + phase - self.phase.as_f32() >= self.ticks as f32
            {
                return self.target;
            }
            if duration == 0 {
                #[cfg(debug_assertions)]
                if _fault == TrackFault::ZeroDurationValue as u8 {
                    return self.value;
                }
                return self.target;
            }
            if elapsed >= duration {
                return self.target;
            }
            if elapsed == 0 || self.curve == Curve::Step {
                return self.value;
            }
            let t = if PRECISE {
                (whole as f32 + phase - self.phase.as_f32()) / self.ticks as f32
            } else {
                elapsed as f32 / duration as f32
            };
            if t >= 1.0 {
                return self.target;
            }
            self.value.lerp(self.target, self.curve.ease(t))
        }
    }
}

impl<T: TrackValue> Track<T> {
    /// Starts a track at `(now, phase)` from this track's exact value there and
    /// reaches `target` after `ticks`. The rotation implementation of `Lerp` takes
    /// the shorter arc. The value is continuous at the splice to the bit for every
    /// curve. For a continuous curve, the first derivative's jump is at most the
    /// old track's speed there plus the new track's maximum speed. For scalar and
    /// vector values that maximum is `c * span / ticks`, where `c` is 1 for Linear,
    /// 2 for EaseIn and EaseOut, and 1.5 for EaseInOut. In the rotation's angle
    /// metric it is `c * 4 * sin(angle / 2) / (1 + cos(angle / 2)) / ticks`, the
    /// bound for normalized linear interpolation along the shorter arc. `Step`
    /// promises continuity of value only; its jump at the end has no finite bound.
    ///
    /// # Panics
    /// When `ticks` is zero or `target` has a non-finite field.
    #[track_caller]
    pub fn retarget(&self, now: Tick, phase: Phase, target: T, ticks: u32) -> Track<T> {
        self.retarget_with(now, phase, target, ticks, 0)
    }

    /// [`Track::retarget`] with a behaviour broken on purpose.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn retarget_seeded(
        &self,
        now: Tick,
        phase: Phase,
        target: T,
        ticks: u32,
        fault: TrackFault,
    ) -> Track<T> {
        self.retarget_with(now, phase, target, ticks, fault as u8)
    }

    #[track_caller]
    fn retarget_with(
        &self,
        now: Tick,
        phase: Phase,
        target: T,
        ticks: u32,
        _fault: u8,
    ) -> Track<T> {
        assert!(
            ticks > 0,
            "a track retarget needs at least one tick; pass a positive duration"
        );
        #[cfg(debug_assertions)]
        let finite = _fault == TrackFault::NonFiniteTarget as u8 || target.is_finite();
        #[cfg(not(debug_assertions))]
        let finite = target.is_finite();
        assert!(
            finite,
            "a track retarget needs a finite target; pass a value with finite fields"
        );
        Track {
            value: self.at(now, phase.as_f32()),
            target,
            start: now,
            phase,
            ticks,
            curve: self.curve,
        }
    }
}

#[cfg(test)]
#[path = "tests/look_proof.rs"]
mod proof_tests;
