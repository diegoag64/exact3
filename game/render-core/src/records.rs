//! Draw records (LLP 1183 D4, D7): what is drawn, kept by the renderer apart from
//! the entity it is drawn for.
//!
//! Each producer has a store: its records by index, the order each scope's are
//! drawn in, its payload records and its geometry. The world's records and each
//! view's overlay are scopes of one store, in the same buffers, so a view's
//! overlay is kept between frames and costs what changed in it. Changing a record
//! writes that record; adding, removing or moving one also writes a chunk of the
//! order (`order.rs`).

use crate::mirror::Mirror;
#[path = "spatial/store.rs"]
mod spatial_store;
use crate::order::{Chunks, List, Observer, CHUNK};
use crate::poses::{Instances, Scope, ScopeKey, ViewKey};
use crate::producer::{Draw, PayloadId, PoseRange};
use crate::renderer::{RenderCounters, RenderFault};
use exact_game_core::data::{KeyMap, KeySet, OrderedMap};
use exact_game_core::{math::Pose, Owner};
use exact_gpu_device::VertexFormat;
use std::cell::RefCell;
use std::ops::Range;

/// One thing drawn. An entity may have none, one or several; so may a look instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Record {
    /// The pose slot it is drawn at: its entity's index, or its instance's slot.
    pub pose: u32,
    /// The payload record it names, which other records may name too.
    pub payload: Option<PayloadId>,
    /// Two words of its producer's own: a cell of an atlas, a tint, the first
    /// slot of a run of poses.
    pub words: [u32; 2],
    /// The run of its producer's poses it is drawn with.
    pub poses: Option<PoseRange>,
    /// Records are drawn in the order of their keys, lowest first.
    pub sort: u64,
    /// Zero: not clipped. Non-zero (`1..=64`): producer-owned clip slot from
    /// [`crate::Records::alloc_clip`] when [`crate::Registrar::clipping`] is installed.
    pub clip: u32,
    /// Counted repetitions, kept on the CPU and never uploaded.
    pub count: Option<u32>,
}

/// The bytes of a record as a shader reads it: `pose`, `payload`, its two words,
/// `clip`.
pub(crate) const RECORD_BYTES: usize = 20;

impl Record {
    fn encode(&self) -> [u8; RECORD_BYTES] {
        let payload = self.payload.map_or(0, |payload| payload.index);
        let words = [self.pose, payload, self.words[0], self.words[1], self.clip];
        let mut out = [0; RECORD_BYTES];
        for (bytes, word) in out.chunks_exact_mut(4).zip(words) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        out
    }
}

/// Uses by scope are bounded by the world's scope plus the renderer's attached views.
pub(crate) type Users = KeyMap<ScopeKey, u32>;

/// A producer's payload records: the lowest free one is taken first.
pub(crate) struct Payloads {
    pub mirror: Mirror,
    runs: crate::poses::Slots,
    /// For each index ever taken: its generation, which a free advances, and how
    /// many records name the payload there.
    held: Vec<(u32, u32, Users)>,
}

impl Payloads {
    pub(crate) fn new(stride: usize) -> Payloads {
        Payloads {
            mirror: Mirror::new(&vec![0; stride.max(4)]),
            runs: crate::poses::Slots::default(),
            held: Vec::new(),
        }
    }

    /// How many records name a payload; `None` when the producer does not hold
    /// it: it was freed.
    pub fn named(&mut self, id: PayloadId) -> Option<&mut Users> {
        let held = self.held.get_mut(id.index as usize)?;
        (held.0 == id.generation && held.1 == id.len && held.1 != 0).then_some(&mut held.2)
    }

    /// One more than the highest payload in use.
    pub fn high(&self) -> u32 {
        self.runs.high()
    }

    pub fn allocate(&mut self, len: u32, owner: u32, renderer: u64) -> PayloadId {
        let index = self.runs.run(len);
        self.held
            .resize_with(self.held.len().max((index + len) as usize), || {
                (0, 0, Users::new())
            });
        let held = &mut self.held[index as usize];
        held.1 = len;
        PayloadId {
            index,
            len,
            generation: held.0,
            owner,
            renderer,
        }
    }

    pub fn take(&mut self, bytes: &[u8], owner: u32, renderer: u64) -> (PayloadId, u64) {
        let index = self.runs.single();
        if index as usize == self.held.len() {
            self.held.push((0, 0, Users::new()));
        }
        let held = &mut self.held[index as usize];
        held.1 = 1;
        let id = PayloadId {
            index,
            len: 1,
            generation: held.0,
            owner,
            renderer,
        };
        (id, self.mirror.set(id.index, bytes))
    }

    pub fn give(&mut self, id: PayloadId) {
        let held = &mut self.held[id.index as usize];
        held.0 = match held.0.checked_add(1) {
            Some(next) => next,
            None => crate::refusal::payload_generations(),
        };
        held.1 = 0;
        self.runs.give(id.index, id.len);
        self.mirror.truncate(self.high());
    }
}

/// The bytes of one vertex attribute.
pub(crate) fn bytes_of(format: VertexFormat) -> u64 {
    match format {
        VertexFormat::Float32 | VertexFormat::Uint32 | VertexFormat::Unorm8x4 => 4,
        VertexFormat::Float32x2 => 8,
        VertexFormat::Float32x3 => 12,
        VertexFormat::Float32x4 => 16,
    }
}

/// The views whose last frames drew one geometry from the world scope: one
/// inline, and a set only while two or more do.
pub(crate) enum WorldUsers {
    Empty,
    One(ViewKey),
    Many(KeySet<ViewKey>),
}

impl WorldUsers {
    fn insert(&mut self, view: ViewKey, _counters: &mut RenderCounters) {
        match self {
            Self::Empty => *self = Self::One(view),
            Self::One(one) if *one == view => {}
            Self::One(one) => {
                let mut views = KeySet::new();
                views.insert(*one);
                views.insert(view);
                *self = Self::Many(views);
                #[cfg(debug_assertions)]
                {
                    _counters.geometry_user_set_ops += 2;
                    _counters.geometry_user_sets[0] += 1;
                }
            }
            Self::Many(views) => {
                views.insert(view);
                #[cfg(debug_assertions)]
                {
                    _counters.geometry_user_set_ops += 1;
                }
            }
        }
    }

