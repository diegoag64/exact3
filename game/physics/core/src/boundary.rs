//! Boundary operations shared by the planar and spatial commits.
use crate::{capacity, EntityKey, Limits, ManifoldKey, Pair, RebuildState, StepError};
use exact_game_core::{Resource, Revision, World};

#[inline]
pub fn key(pair: Pair, low_subshape: u32, high_subshape: u32) -> ManifoldKey {
    let Pair { low, high } = pair;
    ManifoldKey {
        low,
        high,
        low_subshape,
        high_subshape,
    }
}
#[inline]
pub fn pair(k: ManifoldKey) -> Pair {
    Pair {
        low: k.low,
        high: k.high,
    }
}
#[inline]
pub fn publish<R: Resource + PartialEq>(w: &mut World, r: R) {
    if *w.resource::<R>() != r {
        w.insert_resource(r);
    }
}

#[inline]
pub fn touching(p: Pair) -> ManifoldKey {
    key(p, u32::MAX, 0)
}

pub fn check_saved_pair(k: ManifoldKey, limits: Limits) -> Result<(), StepError> {
    if k.low >= k.high {
        return Err(StepError::Invalid("saved pair endpoints"));
    }
    capacity(
        "max_entity_slots",
        u64::from(k.low.index.max(k.high.index)) + 1,
        limits.max_entity_slots,
    )
}

/// The map roots represented by a derived incidence index.
#[derive(Clone)]
pub struct SavedPairs<M: exact_game_core::Data + Copy + 'static> {
    touching: exact_game_core::PagedMap<Pair, ()>,
    metas: exact_game_core::PagedMap<ManifoldKey, M>,
    baseline: exact_game_core::PagedMap<Pair, ()>,
}

impl<M: exact_game_core::Data + Copy + 'static> SavedPairs<M> {
    pub fn capture(w: &World, metas: &exact_game_core::PagedMap<ManifoldKey, M>) -> Self {
        Self {
            touching: w.resource::<crate::TouchingSet>().0.clone(),
            metas: metas.clone(),
            baseline: w.resource::<crate::BaselineTouchingSet>().0.clone(),
        }
    }

    pub fn refresh(
        &self,
        before: Option<&Self>,
        limits: Limits,
        reduced_limit: bool,
        mut incidence: impl FnMut(ManifoldKey, bool),
    ) -> Result<(), StepError> {
        use exact_game_core::{Data, PagedMap};

        fn collect<K: Data + Copy + Ord + 'static, V: Data + Copy + 'static>(
            now: &PagedMap<K, V>,
            before: Option<&PagedMap<K, V>>,
            key: impl Fn(K) -> ManifoldKey,
            limits: Limits,
            reduced_limit: bool,
            mut include: impl FnMut(ManifoldKey, bool),
        ) -> Result<(), StepError> {
            if let Some(before) = before {
                if reduced_limit {
                    for (k, _) in now.iter() {
                        check_saved_pair(key(*k), limits)?;
                    }
                }
                let mut result = Ok(());
                now.changes(before, |k| {
                    let live = now.get(&k).is_some();
                    let k = key(k);
                    if live && result.is_ok() {
                        result = check_saved_pair(k, limits);
                    }
                    include(k, live);
                });
                result
            } else {
                for (k, _) in now.iter() {
                    let k = key(*k);
                    check_saved_pair(k, limits)?;
                    include(k, true);
                }
                Ok(())
            }
        }

        let mut edits = Vec::new();
        let mut record = |k, live| edits.push((k, live));
        collect(
            &self.touching,
            before.map(|p| &p.touching),
            touching,
            limits,
            reduced_limit,
            &mut record,
        )?;
        collect(
            &self.metas,
            before.map(|p| &p.metas),
            |k| k,
            limits,
            reduced_limit,
            &mut record,
        )?;
        collect(
            &self.baseline,
            before.map(|p| &p.baseline),
            touching,
            limits,
            reduced_limit,
            |_, _| {},
        )?;
        for (key, live) in edits {
            incidence(key, live);
        }
        Ok(())
    }
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
#[cfg_attr(not(target_arch = "wasm32"), inline)]
pub fn sort_unique<T: Ord>(items: &mut Vec<T>) {
    if !items.is_sorted() {
        sort(items);
    }
    items.dedup();
}

