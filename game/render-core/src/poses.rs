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
use exact_game_core::data::OrderedMap;
use exact_game_core::math::{Lerp, Pose, Quat, Vec3};
use exact_game_core::{Owner, ViewId};

/// Whose a record or an instance's slot is: the world's, or one view's overlay.
pub(crate) type Scope = Option<ViewId>;

/// Set in the number of a slot of the second range.
pub(crate) const INSTANCE: u32 = 0x8000_0000;
/// The bytes of one pose: a translation, a rotation and a scale.
pub(crate) const POSE_BYTES: usize = 40;

pub(crate) fn encode(pose: &Pose) -> [u8; POSE_BYTES] {
    let (t, r, s) = (pose.translation, pose.rotation, pose.scale);
    let fields = [t.x, t.y, t.z, r.x, r.y, r.z, r.w, s.x, s.y, s.z];
    let mut out = [0; POSE_BYTES];
    for (bytes, field) in out.chunks_exact_mut(4).zip(fields) {
        bytes.copy_from_slice(&field.to_le_bytes());
    }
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

/// Sparse slot membership, with one ordered entry per touched page of 4,096 slots.
/// Its storage and traversal therefore follow touched pages, not the highest slot.
#[derive(Default)]
struct SparseSlots {
    pages: OrderedMap<u32, [u64; 64]>,
    len: usize,
}

impl SparseSlots {
    fn new() -> Self {
        Self::default()
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn insert(&mut self, slot: u32) -> bool {
        let (page, word, bit) = (slot >> 12, ((slot >> 6) & 63) as usize, 1u64 << (slot & 63));
        if let Some(bits) = self.pages.get_mut(&page) {
            let fresh = bits[word] & bit == 0;
            bits[word] |= bit;
            self.len += usize::from(fresh);
            fresh
        } else {
            let mut bits = [0; 64];
            bits[word] = bit;
            self.pages.insert(page, bits);
            self.len += 1;
            true
        }
    }

    fn remove(&mut self, slot: &u32) -> bool {
        let (page, word, bit) = (
            *slot >> 12,
            ((*slot >> 6) & 63) as usize,
            1u64 << (*slot & 63),
        );
        let Some(bits) = self.pages.get_mut(&page) else {
            return false;
        };
        let found = bits[word] & bit != 0;
        bits[word] &= !bit;
        let empty = bits.iter().all(|word| *word == 0);
        if found {
            self.len -= 1;
        }
        if empty {
            self.pages.remove(&page);
        }
        found
    }

    fn pop_first(&mut self) -> Option<u32> {
        let (page, bits) = self.pages.first_key_value()?;
        let (word, bits) = bits.iter().enumerate().find(|(_, bits)| **bits != 0)?;
        let slot = (*page << 12) | (word as u32) << 6 | bits.trailing_zeros();
        self.remove(&slot);
        Some(slot)
    }

    fn retain(&mut self, mut keep: impl FnMut(&u32) -> bool) {
        let mut kept = Self::new();
        while let Some(slot) = self.pop_first() {
            if keep(&slot) {
                kept.insert(slot);
            }
        }
        *self = kept;
    }
}

impl Range {
    fn new() -> Range {
        let fill = encode(&Pose::IDENTITY);
        Range {
            generations: [Mirror::new(&fill), Mirror::new(&fill)],
        }
    }
}

/// The free runs of the second range. The lowest run that fits is taken first.
#[derive(Default)]
struct Runs {
    /// Each free run below `high`: its first slot and its length.
    free: OrderedMap<u32, u32>,
    high: u32,
    #[cfg(debug_assertions)]
    scan: bool,
    #[cfg(debug_assertions)]
    steps: u64,
}

impl Runs {
    fn take(&mut self, n: u32) -> u32 {
        let fits = self.free.iter().find(|(_, len)| **len >= n);
        let Some((start, len)) = fits.map(|(start, len)| (*start, *len)) else {
            self.high += n;
            return self.high - n;
        };
        self.free.remove(&start);
        if len > n {
            self.free.insert(start + n, len - n);
        }
        start
    }

    fn give(&mut self, mut start: u32, mut len: u32) {
        #[cfg(debug_assertions)]
        let before = if self.scan {
            let mut found = None;
            for (first, run) in self.free.iter() {
                self.steps += 1;
                if *first < start {
                    found = Some((*first, *run));
                } else {
                    break;
                }
            }
            found
        } else {
            let cmp = self.free.comparisons();
            let found = self
                .free
                .predecessor(&start)
                .map(|(first, run)| (*first, *run));
            self.steps += self.free.comparisons() - cmp + 1;
            found
        };
        #[cfg(not(debug_assertions))]
        let before = self
            .free
            .predecessor(&start)
            .map(|(first, run)| (*first, *run));
        if let Some((first, run)) = before {
            if first + run == start {
                self.free.remove(&first);
                (start, len) = (first, len + run);
            }
        }
        if let Some(run) = self.free.remove(&(start + len)) {
            len += run;
        }
        match start + len == self.high {
            true => self.high = start,
            false => drop(self.free.insert(start, len)),
        }
    }
}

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
    held: OrderedMap<u32, (PoseRange, Users)>,
    generation: u32,
    /// Hands an instance an entity's slot (a seeded fault).
    pub collide: bool,
    pub reallocate: bool,
    #[cfg(debug_assertions)]
    pub dense_sets: bool,
    #[cfg(debug_assertions)]
    set_visits: u64,
}

impl Poses {
    pub fn new() -> Poses {
        Poses {
            entities: Range::new(),
            instances: Range::new(),
            now: 0,
            unsettled: SparseSlots::new(),
            pending: SparseSlots::new(),
            fresh: SparseSlots::new(),
            slots: OrderedMap::new(),
            taken: Vec::new(),
            runs: Runs::default(),
            held: OrderedMap::new(),
            generation: 0,
            collide: false,
            reallocate: false,
            #[cfg(debug_assertions)]
            dense_sets: false,
            #[cfg(debug_assertions)]
            set_visits: 0,
        }
    }

    #[cfg(debug_assertions)]
    pub fn set_scan_runs(&mut self, scan: bool) {
        self.runs.scan = scan;
    }

    #[cfg(debug_assertions)]
    pub fn set_visits(&self) -> u64 {
        self.set_visits
    }

    #[cfg(debug_assertions)]
    pub fn free_run_steps(&self) -> u64 {
        self.runs.steps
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
        !self.unsettled.is_empty()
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

    /// Writes a slot's pose at the tick now, and at the tick before too when it is
    /// a break or the slot's first pose. Returns the bytes marked for upload.
    pub fn write(&mut self, slot: u32, pose: &Pose, breaks: bool) -> u64 {
        self.pending.remove(&slot);
        let breaks = self.fresh.remove(&slot) | breaks;
        let (now, bytes) = (self.now, encode(pose));
        let (range, index) = self.range(slot);
        let mut marked = range.generations[now].set(index, &bytes);
        if breaks {
            marked += range.generations[now ^ 1].set(index, &bytes);
            self.unsettled.remove(&slot);
        } else {
            self.unsettled.insert(slot);
            #[cfg(debug_assertions)]
            {
                self.set_visits += 1;
            }
        }
        marked
    }

    /// Ends a sync. Each slot that was written at the tick before and not in this
    /// sync is given the pose it had, so both generations agree; `stale` leaves
    /// them as they are (a seeded fault). A slot taken and never written is given
    /// the identity. Returns the bytes marked.
    pub fn finish(&mut self, stale: bool) -> u64 {
        let now = self.now;
        let mut marked = 0;
        #[cfg(debug_assertions)]
        let had_pending = !self.pending.is_empty();
        while let Some(slot) = self.pending.pop_first() {
            #[cfg(debug_assertions)]
            {
                self.set_visits += 1;
            }
            if !stale {
                let (range, index) = self.range(slot);
                let before: [u8; POSE_BYTES] = range.generations[now ^ 1]
                    .get(index)
                    .try_into()
                    .expect("a whole pose");
                marked += range.generations[now].set(index, &before);
            }
        }
        #[cfg(debug_assertions)]
        if self.dense_sets && (had_pending || !self.unsettled.is_empty()) {
            let (entities, instances) = self.lens();
            let slots = entities.max(instances) as usize;
            let dense = vec![false; slots];
            for entry in &dense {
                std::hint::black_box(entry);
                self.set_visits += 1;
            }
        }
        while let Some(slot) = self.fresh.pop_first() {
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
        self.entities = Range::new();
        self.unsettled.retain(|slot| slot & INSTANCE != 0);
        self.pending.retain(|slot| slot & INSTANCE != 0);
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
        for slot in slots {
            self.unsettled.remove(&slot);
            self.pending.remove(&slot);
            self.fresh.remove(&slot);
        }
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
        self.fresh.insert(slot);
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
        for slot in first..first + len {
            self.fresh.insert(slot);
        }
        let range = PoseRange {
            first,
            len,
            generation,
            owner,
            renderer,
        };
        self.held.insert(first, (range, Users::new()));
        range
    }

    /// How many records name a run; `None` when no producer holds it: it was
    /// freed.
    pub fn named(&mut self, range: PoseRange) -> Option<&mut Users> {
        let held = self.held.get_mut(&range.first)?;
        (held.0 == range).then_some(&mut held.1)
    }

    /// Frees a producer's run.
    pub fn give_run(&mut self, range: PoseRange) {
        self.held.remove(&range.first);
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