    /// Removes `view`; a set left with one view or none gives way to it, unless
    /// `keep` (a seeded fault).
    fn remove(&mut self, view: ViewKey, keep: bool, _counters: &mut RenderCounters) {
        match self {
            Self::One(one) if *one == view => *self = Self::Empty,
            Self::Many(views) => {
                views.remove(view);
                #[cfg(debug_assertions)]
                {
                    _counters.geometry_user_set_ops += 1;
                }
                if views.len() < 2 && !keep {
                    let rest = views.iter().next();
                    *self = rest.map_or(Self::Empty, Self::One);
                    #[cfg(debug_assertions)]
                    {
                        _counters.geometry_user_sets[1] += 1;
                    }
                }
            }
            _ => {}
        }
    }

    fn iter(&self) -> impl Iterator<Item = ViewKey> + '_ {
        let (one, many) = match self {
            Self::Empty => (None, None),
            Self::One(view) => (Some(*view), None),
            Self::Many(views) => (None, Some(views)),
        };
        one.into_iter()
            .chain(many.into_iter().flat_map(KeySet::iter))
    }
}

/// Which views' last frames drew each world-scope geometry. A host installs it
/// once a second view draws ([`crate::Renderer::track_view_geometry`]); until
/// then a rewrite wakes the world scope. Scheduled frames of one view, and plain
/// frames once a host that can seat a second view asks
/// ([`crate::Renderer::record_view_geometry`]), record what they drew in it,
/// with no set operation; a renderer that draws only plain frames of one view
/// for a host that never asks links none of it.
pub(crate) trait GeometryViews {
    /// Sets the world geometries `view`'s frame draws in `planned`: each
    /// geometry it gained or lost changes once, whatever passes draw it.
    fn update(
        &mut self,
        view: ViewKey,
        planned: &[Vec<crate::frame::Plan>],
        faults: [bool; 2],
        counters: &mut RenderCounters,
    );
    /// Drops `view` from every geometry it drew.
    fn forget(&mut self, view: ViewKey, keep: bool, counters: &mut RenderCounters);
    /// Wakes each view whose last frame drew one of `producer`'s geometries.
    fn wake(&self, producer: u32, geometry: u32, shared: &mut KeySet<ScopeKey>);
    /// Whether rewrites wake only the views that drew them.
    fn tracking(&self) -> bool;
    /// The world geometries `view`'s last frame drew, if one was recorded.
    fn drawn(&self, view: ViewKey) -> Option<&[(u32, u32)]>;
}

/// [`GeometryViews`]: each view's distinct world geometries, in order, and each
/// geometry's users. Bounded by the attached views and registered geometries.
#[derive(Default)]
struct WorldViews {
    drawn: KeyMap<ViewKey, Vec<(u32, u32)>>,
    users: Vec<Vec<WorldUsers>>,
    /// The list a frame builds, kept for its room.
    scratch: Vec<(u32, u32)>,
    /// Until tracking starts, frames record only what they drew, with no set
    /// operation, and a rewrite wakes the world scope.
    tracking: bool,
}

impl WorldViews {
    fn users(&mut self, (producer, geometry): (u32, u32)) -> &mut WorldUsers {
        let (producer, geometry) = (producer as usize, geometry as usize);
        if self.users.len() <= producer {
            self.users.resize_with(producer + 1, Vec::new);
        }
        let row = &mut self.users[producer];
        if row.len() <= geometry {
            row.resize_with(geometry + 1, || WorldUsers::Empty);
        }
        &mut row[geometry]
    }
}

impl GeometryViews for WorldViews {
    fn update(
        &mut self,
        view: ViewKey,
        planned: &[Vec<crate::frame::Plan>],
        [rebuild, keep]: [bool; 2],
        counters: &mut RenderCounters,
    ) {
        let mut now = std::mem::take(&mut self.scratch);
        now.clear();
        for plan in planned.iter().flatten() {
            let world = plan.batches.iter().filter(|batch| {
                batch.emits() && batch.geometry != u32::MAX && batch.scope.is_none()
            });
            now.extend(world.map(|batch| (plan.producer as u32, batch.geometry)));
        }
        now.sort_unstable();
        now.dedup();
        let old = self.drawn.remove(view).unwrap_or_default();
        if !self.tracking {
            self.drawn.set(view, now);
            self.scratch = old;
            return;
        }
        let (mut a, mut b) = (0, 0);
        while a < old.len() || b < now.len() {
            #[cfg(debug_assertions)]
            {
                counters.geometry_user_visits += 1;
            }
            match (old.get(a), now.get(b)) {
                (Some(was), Some(is)) if was == is => {
                    if rebuild {
                        self.users(*was).remove(view, keep, counters);
                        self.users(*was).insert(view, counters);
                    }
                    (a, b) = (a + 1, b + 1);
                }
                (Some(was), is) if is.is_none_or(|is| was < is) => {
                    self.users(*was).remove(view, keep, counters);
                    a += 1;
                }
                (_, is) => {
                    self.users(*is.expect("one list has an entry"))
                        .insert(view, counters);
                    b += 1;
                }
            }
        }
        self.drawn.set(view, now);
        self.scratch = old;
    }

    fn forget(&mut self, view: ViewKey, keep: bool, counters: &mut RenderCounters) {
        let drawn = self.drawn.remove(view).unwrap_or_default();
        if !self.tracking {
            return;
        }
        for drawn in drawn {
            #[cfg(debug_assertions)]
            {
                counters.geometry_user_visits += 1;
            }
            self.users(drawn).remove(view, keep, counters);
        }
    }

    fn wake(&self, producer: u32, geometry: u32, shared: &mut KeySet<ScopeKey>) {
        if !self.tracking {
            shared.insert(ScopeKey(None));
            return;
        }
        let users = self.users.get(producer as usize);
        let users = users.and_then(|row| row.get(geometry as usize));
        shared.extend(
            users
                .into_iter()
                .flat_map(WorldUsers::iter)
                .map(|view| ScopeKey(Some(view.0))),
        );
    }

