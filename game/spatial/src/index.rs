//! The grid: each entity's box by its index, the cells its box reaches, and the
//! coarse list; brought up to the world's revision from its marks.

use crate::members::{Cost, Members};
use crate::shape::{axis, finite, Aabb, Wide};
use crate::{Extent, Layers, Seed, Work};
use exact_game_core::engine::{self, EngineKey};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::{Entity, Revision, World, WorldMatrix, WorldPose};
use std::cell::Cell;
use std::collections::btree_map::{BTreeMap, Entry as Slot};

/// A cell's coordinates: a point `p` is in the cell `floor(p / size)` on each axis.
pub(crate) type Key = [i32; 3];

/// How far from the origin, in cells on any axis, a box is kept in the grid. A box
/// that reaches farther is kept in the coarse list, so every cell coordinate the
/// grid holds is small enough that a cell is many times the spacing of the `f64`
/// values near it, and every count of cells fits in 64 bits.
pub(crate) const LIMIT: i32 = 1 << 18;

/// One entity as the index holds it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub entity: Entity,
    pub aabb: Aabb,
    pub layers: u32,
    /// The cells its box reaches, least and greatest; `None` in the coarse list.
    pub span: Option<(Key, Key)>,
}

impl Entry {
    /// The same entry, bit for bit.
    fn same(&self, other: &Entry) -> bool {
        self.entity == other.entity
            && self.aabb.bits() == other.aabb.bits()
            && self.layers == other.layers
            && self.span == other.span
    }
}

/// The index: never saved, never hashed, and never in a checkpoint.
#[derive(Clone)]
pub(crate) struct Index {
    /// A cell's edge, in world units.
    pub size: f32,
    /// A box that reaches more cells than this is kept in the coarse list.
    pub coarse_cells: u64,
    /// The world's revision the index was last brought up to, in this store;
    /// `None` until its first refresh, and after a load.
    pub since: Option<Revision>,
    /// Each cell that holds an entity: their indexes, ascending.
    pub cells: BTreeMap<Key, Members>,
    /// The indexes of the boxes kept out of the grid, ascending.
    pub coarse: Members,
    /// Each entity's entry, by its index.
    pub entries: Vec<Option<Entry>>,
    /// For each axis, how many cells that hold an entity lie at each coordinate:
    /// so the least and greatest are those of the cells held now.
    axes: [BTreeMap<i32, u32>; 3],
    /// Scratch of the refresh.
    changed: Vec<Entity>,
    marked: Vec<u32>,
    pub work: Cell<Work>,
    #[cfg(debug_assertions)]
    pub seeds: u32,
    /// The tick of the last refresh, which only a seed reads.
    pub ticked: Option<u64>,
}

impl Index {
    pub fn new(size: f32, coarse_cells: u64) -> Index {
        Index {
            size,
            coarse_cells,
            since: None,
            cells: BTreeMap::new(),
            coarse: Members::default(),
            entries: Vec::new(),
            axes: Default::default(),
            changed: Vec::new(),
            marked: Vec::new(),
            work: Cell::default(),
            #[cfg(debug_assertions)]
            seeds: 0,
            ticked: None,
        }
    }

    #[inline]
    pub fn seeded(&self, _seed: Seed) -> bool {
        #[cfg(debug_assertions)]
        return self.seeds & (1 << _seed as u32) != 0;
        #[cfg(not(debug_assertions))]
        false
    }

    #[inline]
    pub fn count(&self, _count: impl FnOnce(&mut Work)) {
        #[cfg(debug_assertions)]
        {
            let mut work = self.work.get();
            _count(&mut work);
            self.work.set(work);
        }
    }

    pub fn entry(&self, index: u32) -> Option<&Entry> {
        self.entries.get(index as usize)?.as_ref()
    }

    /// The cell a coordinate is in, `floor(x / size)` in `f64`, held to one cell
    /// past the grid's limit: a function that never decreases as `x` grows, so
    /// boxes that meet are in cells that meet.
    pub fn cell(&self, x: f64) -> i32 {
        let (q, limit) = (x / f64::from(self.size), f64::from(LIMIT + 1));
        if q >= limit {
            LIMIT + 1
        } else if q <= -limit {
            -LIMIT - 1
        } else {
            let t = q as i32;
            t - i32::from(f64::from(t) > q)
        }
    }

    /// The cells from the one `lo` is in to the one `hi` is in.
    pub fn cells_of(&self, lo: Wide, hi: Wide) -> (Key, Key) {
        let short = i32::from(self.seeded(Seed::CellRangeShort));
        let key = |v: Wide, less: i32| [0, 1, 2].map(|i| self.cell(v[i]) - less);
        (key(lo, 0), key(hi, short))
    }

