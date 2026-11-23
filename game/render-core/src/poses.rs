//! Pose slots (LLP 1183 D4): for each slot, the pose at the tick before and the
//! pose at the tick now, in two buffers written alternately.
//!
//! A sync writes the slots that changed into the buffer that becomes "now"; the
//! other buffer still holds what they were at the sync before. A slot written at one
//! sync and not at the next is written again then, so both buffers agree. A break is
//! written to both at once. A slot therefore costs 40 bytes at the sync it changes,
//! 40 at the first sync it does not, and 80 when it breaks.
//!
//! An entity's index is its slot. A look instance takes a slot of a second range,
//! which follows the entities' in each buffer and is named with [`INSTANCE`] set;
//! a producer takes runs of that range for poses of its own. A slot of the second
//! range holds the identity until it is first written, and its first pose is a
//! break.
//!
//! The generations turn when a sync reads a new tick, and not when it reads the
//! same tick again: a pose written then replaces the pose now and leaves the pose
//! before as it is.

use crate::mirror::Mirror;
use crate::producer::PoseRange;
use crate::records::Users;
use exact_game_core::data::{KeyMap, OrderedMap, PackKey};
use exact_game_core::math::{Lerp, Pose, Quat, Vec3};
use exact_game_core::{Owner, ViewId};

/// Whose a record or an instance's slot is: the world's, or one view's overlay.
pub(crate) type Scope = Option<ViewId>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ScopeKey(pub Scope);
#[rustfmt::skip] impl PackKey for ScopeKey { #[inline(always)] fn pack(self) -> u64 { self.0.map(|v| v.0).pack() } #[inline(always)] fn unpack(r: u64) -> Self { Self(Option::<u32>::unpack(r).map(ViewId)) } }

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ViewKey(pub ViewId);
#[rustfmt::skip] impl PackKey for ViewKey { #[inline(always)] fn pack(self) -> u64 { self.0.0 as u64 } #[inline(always)] fn unpack(r: u64) -> Self { Self(ViewId(r as u32)) } }

/// Set in the number of a slot of the second range.
pub(crate) const INSTANCE: u32 = 0x8000_0000;
/// The bytes of one pose: a translation, a rotation and a scale.
pub(crate) const POSE_BYTES: usize = 40;

#[inline]
pub(crate) fn encode_into(pose: &Pose, out: &mut [u8]) {
    let (t, r, s) = (pose.translation, pose.rotation, pose.scale);
    let fields = [t.x, t.y, t.z, r.x, r.y, r.z, r.w, s.x, s.y, s.z];
    for (bytes, field) in out.chunks_exact_mut(4).zip(fields) {
        bytes.copy_from_slice(&field.to_le_bytes());
    }
}

pub(crate) fn encode(pose: &Pose) -> [u8; POSE_BYTES] {
    let mut out = [0; POSE_BYTES];
    encode_into(pose, &mut out);
    out
}