    fn tracking(&self) -> bool {
        self.tracking
    }

    fn drawn(&self, view: ViewKey) -> Option<&[(u32, u32)]> {
        self.drawn.get(view).map(Vec::as_slice)
    }
}

/// Wakes the views whose last frames drew a producer's world geometry; untracked,
/// the world scope, which one view draws.
pub(crate) fn wake_world(
    views: Option<&dyn GeometryViews>,
    (producer, geometry): (u32, u32),
    shared: &mut KeySet<ScopeKey>,
) {
    match views {
        Some(views) => views.wake(producer, geometry, shared),
        None => {
            shared.insert(ScopeKey(None));
        }
    }
}

impl crate::Renderer {
    /// [`crate::Renderer::new`] for a host that seats one view: its plain
    /// frames record nothing, so it links no geometry-user tracking.
    pub fn single(
        capabilities: exact_gpu_device::Capabilities,
        generation: u32,
        identity: u64,
    ) -> crate::Renderer {
        let plain = Some(&crate::frame::PLAIN);
        Self::empty(capabilities, generation, identity, plain)
    }

    /// Records the world geometries each frame draws, plain or scheduled,
    /// without tracking users, so tracking started later begins from them.
    /// [`crate::Renderer::new`] and [`crate::Renderer::frame_scheduled`] call
    /// it; a host that seats a second view on a single renderer calls it first.
    #[doc(hidden)]
    pub fn record_view_geometry(&mut self) {
        if self.world_views.is_none() {
            self.world_views = Some(Box::<WorldViews>::default());
        }
    }

    pub(crate) fn tracks_view_geometry(&self) -> bool {
        self.world_views
            .as_ref()
            .is_some_and(|views| views.tracking())
    }

    /// Tracks which views draw each world geometry, so a rewrite of one wakes
    /// only those views. A host that draws plain frames calls it once a second
    /// view is attached; [`crate::Renderer::frame_scheduled`] calls it once two
    /// views are seated. A seated view whose last frame was recorded counts as
    /// drawing what that frame drew; any other counts as drawing every geometry
    /// until its next frame.
    #[doc(hidden)]
    pub fn track_view_geometry(&mut self) {
        if self.tracks_view_geometry() {
            return;
        }
        let recorded = self.world_views.take();
        let recorded = recorded.filter(|_| !self.fault(RenderFault::TrackingFromEveryGeometry));
        let mut views = WorldViews {
            tracking: true,
            ..WorldViews::default()
        };
        let all: Vec<(u32, u32)> = (self.slots.iter().enumerate())
            .flat_map(|(p, slot)| {
                (0..slot.registered.geometry.len() as u32).map(move |g| (p as u32, g))
            })
            .collect();
        for seat in self.seats.keys() {
            let drawn = recorded.as_ref().and_then(|recorded| recorded.drawn(seat));
            let drawn = drawn.map_or_else(|| all.clone(), <[_]>::to_vec);
            for &geometry in &drawn {
                #[cfg(debug_assertions)]
                {
                    self.counters.geometry_user_visits += 1;
                }
                views.users(geometry).insert(seat, &mut self.counters);
            }
            views.drawn.set(seat, drawn);
        }
        self.world_views = Some(Box::new(views));
    }
}

/// Vertices a producer registered, and the indices that draw them.
pub(crate) struct Geometry {
    /// Overlay scopes with a batch that draws this geometry.
    pub scopes: KeySet<ScopeKey>,
    pub layout: Vec<VertexFormat>,
    pub vertices: Mirror,
    pub indices: Option<Mirror>,
    pub arrival: Option<Box<dyn crate::arrival::GeometryArrival>>,
    /// The lowest and the highest index of each range of indices a batch has
    /// drawn: indices do not change, so a range is read once.
    pub(crate) reaches: RefCell<KeyMap<(u32, u32), (u32, u32)>>,
}

impl Geometry {
    /// Refuses, with the fix, vertices that are not whole or indices past them.
    pub fn new(
        producer: &'static str,
        layout: &[VertexFormat],
        vertices: Vec<u8>,
        indices: Option<Vec<u32>>,
    ) -> Geometry {
        let stride = layout.iter().map(|format| bytes_of(*format)).sum::<u64>() as usize;
        if stride == 0 || vertices.is_empty() || !vertices.len().is_multiple_of(stride) {
            crate::refusal::geometry_vertices(producer, vertices.len(), stride);
        }
        let count = (vertices.len() / stride) as u32;
        if let Some(indices) = &indices {
            let Some(highest) = indices.iter().copied().max() else {
                crate::refusal::geometry_empty_indices(producer);
            };
            if highest >= count {
                crate::refusal::geometry_index(producer, highest, count);
            }
        }
        let bytes = |indices: Vec<u32>| indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        Geometry {
            scopes: KeySet::new(),
            layout: layout.to_vec(),
            vertices: Mirror::of(stride, vertices),
            indices: indices.map(|indices| Mirror::of(4, bytes(indices))),
            arrival: None,
            reaches: RefCell::new(KeyMap::new()),
        }
    }

    pub fn remember(&mut self, which: usize, first: u32, count: u32) {
        if let Some(arrival) = &mut self.arrival {
            arrival.remember(which, first, count);
        }
    }

    /// The lowest and the highest vertex that `count` elements from `first` draw,
    /// before a base vertex is added. The range is inside the geometry.
    pub fn reach(&self, first: u32, count: u32) -> (u32, u32) {
        let Some(indices) = &self.indices else {
            return (first, (first + count).saturating_sub(1));
        };
        let read = || {
            let words = indices.bytes(first, first + count).chunks_exact(4);
            let words = words.map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]]));
            words.fold((u32::MAX, 0), |(low, high), index| {
                (low.min(index), high.max(index))
            })
        };
        let mut reaches = self.reaches.borrow_mut();
        if let Some(&reach) = reaches.get((first, count)) {
            return reach;
        }
        let reach = read();
        reaches.set((first, count), reach);
        reach
    }

    /// How many elements a batch may draw: indices, or vertices when there are none.
    pub fn len(&self) -> u32 {
        self.indices.as_ref().unwrap_or(&self.vertices).len()
    }
}