    /// The least and greatest cells that hold an entity now; under its seed, that
    /// ever held one.
    pub fn bounds(&self) -> Option<(Key, Key)> {
        let ends = |i: usize| {
            Some((
                *self.axes[i].first_key_value()?.0,
                *self.axes[i].last_key_value()?.0,
            ))
        };
        let (x, y, z) = (ends(0)?, ends(1)?, ends(2)?);
        Some(([x.0, y.0, z.0], [x.1, y.1, z.1]))
    }

    /// Brings the index up to the world's revision: every row of a world pose, an
    /// extent or a layer mask marked since it last looked, written or removed, is
    /// read again; before its first look, every entity is.
    pub fn refresh(&mut self, w: &World, key: &EngineKey) {
        let marks = engine::marks(w, key);
        let now = marks.revision();
        let since = match self.since {
            Some(since) if !self.seeded(Seed::RebuildEveryRefresh) => since,
            _ => {
                self.rebuild(w);
                self.since = Some(now);
                return;
            }
        };
        if since == now {
            return;
        }
        let (mut changed, mut marked) = (
            std::mem::take(&mut self.changed),
            std::mem::take(&mut self.marked),
        );
        changed.clear();
        changed.extend(marks.changed::<WorldPose>(since));
        changed.extend(marks.changed::<Extent>(since));
        changed.extend(marks.changed::<Layers>(since));
        changed.sort_unstable_by_key(|e| e.index);
        changed.dedup();
        marked.clear();
        if !self.seeded(Seed::ChangedOnly) {
            marked.extend(marks.marked::<WorldPose>(since));
            marked.extend(marks.marked::<Extent>(since));
            marked.extend(marks.marked::<Layers>(since));
        }
        marked.extend(changed.iter().map(|e| e.index));
        marked.sort_unstable();
        marked.dedup();
        for &index in &marked {
            self.count(|c| c.rows += 1);
            let entity = match changed.binary_search_by_key(&index, |e| e.index) {
                Ok(at) => Some(changed[at]),
                Err(_) => self.entry(index).map(|e| e.entity),
            };
            let entry = entity.and_then(|e| self.read(w, e));
            self.set(index, entry);
        }
        (self.changed, self.marked) = (changed, marked);
        self.since = Some(now);
    }