pub(crate) fn decode(bytes: &[u8]) -> Pose {
    let mut f = [0.0f32; 10];
    for (field, bytes) in f.iter_mut().zip(bytes.chunks_exact(4)) {
        *field = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    Pose {
        translation: Vec3::new(f[0], f[1], f[2]),
        rotation: Quat {
            x: f[3],
            y: f[4],
            z: f[5],
            w: f[6],
        },
        scale: Vec3::new(f[7], f[8], f[9]),
    }
}

/// One range of slots in both generations.
struct Range {
    generations: [Mirror; 2],
}

fn update_page(page: &mut ([u64; 64], u16), lo: u32, hi: u32, set: bool) -> usize {
    let mut delta = 0usize;
    for w in (lo >> 6) as usize..=((hi - 1) >> 6) as usize {
        let w_lo = (w as u32) << 6;
        let (s, e) = (lo.saturating_sub(w_lo), (hi - w_lo).min(64));
        let mask = (u64::MAX << s) & (u64::MAX >> (64 - e));
        let old = page.0[w];
        delta += if set { !old & mask } else { old & mask }.count_ones() as usize;
        page.0[w] = if set { old | mask } else { old & !mask };
    }
    page.1 = if set {
        page.1 + delta as u16
    } else {
        page.1 - delta as u16
    };
    delta
}

/// Sparse slot membership, with one ordered entry per touched page of 4,096 slots.
#[derive(Default)]
struct SparseSlots {
    pages: KeyMap<u32, ([u64; 64], u16)>,
    len: usize,
    #[cfg(debug_assertions)]
    lookups: u64,
    #[cfg(debug_assertions)]
    omit_writes: bool,
}

impl SparseSlots {
    #[inline]
    fn count_op(&mut self, write: bool) {
        #[cfg(debug_assertions)]
        {
            self.lookups += u64::from(!write || !self.omit_writes);
        }
        #[cfg(not(debug_assertions))]
        let _ = write;
    }

    #[cfg(debug_assertions)]
    fn probe_run(&mut self, start: u32, len: u32) {
        for page in (start >> 12)..=((start + len - 1) >> 12) {
            self.count_op(false);
            std::hint::black_box(self.pages.get(page));
        }
    }

    fn update_run(&mut self, start: u32, len: u32, set: bool) -> usize {
        if len == 0 || (!set && self.len == 0) {
            return 0;
        }
        let (mut at, end, mut changed) = (start, start + len, 0usize);
        while at < end {
            let (page, lo) = (at >> 12, at & 4095);
            let hi = (lo + (end - at)).min(4096);
            self.count_op(false);
            let d = if let Some(p) = self.pages.get_mut(page) {
                let d = update_page(p, lo, hi, set);
                if !set && p.1 == 0 {
                    self.count_op(true);
                    self.pages.erase(page);
                }
                d
            } else if set {
                let mut p = ([0; 64], 0);
                let d = update_page(&mut p, lo, hi, true);
                self.count_op(true);
                self.pages.set(page, p);
                d
            } else {
                0
            };
            changed += d;
            self.len = if set { self.len + d } else { self.len - d };
            at += hi - lo;
        }
        changed
    }

    fn pop(&mut self, single: bool) -> Option<(u32, u32)> {
        if self.len == 0 {
            return None;
        }
        self.count_op(false);
        let (page, p) = self.pages.first_key_value()?;
        let (w0, &first) = p.0.iter().enumerate().find(|(_, b)| **b != 0)?;
        let b0 = first.trailing_zeros();
        let mut run = (first >> b0).trailing_ones();
        if single {
            run = 1;
        } else if b0 + run == 64 {
            for &word in &p.0[w0 + 1..] {
                let ones = word.trailing_ones();
                run += ones;
                if ones < 64 {
                    break;
                }
            }
        }
        let start = (page << 12) | ((w0 as u32) << 6) | b0;
        self.update_run(start, run, false);
        Some((start, run))
    }

    fn drop_entities(&mut self) {
        while self.len > 0 {
            self.count_op(false);
            let Some((p, page)) = self.pages.first_key_value() else {
                break;
            };
            if p >= INSTANCE >> 12 {
                break;
            }
            let count = page.1 as usize;
            self.count_op(true);
            self.pages.erase(p);
            self.len -= count;
        }
    }
}

impl Default for Range {
    fn default() -> Self {
        let fill = encode(&Pose::IDENTITY);
        Range {
            generations: [Mirror::new(&fill), Mirror::new(&fill)],
        }
    }
}

impl Range {
    fn copy_between(&mut self, dst: usize, start: u32, count: u32) -> u64 {
        let (a, b) = self.generations.split_at_mut(1);
        let (to, from) = if dst == 0 {
            (&mut a[0], &b[0])
        } else {
            (&mut b[0], &a[0])
        };
        to.set_slice(start, from.bytes(start, start + count))
    }
}

/// The free runs of the second range. The lowest run that fits is taken first.
#[derive(Default)]
struct Runs {
    /// Each free run below `high`: its first slot and its length.
    free: KeyMap<u32, u32>,
    high: u32,
    #[cfg(debug_assertions)]
    scan: bool,
    #[cfg(debug_assertions)]
    steps: u64,
}

impl Runs {
    fn take(&mut self, n: u32) -> u32 {
        let fits = self.free.iter().find(|(_, len)| **len >= n);
        let Some((start, len)) = fits.map(|(start, len)| (start, *len)) else {
            self.high += n;
            return self.high - n;
        };
        self.free.erase(start);
        if len > n {
            self.free.set(start + n, len - n);
        }
        start
    }

    fn give(&mut self, mut start: u32, mut len: u32) {
        #[cfg(debug_assertions)]
        let before = if self.scan {
            let mut found = None;
            for (first, run) in self.free.iter() {
                self.steps += 1;
                if first < start {
                    found = Some((first, *run));
                } else {
                    break;
                }
            }
            found
        } else {
            let cmp = self.free.comparisons();
            let found = self
                .free
                .predecessor(start)
                .map(|(first, run)| (first, *run));
            self.steps += self.free.comparisons() - cmp + 1;
            found
        };
        #[cfg(not(debug_assertions))]
        let before = self
            .free
            .predecessor(start)
            .map(|(first, run)| (first, *run));
        if let Some((first, run)) = before {
            if first + run == start {
                self.free.erase(first);
                (start, len) = (first, len + run);
            }
        }
        if let Some(&run) = self.free.get(start + len) {
            self.free.erase(start + len);
            len += run;
        }
        match start + len == self.high {
            true => self.high = start,
            false => self.free.set(start, len),
        }
    }
}

#[derive(Default)]
pub(crate) struct Poses {
    entities: Range,
    instances: Range,
    /// Which buffer holds the tick now.
    now: usize,
    /// Slots whose two generations differ: written at the last tick, not as a break.
    unsettled: SparseSlots,
    /// What was unsettled when the generations last turned, less what the sync
    /// that turned them has written.
    pending: SparseSlots,
    /// Slots of the second range taken and not written since.
    fresh: SparseSlots,
    /// Each instance that has a slot: the slot, and how many records use it.
    slots: OrderedMap<(Scope, Owner), (u32, u32)>,
    /// The instances that took a slot since they were last asked for.
    taken: Vec<(Scope, Owner)>,
    runs: Runs,
    /// Each run a producer holds, by its first slot, and how many records name
    /// it; and the generation of the next run.
    held: KeyMap<u32, (PoseRange, Users)>,
    generation: u32,
    /// Hands an instance an entity's slot (a seeded fault).
    pub collide: bool,
    pub reallocate: bool,
    #[cfg(debug_assertions)]
    pub dense_sets: bool,
    #[cfg(debug_assertions)]
    extra_lookup: bool,
    #[cfg(debug_assertions)]
    set_visits: u64,
    #[cfg(debug_assertions)]
    mirror_writes: u64,
}

impl Poses {
    #[cfg(debug_assertions)]
    pub fn set_faults(&mut self, scan: bool, omit_writes: bool, extra_lookup: bool) {
        self.runs.scan = scan;
        self.extra_lookup = extra_lookup;
        for s in [&mut self.unsettled, &mut self.pending, &mut self.fresh] {
            s.omit_writes = omit_writes;
        }
    }

    #[cfg(debug_assertions)]
    pub fn counters(&self) -> (u64, u64, u64, u64) {
        let lookups = self.unsettled.lookups + self.pending.lookups + self.fresh.lookups;
        (
            self.set_visits,
            lookups,
            self.mirror_writes,
            self.runs.steps,
        )
    }

    fn range(&mut self, slot: u32) -> (&mut Range, u32) {
        match slot & INSTANCE {
            0 => (&mut self.entities, slot),
            _ => (&mut self.instances, slot & !INSTANCE),
        }
    }

    /// The buffer that holds the tick now: 0 or 1.
    pub fn now(&self) -> usize {
        self.now
    }

    /// Whether any slot's two generations differ.
    pub fn moving(&self) -> bool {
        self.unsettled.len != 0
    }

    /// Turns the generations, for a sync that reads a new tick: the other buffer
    /// becomes "now". What was written at the tick before is written into it by
    /// [`Poses::finish`], unless the sync writes it first.
    pub fn turn(&mut self) {
        self.now ^= 1;
        if cfg!(debug_assertions) && self.reallocate {
            self.pending = std::mem::take(&mut self.unsettled);
        } else {
            std::mem::swap(&mut self.pending, &mut self.unsettled);
        }
    }

    /// Writes a contiguous run of entity slots `start..start + count`, encoding
    /// directly into the generation mirror(s). Returns the bytes marked.
    pub fn write_entity_run(
        &mut self,
        start: u32,
        count: u32,
        breaks: bool,
        encode_run: impl FnOnce(&mut [u8]),
    ) -> u64 {
        debug_assert!(!self.collide && count > 0);
        self.pending.update_run(start, count, false);
        #[cfg(debug_assertions)]
        if self.extra_lookup {
            self.fresh.probe_run(start, count);
        }
        let mut marked = self.entities.generations[self.now].write_run(start, count, encode_run);
        if breaks {
            marked += self.entities.copy_between(self.now ^ 1, start, count);
        }
        self.unsettled.update_run(start, count, !breaks);
        #[cfg(debug_assertions)]
        {
            self.set_visits += u64::from(!breaks) * count.div_ceil(4096) as u64;
            self.mirror_writes += 1 + u64::from(breaks);
        }
        marked
    }

    /// Writes a slot's pose at the tick now, and at the tick before too when it is
    /// a break or the slot's first pose. Returns the bytes marked for upload.
    pub fn write(&mut self, slot: u32, pose: &Pose, breaks: bool) -> u64 {
        self.pending.update_run(slot, 1, false);
        let breaks = (self.fresh.update_run(slot, 1, false) != 0) | breaks;
        let (now, bytes) = (self.now, encode(pose));
        let (range, index) = self.range(slot);
        let mut marked = range.generations[now].set(index, &bytes);
        if breaks {
            marked += range.generations[now ^ 1].set(index, &bytes);
        }
        self.unsettled.update_run(slot, 1, !breaks);
        #[cfg(debug_assertions)]
        {
            self.set_visits += u64::from(!breaks);
            self.mirror_writes += 1 + u64::from(breaks);
        }
        marked
    }

    /// Ends a sync. Each slot that was written at the tick before and not in this
    /// sync is given the pose it had, so both generations agree; `stale` leaves
    /// them as they are (a seeded fault). A slot taken and never written is given
    /// the identity. Returns the bytes marked.
    pub fn finish(&mut self, stale: bool, slot_by_slot: bool) -> u64 {
        let (now, mut marked) = (self.now, 0);
        #[cfg(debug_assertions)]
        let had_pending = self.pending.len != 0;
        let single = cfg!(debug_assertions) && slot_by_slot;
        while let Some((start, count)) = self.pending.pop(single) {
            if !stale {
                let (range, base) = self.range(start);
                marked += range.copy_between(now, base, count);
            }
            #[cfg(debug_assertions)]
            {
                self.set_visits += 1;
                self.mirror_writes += u64::from(!stale);
            }
        }
        #[cfg(debug_assertions)]
        if self.dense_sets && (had_pending || self.unsettled.len != 0) {
            let (entities, instances) = self.lens();
            let slots = entities.max(instances) as usize;
            let dense = vec![false; slots];
            for entry in &dense {
                std::hint::black_box(entry);
                self.set_visits += 1;
            }
        }
        while let Some((slot, _)) = self.fresh.pop(true) {
            #[cfg(debug_assertions)]
            {
                self.set_visits += 1;
            }
            marked += self.write(slot, &Pose::IDENTITY, true);
        }
        marked
    }

    /// Forgets the entities' poses: the simulation read is another.
    pub fn forget_entities(&mut self) {
        self.entities = Range::default();
        self.unsettled.drop_entities();
        self.pending.drop_entities();
    }

    /// Whether an entity's slot holds anything but the identity.
    pub fn holds(&self, index: u32) -> bool {
        let identity = encode(&Pose::IDENTITY);
        let mut generations = self.entities.generations.iter();
        generations.any(|mirror| mirror.get(index) != identity)
    }

    /// A slot's pose at the tick before and at the tick now.
    pub fn pair(&self, slot: u32) -> (Pose, Pose) {
        let (range, index) = match slot & INSTANCE {
            0 => (&self.entities, slot),
            _ => (&self.instances, slot & !INSTANCE),
        };
        let read = |generation: usize| decode(range.generations[generation].get(index));
        (read(self.now ^ 1), read(self.now))
    }

    /// Stops tracking slots that are free again.
    fn dropped(&mut self, slots: std::ops::Range<u32>) {
        let len = slots.end - slots.start;
        self.unsettled.update_run(slots.start, len, false);
        self.pending.update_run(slots.start, len, false);
        self.fresh.update_run(slots.start, len, false);
    }

    /// The slot of an instance, taking the lowest free one when it has none. Each
    /// call is one use; [`Poses::release`] ends one.
    pub fn acquire(&mut self, key: &(Scope, Owner)) -> u32 {
        if let Some((slot, uses)) = self.slots.get_mut(key) {
            *uses += 1;
            return *slot;
        }
        let index = self.runs.take(1);
        let slot = match self.collide {
            true => index,
            false => index | INSTANCE,
        };
        self.slots.insert(key.clone(), (slot, 1));
        self.fresh.update_run(slot, 1, true);
        self.taken.push(key.clone());
        slot
    }

    /// The slot an instance has.
    pub fn slot(&self, key: &(Scope, Owner)) -> Option<u32> {
        self.slots.get(key).map(|(slot, _)| *slot)
    }

    /// The instances that took a slot since this was last called.
    pub fn taken(&mut self) -> Vec<(Scope, Owner)> {
        std::mem::take(&mut self.taken)
    }

    /// Ends one use of an instance's slot. A slot with no use left is free.
    pub fn release(&mut self, key: &(Scope, Owner)) {
        let Some((slot, uses)) = self.slots.get_mut(key) else {
            return;
        };
        *uses -= 1;
        if *uses == 0 {
            let slot = *slot;
            self.slots.remove(key);
            self.runs.give(slot & !INSTANCE, 1);
            self.dropped(slot..slot + 1);
        }
    }

    /// A run of `len` slots for a producer's own poses: the lowest that fits.
    pub fn take_run(&mut self, len: u32, owner: u32, renderer: u64) -> PoseRange {
        let generation = self.generation;
        self.generation = match generation.checked_add(1) {
            Some(next) => next,
            None => crate::refusal::pose_generations(),
        };
        let first = self.runs.take(len) | INSTANCE;
        self.fresh.update_run(first, len, true);
        let range = PoseRange {
            first,
            len,
            generation,
            owner,
            renderer,
        };
        self.held.set(first, (range, Users::new()));
        range
    }

    /// How many records name a run; `None` when no producer holds it: it was
    /// freed.
    pub fn named(&mut self, range: PoseRange) -> Option<&mut Users> {
        let held = self.held.get_mut(range.first)?;
        (held.0 == range).then_some(&mut held.1)
    }

    /// Frees a producer's run.
    pub fn give_run(&mut self, range: PoseRange) {
        self.held.erase(range.first);
        self.runs.give(range.first & !INSTANCE, range.len);
        self.dropped(range.first..range.first + range.len);
    }

    /// Makes the entities' range at least `slots` long: a slot never written holds
    /// the identity.
    pub fn cover(&mut self, slots: u32) {
        let identity = encode(&Pose::IDENTITY);
        for mirror in &mut self.entities.generations {
            if mirror.len() < slots {
                mirror.set(slots - 1, &identity);
            }
        }
    }

    /// How many slots of each range have been written: entities, then instances.
    pub fn lens(&self) -> (u32, u32) {
        let len = |range: &Range| range.generations[0].len().max(range.generations[1].len());
        (len(&self.entities), len(&self.instances))
    }

    /// The ranges of one generation: the entities', then the instances'.
    pub fn mirrors(&mut self, generation: usize) -> [&mut Mirror; 2] {
        [
            &mut self.entities.generations[generation],
            &mut self.instances.generations[generation],
        ]
    }
}

/// A pose between two, as the shaders mix them: translation and scale along the
/// line, rotation along the shorter arc.
pub(crate) fn mix(before: Pose, now: Pose, phase: f32) -> Pose {
    before.lerp(now, phase)
}