pub(crate) struct Row {
    scope: Scope,
    owner: Owner,
    record: Record,
    part: u32,
    ordered_by_pose: bool,
    told_pose: bool,
    pending_view: bool,
    /// Drawn in a blended phase, whose order a move of its pose changes.
    watched: bool,
    born: u64,
    /// The next world record of the same entity index, or `NONE`.
    next: u32,
}

const NONE: u32 = u32::MAX;

/// A record's key: whose it is, its owner, and which part of the owner.
pub(crate) type Key = (Scope, Owner, u32);

/// A record's index, with its entity index when it is found from that.
type Index = (Option<u32>, u32);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PoseUse {
    Sync,
    Break,
    Order(u32),
    Bound(u32),
}

/// One producer's records. What a frame reads is declared first.
pub(crate) struct Store {
    rows: Vec<Option<Row>>,
    pub seams: Option<Box<dyn SeamRecords>>,
    pub(crate) edits: &'static OrderHooks,
    /// Each scope's records, in the order drawn.
    /// Bounded by the world's scope plus the renderer's attached views.
    lists: KeyMap<ScopeKey, List>,
    chunks: Chunks,
    pub records: Mirror,
    pub order: Mirror,
    pub payloads: Payloads,
    pub(crate) clips: Option<Box<crate::clip::ClipTable>>,
    pub(crate) clip_hooks: Option<&'static crate::clip::ClipHooks>,
    pub tie_by_slot: bool,
    pub track_poses: bool,
    pub owner_changes: Vec<OwnerChange>,
    pub has_pose_order: bool,
    /// Advances when a record is written, removed or moved in its list, or a
    /// watched one's pose moves (counted where the move is ordered).
    pub revision: u64,
    #[cfg(debug_assertions)]
    pub order_keys_evaluated: u64,
    serial: u64,
    /// Reusable world-scope pose-move queue; avoids map lookups on the hot path.
    pending_world: Vec<(u32, Pose)>,
    /// One reusable queue per attached view overlay.
    pub pending: KeyMap<ScopeKey, Vec<u32>>,
    /// Records of instances and of views' overlays. A world record of an entity is
    /// found from its entity index instead (`by_entity`, then `Row::next`).
    keys: OrderedMap<Key, u32>,
    free: KeySet<u32>,
    /// One more than the highest entity pose slot a record has named.
    entities: u32,
    #[cfg(debug_assertions)]
    steps: std::cell::Cell<u64>,
    #[cfg(debug_assertions)]
    pub uses_counted: std::cell::Cell<u64>,
    #[cfg(debug_assertions)]
    pub planning_steps: std::cell::Cell<u64>,
    by_entity: Vec<u32>,
    /// The renderer's seeded faults.
    #[cfg(debug_assertions)]
    pub faults: u128,
}

impl Store {
    /// A store whose payload records are `payload` bytes each.
    pub fn new(payload: usize) -> Store {
        Store {
            rows: Vec::new(),
            seams: None,
            edits: &PLAIN_ORDER,
            lists: KeyMap::new(),
            chunks: Chunks::default(),
            records: Mirror::new(&[0; RECORD_BYTES]),
            order: Mirror::new(&[0; 4]),
            payloads: Payloads::new(payload),
            clips: None,
            clip_hooks: None,
            tie_by_slot: false,
            track_poses: false,
            owner_changes: Vec::new(),
            has_pose_order: false,
            revision: 0,
            #[cfg(debug_assertions)]
            order_keys_evaluated: 0,
            serial: 1,
            pending_world: Vec::new(),
            pending: KeyMap::new(),
            keys: OrderedMap::new(),
            free: KeySet::new(),
            entities: 0,
            #[cfg(debug_assertions)]
            steps: Default::default(),
            #[cfg(debug_assertions)]
            uses_counted: Default::default(),
            #[cfg(debug_assertions)]
            planning_steps: Default::default(),
            by_entity: Vec::new(),
            #[cfg(debug_assertions)]
            faults: 0,
        }
    }

    #[cfg(debug_assertions)]
    pub fn key_comparisons(&self) -> u64 {
        self.keys.comparisons() + self.steps.get()
    }

    /// A world record of an entity is in its entity index's chain.
    fn chained(&self, key: &Key) -> Option<u32> {
        match (key.0, &key.1) {
            (None, Owner::Entity(e)) if !self.seeded(RenderFault::RecordKeySearch) => Some(e.index),
            _ => None,
        }
    }

    /// Whether a fault was injected. A release build has none.
    pub(crate) fn seeded(&self, _fault: RenderFault) -> bool {
        #[cfg(debug_assertions)]
        return self.faults >> _fault as u32 & 1 != 0;
        #[cfg(not(debug_assertions))]
        false
    }

    /// What `writes` moves in a list advance the revision by.
    fn revised(&self, writes: u64) -> u64 {
        writes * !self.seeded(RenderFault::RekeyUnrevised) as u64
    }

    /// The index of a key's record.
    pub(crate) fn find(&self, key: &Key) -> Option<u32> {
        let Some(entity) = self.chained(key) else {
            return self.keys.get(key).copied();
        };
        let mut at = *self.by_entity.get(entity as usize)?;
        while at != NONE {
            #[cfg(debug_assertions)]
            self.steps.set(self.steps.get() + 1);
            let row = self.rows[at as usize].as_ref().expect("a chained row");
            if row.part == key.2 && row.owner == key.1 {
                return Some(at);
            }
            at = row.next;
        }
        None
    }

    /// Indexes a new record; returns the next record of its chain.
    fn link(keys: &mut OrderedMap<Key, u32>, by: &mut Vec<u32>, key: &Key, at: Index) -> u32 {
        let (Some(entity), index) = at else {
            keys.insert(key.clone(), at.1);
            return NONE;
        };
        if by.len() <= entity as usize {
            by.resize(entity as usize + 1, NONE);
        }
        std::mem::replace(&mut by[entity as usize], index)
    }