    /// Every entity with a world pose and an extent, read in entity order into an
    /// empty index.
    pub fn rebuild(&mut self, w: &World) {
        self.count(|c| c.rebuilds += 1);
        self.cells.clear();
        self.coarse = Members::new(self.seeded(Seed::Shifting));
        self.entries.clear();
        self.axes = Default::default();
        type Row<'a> = (
            &'a WorldPose,
            &'a Extent,
            Option<&'a Layers>,
            Option<&'a WorldMatrix>,
        );
        w.query::<Row>()
            .for_each_entity(|e, (pose, extent, layers, matrix)| {
                self.count(|c| c.rows += 1);
                let matrix = matrix.map(|m| &m.0);
                let entry = self.made(e, &pose.0, matrix, extent.half, layers);
                self.set(e.index, Some(entry));
            });
    }

    /// An entity's entry from what it holds now, or `None` when it is not alive or
    /// lacks a world pose or an extent.
    fn read(&self, w: &World, e: Entity) -> Option<Entry> {
        let (pose, extent) = (w.get::<WorldPose>(e)?, w.get::<Extent>(e)?);
        let matrix = w.get::<WorldMatrix>(e);
        let layers = w.get::<Layers>(e);
        let made = self.made(
            e,
            &pose.0,
            matrix.as_ref().map(|m| &m.0),
            extent.half,
            layers.as_deref(),
        );
        Some(made)
    }

    #[track_caller]
    fn made(
        &self,
        e: Entity,
        pose: &Pose,
        matrix: Option<&[[f32; 4]; 4]>,
        half: Vec3,
        layers: Option<&Layers>,
    ) -> Entry {
        let checked = !self.seeded(Seed::Unchecked);
        assert!(
            !checked || finite(half) && (0..3).all(|i| axis(half, i) >= 0.0),
            "the extent of entity {e} is {half:?}: each half extent is finite and at least \
             zero; give a point a zero extent"
        );
        let aabb = match self.seeded(Seed::AxisBox) {
            true => Aabb::of(
                &Pose {
                    rotation: Quat::IDENTITY,
                    ..*pose
                },
                None,
                half,
            ),
            false => Aabb::of(pose, matrix, half),
        };
        assert!(
            !checked || aabb.finite(),
            "the box of entity {e} is not finite: its world pose is {pose:?} and its extent \
             {half:?}; give it a finite pose, and an extent its pose keeps within what an f32 \
             holds"
        );
        let (lo, hi) = aabb.wide();
        let (lo, hi) = self.cells_of(lo, hi);
        let reached = (0..3).map(|i| (hi[i] as i64 - lo[i] as i64 + 1) as u64);
        let reached = reached.fold(1u64, |n, d| n.saturating_mul(d));
        let far = (0..3).any(|i| lo[i] < -LIMIT || hi[i] > LIMIT);
        let span = (!far && reached <= self.coarse_cells).then_some((lo, hi));
        let layers = layers.map_or(Layers::ALL.0, |l| l.0);
        Entry {
            entity: e,
            aabb,
            layers,
            span,
        }
    }

    /// Makes an index's entry what is given, moving it between cells only when the
    /// cells its box reaches changed.
    fn set(&mut self, index: u32, entry: Option<Entry>) {
        let i = index as usize;
        let old = self.entries.get(i).copied().flatten();
        let unchanged = match (&old, &entry) {
            (None, None) => true,
            (Some(a), Some(b)) if self.seeded(Seed::KeepsOldHandle) => {
                a.aabb.bits() == b.aabb.bits() && a.layers == b.layers
            }
            (Some(a), Some(b)) => a.same(b),
            _ => false,
        };
        if unchanged {
            return;
        }
        let span = |e: &Option<Entry>| e.map(|e| e.span);
        if span(&old) != span(&entry) {
            self.count(|c| c.moved += 1);
            if let Some(old) = old {
                self.place(index, old.span, false);
            }
            if let Some(new) = entry {
                self.place(index, new.span, true);
            }
        }
        if self.entries.len() <= i {
            self.entries.resize(i + 1, None);
        }
        self.entries[i] = entry;
    }

    /// Adds an index to, or takes it from, every cell of a span, or the coarse list.
    fn place(&mut self, index: u32, span: Option<(Key, Key)>, add: bool) {
        let cost = |me: &Index, cost: Cost| {
            me.count(|c| {
                c.cell_edits += 1;
                c.compared += cost.compared;
                c.shifted += cost.moved;
                c.growth_bytes += cost.growth;
            })
        };
        let Some((lo, hi)) = span else {
            let edited = self.coarse.edit(index, add);
            return cost(self, edited);
        };
        let (shifting, grows) = (self.seeded(Seed::Shifting), self.seeded(Seed::BoundsGrow));
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    let key = [x, y, z];
                    let mut cell = match self.cells.entry(key) {
                        Slot::Occupied(cell) => cell,
                        Slot::Vacant(_) if !add => continue,
                        Slot::Vacant(cell) => {
                            occupy(&mut self.axes, key, true);
                            cell.insert_entry(Members::new(shifting))
                        }
                    };
                    let edited = cell.get_mut().edit(index, add);
                    if cell.get().is_empty() {
                        cell.remove();
                        if !grows {
                            occupy(&mut self.axes, key, false);
                        }
                    }
                    cost(self, edited);
                }
            }
        }
    }

    /// Whether two indexes hold the same entries, cells and coarse list.
    pub fn same(&self, other: &Index) -> bool {
        let live = |x: &Index| {
            x.entries
                .iter()
                .rposition(Option::is_some)
                .map_or(0, |i| i + 1)
        };
        let (a, b) = (&self.entries[..live(self)], &other.entries[..live(other)]);
        let entries = a.len() == b.len()
            && a.iter().zip(b).all(|pair| match pair {
                (Some(a), Some(b)) => a.same(b),
                (None, None) => true,
                _ => false,
            });
        let cells = self.cells.len() == other.cells.len()
            && self
                .cells
                .iter()
                .zip(&other.cells)
                .all(|((k, a), (l, b))| k == l && a.listed() == b.listed());
        entries && cells && self.coarse.listed() == other.coarse.listed() && self.axes == other.axes
    }
}

/// Counts a cell that comes to hold an entity, or holds none any more, at its
/// coordinate on each axis.
fn occupy(axes: &mut [BTreeMap<i32, u32>; 3], key: Key, add: bool) {
    for (axis, at) in axes.iter_mut().zip(key) {
        let n = axis.entry(at).or_insert(0);
        match add {
            true => *n += 1,
            false => *n -= 1,
        }
        if *n == 0 {
            axis.remove(&at);
        }
    }
}