/// Sorts in place by `less`, a strict weak order: a heapsort, which needs no
/// storage and links a few hundred bytes a use where the standard slice
/// sorts link tens of kilobytes. Equal elements take an order of their own;
/// every order the tiers sort by is total on the values sorted (a key unique
/// to each element, or the whole value), so the result is the one any correct
/// sort gives, and the canonical orders are unchanged.
pub fn sort_by<T>(v: &mut [T], mut less: impl FnMut(&T, &T) -> bool) {
    fn sift<T>(v: &mut [T], mut root: usize, end: usize, less: &mut impl FnMut(&T, &T) -> bool) {
        loop {
            let mut child = 2 * root + 1;
            if child >= end {
                return;
            }
            if child + 1 < end && less(&v[child], &v[child + 1]) {
                child += 1;
            }
            if !less(&v[root], &v[child]) {
                return;
            }
            v.swap(root, child);
            root = child;
        }
    }
    let n = v.len();
    for root in (0..n / 2).rev() {
        sift(v, root, n, &mut less);
    }
    for end in (1..n).rev() {
        v.swap(0, end);
        sift(v, 0, end, &mut less);
    }
}

/// [`sort_by`] in ascending order of the whole value.
pub fn sort<T: Ord>(v: &mut [T]) {
    sort_by(v, |a, b| a < b);
}

/// [`sort_by`] in ascending order of a key.
pub fn sort_by_key<T, K: Ord>(v: &mut [T], mut key: impl FnMut(&T) -> K) {
    sort_by(v, |a, b| key(a) < key(b));
}

/// Select cold keys without mixing their quota with ordinary candidate work.
/// A quota unit advances one subshape or skips a low key with no later neighbor.
pub fn cold_keys(
    state: RebuildState,
    quota: u32,
    mut find_low: impl FnMut(EntityKey) -> Option<EntityKey>,
    mut candidate: impl FnMut(Pair) -> Option<(Pair, [usize; 2], Option<u32>)>,
    out: &mut Vec<ManifoldKey>,
) -> Option<ManifoldKey> {
    out.clear();
    if state.pending == 0 {
        return None;
    }
    let mut cursor = state.cursor;
    for _ in 0..quota {
        let low = find_low(cursor.low)?;
        let high = if low == cursor.low {
            cursor.high
        } else {
            EntityKey::default()
        };
        let Some((pair, [rows, columns], following)) = candidate(Pair { low, high }) else {
            cursor = cold_low_after(low)?;
            continue;
        };
        let (i, j) = if low == cursor.low && pair.high == high {
            (cursor.low_subshape as usize, cursor.high_subshape as usize)
        } else {
            (0, 0)
        };
        let next = if let Some(index) = following {
            Some(key(
                Pair {
                    low,
                    high: EntityKey {
                        index,
                        generation: 0,
                    },
                },
                0,
                0,
            ))
        } else {
            cold_low_after(low)
        };
        if i >= rows || columns == 0 {
            cursor = next?;
            continue;
        }
        let (i, j) = if j >= columns { (i + 1, 0) } else { (i, j) };
        if i >= rows {
            cursor = next?;
            continue;
        }
        let k = key(pair, i as u32, j as u32);
        out.push(k);
        cursor = if j + 1 < columns {
            key(pair, k.low_subshape, k.high_subshape + 1)
        } else if i + 1 < rows {
            key(pair, k.low_subshape + 1, 0)
        } else {
            next?
        };
    }
    find_low(cursor.low).map(|_| cursor)
}

fn cold_low_after(low: EntityKey) -> Option<ManifoldKey> {
    let index = low.index.checked_add(1)?;
    Some(ManifoldKey {
        low: EntityKey {
            index,
            generation: 0,
        },
        ..Default::default()
    })
}

/// A retained list for the cursor's current low collider: the colliders above
/// it, at most the rebuild's upper key, that its canonical bound admits,
/// sorted. The saved high key seeks into it after a partial batch. A bounds
/// edit, a removed proxy or a reload discards it.
#[derive(Default)]
pub struct ColdNeighbors {
    source: Option<EntityKey>,
    ids: Vec<u32>,
}