    /// Takes a record out of its index.
    fn unlink(&mut self, key: &Key) -> Option<u32> {
        let Some(entity) = self.chained(key) else {
            return self.keys.remove(key);
        };
        let index = self.find(key)?;
        let next = self.rows[index as usize].as_ref()?.next;
        let mut at = self.by_entity[entity as usize];
        if at == index {
            self.by_entity[entity as usize] = next;
            return Some(index);
        }
        loop {
            let row = self.rows[at as usize].as_mut().expect("a chained row");
            if row.next == index {
                row.next = next;
                return Some(index);
            }
            at = row.next;
        }
    }

    /// How many records a scope has.
    pub fn len(&self, scope: Scope) -> u32 {
        self.lists.get(ScopeKey(scope)).map_or(0, List::len)
    }

    /// How many entity pose slots the records have named.
    pub fn entities(&self) -> u32 {
        self.entities
    }

    /// One more than the highest record index in use.
    pub fn high(&self) -> u32 {
        self.rows.len() as u32
    }

    /// The entries the order buffer holds: whole chunks.
    pub fn ordered(&self) -> u32 {
        self.chunks.high() * CHUNK
    }

    /// A scope's records in the order drawn, each with its owner.
    pub fn drawn(&self, scope: Scope) -> impl Iterator<Item = (&Owner, &Record)> {
        let list = self
            .lists
            .get(ScopeKey(scope))
            .into_iter()
            .flat_map(List::iter);
        list.map(|index| {
            let row = self.rows[index as usize].as_ref().expect("an ordered row");
            (&row.owner, &row.record)
        })
    }

    /// The clip slot encoded on the record at draw-order position `at`.
    pub(crate) fn order_clip(&self, at: u32) -> u32 {
        let index = u32::from_le_bytes(self.order.get(at).try_into().expect("an order entry"));
        self.rows[index as usize]
            .as_ref()
            .expect("an ordered row")
            .record
            .clip
    }

    /// The pose slot of the record instance `at` of the draw order draws, which
    /// is watched from now: a move of its pose advances the revision.
    ///
    /// # Panics
    /// When the record does not follow its pose (`Draw::ordered_by_pose`).
    pub fn watch(&mut self, at: u32) -> u32 {
        let index = u32::from_le_bytes(self.order.get(at).try_into().expect("an order entry"));
        let row = self.rows[index as usize].as_mut().expect("an ordered row");
        assert!(
            row.ordered_by_pose,
            "a record drawn back to front follows its pose: draw it `ordered_by_pose`"
        );
        row.watched = true;
        row.record.pose
    }

    /// The instances that draw a scope's records with keys in `keys`.
    pub fn spans(&self, scope: Scope, keys: &Range<u64>) -> Vec<(u32, u32)> {
        let list = self.lists.get(ScopeKey(scope));
        list.map_or(Vec::new(), |list| list.spans(keys))
    }

    #[cfg(all(test, debug_assertions))]
    pub fn planning_work(&self) -> (u64, u64) {
        (
            self.planning_steps.get(),
            self.lists.comparisons()
                + self
                    .lists
                    .iter()
                    .map(|(_, list)| list.planning_work())
                    .sum::<u64>(),
        )
    }
    #[inline]
    pub fn planning_step(&self) {
        #[cfg(debug_assertions)]
        self.planning_steps.set(self.planning_steps.get() + 1);
    }

    /// Counted records' order positions and repetitions in one scope and key range.
    pub fn counts(&self, scope: Scope, keys: &Range<u64>) -> Vec<(u32, u32)> {
        let Some(list) = self.lists.get(ScopeKey(scope)) else {
            return Vec::new();
        };
        self.seams
            .as_ref()
            .map_or(&[][..], |seams| seams.counts())
            .iter()
            .filter_map(|&index| {
                self.planning_step();
                let row = self.rows[index as usize].as_ref()?;
                if row.scope != scope || !keys.contains(&row.record.sort) {
                    return None;
                }
                let key = (scope, row.owner.clone(), row.part);
                let entry = entry(row.record.sort, &key, index, self.tie_by_slot);
                Some((list.position(&entry), row.record.count.unwrap()))
            })
            .collect()
    }

    pub fn get(&self, key: &Key) -> Option<Record> {
        let index = self.find(key)?;
        Some(self.rows[index as usize].as_ref()?.record)
    }

    /// The keys of a scope's records, in key order, for development checks.
    #[cfg(debug_assertions)]
    pub fn keys(&self, scope: Scope) -> Vec<Key> {
        match scope {
            None => {
                let mut keys = self.chained_keys();
                keys.extend(self.keys.keys().filter(|key| key.0.is_none()).cloned());
                keys
            }
            Some(view) => self.view_keys(view, false, &mut 0),
        }
    }

    /// The keys of a view's overlay, in key order: one range of the index,
    /// counting each key visited. `walk` visits every key (a seeded fault).
    pub fn view_keys(
        &self,
        view: exact_game_core::ViewId,
        walk: bool,
        visits: &mut u64,
    ) -> Vec<Key> {
        let scope = Some(view);
        #[cfg(debug_assertions)]
        if walk {
            *visits += self.keys.len() as u64;
            return self
                .keys
                .keys()
                .filter(|key| key.0 == scope)
                .cloned()
                .collect();
        }
        #[cfg(not(debug_assertions))]
        let _ = walk;
        let mut keys = Vec::new();
        let first = (scope, Owner::Entity(exact_game_core::Entity::default()), 0);
        for (key, _) in self.keys.range_from(&first) {
            *visits += 1;
            if key.0 != scope {
                break;
            }
            keys.push(key.clone());
        }
        keys
    }

    /// The world's records of entities, chained from their entity indexes: they
    /// come before its instances.
    #[cfg(debug_assertions)]
    fn chained_keys(&self) -> Vec<Key> {
        let mut keys = Vec::new();
        let chained = !self.seeded(RenderFault::KeysFromMap);
        for &head in self.by_entity.iter().filter(|_| chained) {
            let (from, mut at) = (keys.len(), head);
            while at != NONE {
                let row = self.rows[at as usize].as_ref().expect("a chained row");
                let key = (None, row.owner.clone(), row.part);
                keys.insert(from + keys[from..].partition_point(|k| *k < key), key);
                at = row.next;
            }
        }
        keys
    }

    /// Counts one record more, or one fewer, that names what a record names: its
    /// payload and its run of poses.
    fn name(&mut self, record: &Record, poses: &mut Instances, scope: Scope, names: bool) {
        let payload = record.payload.and_then(|id| self.payloads.named(id));
        let run = record.poses.and_then(|run| poses.named(run));
        let sk = ScopeKey(scope);
        #[cfg(debug_assertions)]
        self.uses_counted.set(self.uses_counted.get() + 1);
        for named in payload.into_iter().chain(run) {
            if named.get(sk).is_none() {
                named.set(sk, 0);
            }
            let count = named.get_mut(sk).expect("the scope count just inserted");
            *count = if names { *count + 1 } else { *count - 1 };
            if *count == 0 {
                named.erase(sk);
            }
        }
    }

    /// Makes a key's record what `draw` says, adding it when there is none.
    /// Returns the bytes marked. `to_end` is a seeded fault of the order.
    pub fn set(&mut self, key: Key, draw: &Draw, poses: &mut Instances, to_end: bool) -> u64 {
        (self.edits.set)(self, key, draw, poses, to_end)
    }

    fn set_ordered<const SPATIAL: bool>(
        &mut self,
        key: Key,
        draw: &Draw,
        poses: &mut Instances,
        to_end: bool,
    ) -> u64 {
        if let Some(install) = draw.install {
            install(self);
        }
        let mut marked = 0;
        let row = |index: &u32| self.rows[*index as usize].as_ref().expect("a keyed row");
        let was = self.find(&key).map(|index| (index, row(&index).record));
        let chained = self.chained(&key);
        // A record that names what it named counts no use more or fewer.
        let renames = was
            .is_none_or(|(_, record)| (record.payload, record.poses) != (draw.payload, draw.poses))
            || self.seeded(RenderFault::RenameUnchanged);
        if let Some((_, record)) = was.filter(|_| renames) {
            self.name(&record, poses, key.0, false);
        }
        let sk = ScopeKey(key.0);
        if self.lists.get(sk).is_none() {
            self.lists.set(sk, List::default());
        }
        let list = self
            .lists
            .get_mut(sk)
            .expect("the scope list just inserted");
        let (index, pose, placed, next) = match was {
            Some((index, record)) => {
                let placed = record.sort == draw.sort;
                if !placed {
                    let entry = entry(record.sort, &key, index, self.tie_by_slot);
                    marked += list.remove(
                        entry,
                        &mut self.chunks,
                        &mut Edits::<SPATIAL>::new(&mut self.seams),
                        &mut self.order,
                        to_end,
                    );
                }
                let next = self.rows[index as usize].as_ref().map_or(NONE, |r| r.next);
                (index, record.pose, placed, next)
            }
            None => {
                let index = self.free.pop_first().unwrap_or(self.rows.len() as u32);
                let pose = match &key.1 {
                    Owner::Entity(entity) => {
                        self.entities = self.entities.max(entity.index + 1);
                        entity.index
                    }
                    Owner::Instance { .. } => poses.acquire(&(key.0, key.1.clone())),
                };
                if index as usize == self.rows.len() {
                    self.rows.push(None);
                }
                let at = (chained, index);
                let next = Self::link(&mut self.keys, &mut self.by_entity, &key, at);
                (index, pose, false, next)
            }
        };
        let told = self.track_poses;
        let before_told = was.is_some() && self.track_poses;
        if told != before_told {
            self.owner_changes
                .push((key.0, key.1.clone(), pose, PoseUse::Sync, told));
        }
        let ordered = draw.ordered_by_pose && self.has_pose_order;
        let was_ordered = self.rows[index as usize]
            .as_ref()
            .is_some_and(|r| r.ordered_by_pose);
        if ordered != was_ordered {
            self.owner_changes
                .push((key.0, key.1.clone(), pose, PoseUse::Order(index), ordered));
        }
        let record = Record {
            pose,
            payload: draw.payload,
            words: draw.words,
            poses: draw.poses,
            sort: draw.sort,
            clip: draw.clip,
            count: draw.count,
        };
        marked += self.records.set(index, &record.encode());
        if !placed {
            let entry = entry(draw.sort, &key, index, self.tie_by_slot);
            marked += list.insert(
                entry,
                &mut self.chunks,
                &mut Edits::<SPATIAL>::new(&mut self.seams),
                &mut self.order,
                to_end,
            );
        }
        if renames {
            self.name(&record, poses, key.0, true);
        }
        if let Some(hooks) = self.clip_hooks {
            let old_clip = was.map_or(0, |(_, r)| r.clip);
            (hooks.on_change)(self, key.0, old_clip, record.clip);
        }
        if let Some(seams) = &mut self.seams {
            seams.set(
                (index, pose),
                &key,
                self.rows[index as usize].as_ref(),
                draw,
                &mut self.owner_changes,
            );
        }
        let (scope, owner) = (key.0, key.1);
        self.revision = self.revision.wrapping_add(1);
        self.rows[index as usize] = Some(Row {
            scope,
            owner,
            record,
            part: key.2,
            ordered_by_pose: ordered,
            told_pose: draw.told_pose,
            pending_view: false,
            watched: false,
            born: self.serial,
            next,
        });
        marked
    }

    pub fn clear_pending(&mut self) {
        self.pending_world.clear();
        self.pending.for_each_mut(|_, pending| pending.clear());
    }