impl ColdNeighbors {
    pub fn reset(&mut self) {
        self.source = None;
    }

    /// Lists the low collider's candidates when the low changes: the ids
    /// `list` gives above the low and at most `end` that `keep` admits. Returns
    /// how many ids it enumerated (none when the list was kept) and the first
    /// listed id at or after the saved high key, with its successor.
    pub fn seek(
        &mut self,
        pair: Pair,
        end: u32,
        list: impl FnOnce(&mut Vec<u32>),
        keep: impl Fn(u32) -> bool,
    ) -> (usize, Option<(u32, Option<u32>)>) {
        let mut listed = 0;
        if self.source != Some(pair.low) {
            self.ids.clear();
            list(&mut self.ids);
            listed = self.ids.len();
            self.ids
                .retain(|&i| i > pair.low.index && i <= end && keep(i));
            sort(&mut self.ids);
            self.ids.dedup();
            self.source = Some(pair.low);
        }
        let at = self.ids.partition_point(|&i| i < pair.high.index);
        let found = self
            .ids
            .get(at)
            .map(|&i| (i, self.ids.get(at + 1).copied()));
        (listed, found)
    }
}

/// A joint row's endpoints.
pub trait JointRow: exact_game_core::Stored + Copy {
    fn ends(&self) -> [EntityKey; 2];
}
impl JointRow for crate::Joint2D {
    fn ends(&self) -> [EntityKey; 2] {
        self.endpoints
    }
}
impl JointRow for crate::Joint3D {
    fn ends(&self) -> [EntityKey; 2] {
        self.endpoints
    }
}

/// How a refresh read the joints: not at all, every row (a rebuild or a
/// reduced limit), or each joint marked since the last revision with its row
/// now, none where it was removed, sorted by index.
pub enum JointRead<J> {
    Unread,
    All(Vec<(exact_game_core::Entity, J)>),
    Marked(Vec<(u32, Option<(exact_game_core::Entity, J)>)>),
}

impl<J: JointRow> JointRead<J> {
    /// Every joint row, in entity order.
    pub fn all(w: &World) -> Self {
        let mut now = Vec::new();
        w.query::<&J>().for_each_entity(|e, j| now.push((e, *j)));
        sort_by_key(&mut now, |(e, _)| e.index);
        Self::All(now)
    }

    /// The joints marked since `since`, each with its row now.
    pub fn marked(w: &World, marks: &exact_game_core::engine::Marks<'_>, since: Revision) -> Self {
        let mut ids: Vec<u32> = marks.marked::<J>(since).collect();
        sort_unique(&mut ids);
        let row = |id| {
            let e = marks.entity(id)?;
            w.get::<J>(e).map(|j| (e, *j))
        };
        Self::Marked(ids.into_iter().map(|id| (id, row(id))).collect())
    }

    /// Brings `list`, sorted by entity index, to what this read found, calling
    /// `edit` with each joint removed (`false`) and each added (`true`).
    pub fn apply(
        &self,
        list: &mut Vec<(exact_game_core::Entity, J)>,
        mut edit: impl FnMut(exact_game_core::Entity, J, bool) -> Result<(), StepError>,
    ) -> Result<(), StepError> {
        match self {
            Self::Unread => {}
            Self::All(now) => {
                for &(e, j) in list.iter() {
                    edit(e, j, false)?;
                }
                for &(e, j) in now {
                    edit(e, j, true)?;
                }
                list.clone_from(now);
            }
            Self::Marked(changes) => {
                for &(id, row) in changes {
                    let at = list.binary_search_by_key(&id, |(e, _)| e.index);
                    if let Ok(at) = at {
                        let (e, j) = list.remove(at);
                        edit(e, j, false)?;
                    }
                    if let Some((e, j)) = row {
                        let at = list.partition_point(|(old, _)| old.index < id);
                        list.insert(at, (e, j));
                        edit(e, j, true)?;
                    }
                }
            }
        }
        Ok(())
    }
}