    /// Queues a subscribed record for pose-order evaluation after look updates.
    /// `eager` evaluates the order rule before look removals and replacements (a seeded fault).
    pub fn moved(&mut self, scope: Scope, index: u32, pose: &Pose, eager: Option<PoseOrder>) {
        if let Some(order) = eager {
            let row = self.rows[index as usize]
                .as_ref()
                .expect("a subscribed record");
            let sort = order(row.record.sort, pose);
            if sort == u64::MAX {
                crate::refusal::pose_key();
            }
        }
        if scope.is_none() {
            self.pending_world.push((index, *pose));
            return;
        }
        let row = self.rows[index as usize]
            .as_mut()
            .expect("a subscribed record");
        if !row.pending_view {
            row.pending_view = true;
            let sk = ScopeKey(scope);
            if self.pending.get(sk).is_none() {
                self.pending.set(sk, Vec::new());
            }
            self.pending.get_mut(sk).unwrap().push(index);
        }
    }

    /// Evaluates pose order for surviving queued subscriptions of `scope`; look
    /// removals and replacements supersede queued moves before this runs.
    fn reorder_with<const SPATIAL: bool>(
        &mut self,
        scope: Scope,
        pose: impl Fn(u32) -> Pose,
        rule: Option<PoseOrder>,
        to_end: bool,
    ) -> (u64, u64) {
        let serial = self.serial;
        self.serial += 1;
        if scope.is_none() {
            if self.pending_world.is_empty() {
                return (0, 0);
            }
            let mut edits = Edits::<SPATIAL>::new(&mut self.seams);
            let pose_order = rule.expect("a registered pose order");
            let (mut bytes, mut writes) = (0, 0);
            let mut list = self.lists.get_mut(ScopeKey(None));
            for (index, current) in self.pending_world.drain(..) {
                let Some(row) = self.rows.get_mut(index as usize).and_then(Option::as_mut) else {
                    continue;
                };
                self.revision = self.revision.wrapping_add(row.watched as u64);
                if row.born == serial || !row.ordered_by_pose {
                    continue;
                }
                #[cfg(debug_assertions)]
                {
                    self.order_keys_evaluated += 1;
                }
                let sort = pose_order(row.record.sort, &current);
                if sort == u64::MAX {
                    crate::refusal::pose_key();
                }
                if sort == row.record.sort {
                    continue;
                }
                let key = (row.scope, row.owner.clone(), row.part);
                let before = entry(row.record.sort, &key, index, self.tie_by_slot);
                let list = list.as_deref_mut().expect("a subscribed scope");
                bytes += list.rekey(
                    before,
                    sort,
                    &mut self.chunks,
                    &mut edits,
                    &mut self.order,
                    to_end,
                );
                row.record.sort = sort;
                writes += 1;
            }
            self.revision = self.revision.wrapping_add(self.revised(writes));
            return (bytes, writes);
        }
        let sk = ScopeKey(scope);
        let Some(pending) = self.pending.get_mut(sk) else {
            return (0, 0);
        };
        if pending.is_empty() {
            return (0, 0);
        }
        let mut edits = Edits::<SPATIAL>::new(&mut self.seams);
        let pose_order = rule.expect("a registered pose order");
        let (mut bytes, mut writes) = (0, 0);
        let mut list = self.lists.get_mut(sk);
        for index in pending.drain(..) {
            let Some(row) = self.rows.get_mut(index as usize).and_then(Option::as_mut) else {
                continue;
            };
            if !row.pending_view {
                continue;
            }
            row.pending_view = false;
            self.revision = self.revision.wrapping_add(row.watched as u64);
            if row.born == serial || !row.ordered_by_pose {
                continue;
            }
            let current = pose(row.record.pose);
            #[cfg(debug_assertions)]
            {
                self.order_keys_evaluated += 1;
            }
            let sort = pose_order(row.record.sort, &current);
            if sort == u64::MAX {
                crate::refusal::pose_key();
            }
            if sort == row.record.sort {
                continue;
            }
            let key = (row.scope, row.owner.clone(), row.part);
            let before = entry(row.record.sort, &key, index, self.tie_by_slot);
            let list = list.as_deref_mut().expect("a subscribed scope");
            bytes += list.rekey(
                before,
                sort,
                &mut self.chunks,
                &mut edits,
                &mut self.order,
                to_end,
            );
            row.record.sort = sort;
            writes += 1;
        }
        self.revision = self.revision.wrapping_add(self.revised(writes));
        (bytes, writes)
    }

    /// Removes a key's record. Returns it and the bytes marked.
    pub fn remove(
        &mut self,
        key: &Key,
        poses: &mut Instances,
        to_end: bool,
    ) -> Option<(Record, u64)> {
        (self.edits.remove)(self, key, poses, to_end)
    }

    fn remove_ordered<const SPATIAL: bool>(
        &mut self,
        key: &Key,
        poses: &mut Instances,
        to_end: bool,
    ) -> Option<(Record, u64)> {
        let index = self.unlink(key)?;
        let row = self.rows[index as usize].take().expect("a keyed row");
        if let Some(seams) = &mut self.seams {
            seams.remove(index, &row, &mut self.owner_changes);
        }
        self.revision = self.revision.wrapping_add(1);
        if self.track_poses {
            self.owner_changes
                .push((key.0, key.1.clone(), row.record.pose, PoseUse::Sync, false));
        }
        if row.ordered_by_pose {
            self.owner_changes.push((
                key.0,
                key.1.clone(),
                row.record.pose,
                PoseUse::Order(index),
                false,
            ));
        }
        self.name(&row.record, poses, key.0, false);
        if let Some(hooks) = self.clip_hooks {
            (hooks.on_change)(self, key.0, row.record.clip, 0);
        }
        if matches!(row.owner, Owner::Instance { .. }) {
            poses.release(&(row.scope, row.owner));
        }
        self.free.insert(index);
        // The highest indexes go when they are free, so the next record reuses the
        // lowest and a store that empties holds nothing.
        while self.rows.last().is_some_and(Option::is_none) {
            self.rows.pop();
            self.free.remove(self.rows.len() as u32);
        }
        let sk = ScopeKey(key.0);
        let list = self.lists.get_mut(sk).expect("a keyed row's list");
        let entry = entry(row.record.sort, key, index, self.tie_by_slot);
        let marked = list.remove(
            entry,
            &mut self.chunks,
            &mut Edits::<SPATIAL>::new(&mut self.seams),
            &mut self.order,
            to_end,
        );
        if list.len() == 0 {
            self.lists.erase(sk);
        }
        Some((row.record, marked))
    }
}

fn entry(sort: u64, key: &Key, slot: u32, tie_by_slot: bool) -> crate::order::Entry {
    let Ok(part) = u16::try_from(key.2) else {
        crate::refusal::part_limit();
    };
    let owner = if tie_by_slot {
        Owner::Entity(exact_game_core::Entity {
            index: slot,
            generation: 0,
        })
    } else {
        key.1.clone()
    };
    crate::order::Entry((sort, owner, if tie_by_slot { 0 } else { part }), slot)
}
#[cfg(test)]
#[path = "../tests/unit/reaches.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/unit/payload_runs.rs"]
mod payload_run_tests;

type OwnerChange = (Scope, Owner, u32, PoseUse, bool);

pub(crate) struct OrderHooks {
    set: fn(&mut Store, Key, &Draw, &mut Instances, bool) -> u64,
    remove: RemoveRecord,
    pub(crate) reorder: ReorderScope,
}

type RemoveRecord = fn(&mut Store, &Key, &mut Instances, bool) -> Option<(Record, u64)>;
pub(crate) type PoseOrder = fn(u64, &Pose) -> u64;
type ReorderScope =
    fn(&mut crate::renderer::Slot, Scope, &crate::renderer::PoseMap, bool) -> (u64, u64);

impl OrderHooks {
    const fn for_store<const SPATIAL: bool>() -> Self {
        Self {
            set: Store::set_ordered::<SPATIAL>,
            remove: Store::remove_ordered::<SPATIAL>,
            reorder: |slot, scope, poses, end| {
                slot.store.reorder_with::<SPATIAL>(
                    scope,
                    |i| poses.get(i),
                    slot.registered.pose_order,
                    end,
                )
            },
        }
    }
}

const PLAIN_ORDER: OrderHooks = OrderHooks::for_store::<false>();
pub(crate) const SPATIAL_ORDER: OrderHooks = OrderHooks::for_store::<true>();

struct Edits<'a, const SPATIAL: bool>(Option<&'a mut crate::spatial::Spatial>);

impl<'a, const SPATIAL: bool> Edits<'a, SPATIAL> {
    fn new(seams: &'a mut Option<Box<dyn SeamRecords>>) -> Self {
        Self(if SPATIAL {
            seams.as_mut().and_then(|s| s.spatial_mut())
        } else {
            None
        })
    }
}

impl<const SPATIAL: bool> Observer for Edits<'_, SPATIAL> {
    fn touch(&mut self, id: u32, entries: &[crate::order::Entry]) {
        if SPATIAL {
            self.0.as_deref_mut().unwrap().touch(id, entries);
        }
    }
}

pub(crate) trait SeamRecords {
    fn install(&self, renderer: &mut crate::Renderer, store: &mut Store);
    fn spatial(&self) -> Option<&crate::spatial::Spatial>;
    fn spatial_mut(&mut self) -> Option<&mut crate::spatial::Spatial>;
    fn set(
        &mut self,
        at: (u32, u32),
        key: &Key,
        before: Option<&Row>,
        draw: &Draw,
        changes: &mut Vec<OwnerChange>,
    );
    fn remove(&mut self, index: u32, row: &Row, changes: &mut Vec<OwnerChange>);
    fn moved_bound(&mut self, index: u32, pose: &Pose);
    fn counts(&self) -> &[u32];
    fn check(&self, store: &Store, scope: Scope, keys: &Range<u64>);
}

#[derive(Default)]
pub(crate) struct OptionalRecords<T = ()> {
    pub observer: T,
    pub counted: Vec<u32>,
}

pub(crate) fn install_seams(store: &mut Store) {
    if store.seams.is_none() {
        store.seams = Some(Box::<OptionalRecords>::default());
    }
}

impl<T: Observer> SeamRecords for OptionalRecords<T> {
    fn install(&self, renderer: &mut crate::Renderer, store: &mut Store) {
        self.observer.install(renderer, store);
    }
    fn spatial(&self) -> Option<&crate::spatial::Spatial> {
        self.observer.spatial()
    }
    fn spatial_mut(&mut self) -> Option<&mut crate::spatial::Spatial> {
        self.observer.spatial_mut()
    }
    fn set(
        &mut self,
        (index, pose): (u32, u32),
        key: &Key,
        before: Option<&Row>,
        draw: &Draw,
        changes: &mut Vec<OwnerChange>,
    ) {
        self.observer.changed(index, before.is_none());
        if draw.told_pose != before.is_some_and(|r| r.told_pose) {
            changes.push((key.0, key.1.clone(), pose, PoseUse::Break, draw.told_pose));
        }
        if draw.count.is_some() != before.is_some_and(|r| r.record.count.is_some()) {
            if draw.count.is_some() {
                self.counted.push(index);
            } else {
                self.counted.retain(|&i| i != index);
            }
        }
    }
    fn remove(&mut self, index: u32, row: &Row, changes: &mut Vec<OwnerChange>) {
        if let Some(s) = self.observer.spatial_mut() {
            if s.ids[index as usize] != NONE {
                changes.push((
                    row.scope,
                    row.owner.clone(),
                    row.record.pose,
                    PoseUse::Bound(index),
                    false,
                ));
            }
        }
        if row.record.count.is_some() {
            self.counted.retain(|&i| i != index);
        }
        if row.told_pose {
            changes.push((
                row.scope,
                row.owner.clone(),
                row.record.pose,
                PoseUse::Break,
                false,
            ));
        }
    }
    fn moved_bound(&mut self, index: u32, pose: &Pose) {
        self.observer.moved(index, pose);
    }
    fn counts(&self) -> &[u32] {
        &self.counted
    }
    fn check(&self, store: &Store, scope: Scope, keys: &Range<u64>) {
        if self.counted.iter().any(|&i| {
            store.rows[i as usize]
                .as_ref()
                .is_some_and(|r| r.scope == scope && keys.contains(&r.record.sort))
        }) {
            crate::refusal::counted_range();
        }
    }
}
