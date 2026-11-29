//! A revision built from a delta that creates, removes or moves nodes (LLP 1190 C9.2): the
//! records of the created subtrees, each changed parent with its child list, the rows the
//! delta updates and the navigation entries, against the last projection and without
//! walking it. The projection's items stay in preorder: each changed parent's run of
//! changed children is one splice of the items, and the rows after it move by its length.
use super::*;
use exact_core::scene_delta::PendingChange;
use exact_core::scene_names::{StagedNumbers, StagedOrigins};
use exact_scene::{Entry, Removal, Rows, Sides, Table};
use std::collections::BTreeSet;

/// Where an item of a splice's new run comes from.
enum Part {
    /// Held items, a moved child's whole subtree.
    Held(std::ops::Range<usize>),
    /// The created item at this index.
    Fresh(usize),
}

/// One parent's run of changed children: the held items it replaces and its new parts.
struct Splice {
    at: usize,
    end: usize,
    parts: Vec<Part>,
    /// Each held part's range and its offset in the new run, by range.
    held: Vec<(usize, usize, usize)>,
}

/// One changed parent: its place, its new child order, and its run of changed children.
struct Run {
    x: SlotId,
    ix: usize,
    ids: Vec<SlotId>,
    splice: Option<(usize, usize, Vec<Slot>)>,
}

/// A part of a run before its created children are projected.
enum Slot {
    Held(std::ops::Range<usize>),
    Created(SlotId),
    Fresh(std::ops::Range<usize>),
}

/// A created node: its row and published frame, its item and its side rows.
struct Fresh {
    row: TextNode,
    frame: [f32; 4],
    item: Item,
    sides: Sides,
}

/// A structural revision's rows, held beside the last projection until it is published.
pub(crate) struct Built {
    numbers: StagedNumbers,
    origins: StagedOrigins,
    splices: Vec<Splice>,
    fresh: Vec<Fresh>,
    /// Each rebuilt held node: its place, number, record, new child list and side rows.
    rebuilt: Vec<(usize, u32, Node, Option<Vec<u32>>, Sides)>,
    /// Each removed node's place, number and record key.
    removed: Vec<(usize, u32, u64)>,
    entries: Rows<Entry>,
    /// Each node that becomes, stays or stops being a keyed node below an outlet.
    keyed: std::collections::BTreeMap<u32, Option<(u64, u32)>>,
    /// Each created or removed node with a back action.
    backs: Vec<(u32, bool)>,
    /// The held records the revision carries, each with its place.
    items: Vec<(usize, Item)>,
    rows: Sides,
    removals: Vec<Removal>,
}

use exact_core::scene_delta::TextNode;
use exact_scene::Node;

impl Splice {
    fn new(at: usize, end: usize, parts: Vec<Part>) -> Self {
        let mut held = Vec::new();
        let mut offset = 0;
        for p in &parts {
            match p {
                Part::Held(r) => {
                    held.push((r.start, r.end, offset));
                    offset += r.len();
                }
                Part::Fresh(_) => offset += 1,
            }
        }
        held.sort_unstable();
        Self {
            at,
            end,
            parts,
            held,
        }
    }
    /// How many held items the new run keeps.
    fn held(&self) -> usize {
        self.held.iter().map(|(a, b, _)| b - a).sum()
    }
    /// The offset in the new run of the held item at `i`, if the run keeps it.
    fn kept(&self, i: usize) -> Option<usize> {
        let at = self.held.partition_point(|&(start, ..)| start <= i);
        let &(start, end, offset) = self.held.get(at.checked_sub(1)?)?;
        (i < end).then_some(offset + i - start)
    }
    /// Whether the held item at `i` is replaced and not kept.
    fn drops(&self, i: usize) -> bool {
        (self.at..self.end).contains(&i) && self.kept(i).is_none()
    }
    /// The new run's length.
    fn len(&self) -> usize {
        self.held()
            + self
                .parts
                .iter()
                .filter(|p| matches!(p, Part::Fresh(_)))
                .count()
    }
}

impl Built {
    /// A held item's place in the new preorder: outside every splice it keeps its own; a
    /// splice's run sits before the held item at its start.
    fn place(&self, i: usize) -> (usize, usize) {
        let at = self.splices.partition_point(|s| s.at <= i);
        let s = at.checked_sub(1).map(|at| &self.splices[at]);
        let Some(s) = s.filter(|s| i < s.end) else {
            return (2 * i + 1, 0);
        };
        let offset = s
            .kept(i)
            .expect("a held item a splice keeps is in one of its parts");
        (2 * s.at, offset)
    }
    /// Each created item's place in the new preorder.
    fn fresh_places(&self) -> Vec<((usize, usize), usize)> {
        let mut places = Vec::new();
        for s in &self.splices {
            let mut offset = 0;
            for p in &s.parts {
                match p {
                    Part::Fresh(f) => {
                        places.push(((2 * s.at, offset), *f));
                        offset += 1;
                    }
                    Part::Held(r) => offset += r.len(),
                }
            }
        }
        places
    }
    /// The revision's change: the records in the new preorder, the side rows, and the
    /// removals, nodes in held preorder first, then by table and key, as the comparison of
    /// whole projections orders them.
    pub(crate) fn change(&mut self) -> publisher::Change<'_> {
        let mut keys: Vec<((usize, usize), Option<usize>, usize)> = (self.fresh_places())
            .into_iter()
            .map(|(place, f)| (place, None, f))
            .collect();
        for (j, (i, _)) in self.items.iter().enumerate() {
            keys.push((self.place(*i), Some(j), 0));
        }
        keys.sort_unstable_by_key(|k| k.0);
        let mut rows = std::mem::take(&mut self.rows);
        for f in &self.fresh {
            exact_scene::each_side(&mut Merge(&mut rows, f.sides.clone()));
        }
        let items = (keys.iter())
            .map(|&(_, held, f)| match held {
                Some(j) => &self.items[j].1,
                None => &self.fresh[f].item,
            })
            .collect();

        let mut order = Order(Vec::new());
        exact_scene::each_side(&mut order);
        let rank = |table: u32| order.0.iter().position(|&t| t == table);
        let mut sides = std::mem::take(&mut self.removals);
        sides.sort_by_key(|r| (rank(r.table), r.key));
        let node = Table::Node as u32;
        let held: Vec<Removal> = (self.removed.iter())
            .map(|&(_, _, key)| Removal::new(key, node))
            .collect();
        publisher::Change {
            items,
            rows,
            removals: held.into_iter().chain(sides).collect(),
        }
    }

    /// Install the revision's rows in the last projection once it is published: the host
    /// numbers, the origins, the rebuilt and removed rows, each splice, and the place of
    /// every row a splice moved.
    pub(crate) fn install(
        self,
        core: &exact_core::CoreSession,
        numbers: &mut NodeNumbers,
        last: &mut Projection,
    ) -> Result<(), String> {
        numbers.install(self.numbers).map_err(fault)?;
        last.rows.install(self.origins);
        let tables = &mut last.tables;
        for (i, node, record, children, fresh) in self.rebuilt {
            tables.items[i].node = record;
            if let Some(children) = children {
                tables.items[i].children = children;
            }
            remove_rows(&mut tables.sides, node);
            exact_scene::each_side(&mut Merge(&mut tables.sides, fresh));
        }
        for &(i, node, _) in &self.removed {
            remove_rows(&mut tables.sides, node);
            let id = numbers.id(node).ok_or("a removed number names no node")?;
            debug_assert_eq!(last.rows.index(id), Some(i));
            last.rows.remove(id);
        }
        tables.sides.entries = self.entries;
        for (node, keyed) in self.keyed {
            last.keyed.put(node, keyed);
        }
        for (node, back) in self.backs {
            match back {
                true => last.keyed.backs.insert(node),
                false => last.keyed.backs.remove(&node),
            };
        }
        let mut fresh: Vec<Option<Fresh>> = self.fresh.into_iter().map(Some).collect();
        let mut placed = std::collections::BTreeMap::new();
        // Each splice's held range and the length of its new run, in order.
        let mut runs = Vec::with_capacity(self.splices.len());
        for s in self.splices.iter().rev() {
            let mut run = Vec::with_capacity(s.len());
            for p in &s.parts {
                match p {
                    Part::Held(r) => {
                        run.extend(r.clone().map(|j| std::mem::take(&mut tables.items[j])))
                    }
                    Part::Fresh(f) => {
                        let f = fresh[*f].take().expect("each created item is placed once");
                        exact_scene::each_side(&mut Merge(&mut tables.sides, f.sides));
                        placed.insert(f.row.id, (f.row, f.frame));
                        run.push(f.item);
                    }
                }
            }
            runs.push((s.at, s.end, run.len()));
            tables.items.splice(s.at..s.end, run);
        }
        runs.reverse();
        // The places to visit: each run, and the held rows after a run while the runs
        // before them change the length; rows between runs that keep it are not read.
        let mut visits = Vec::with_capacity(2 * runs.len());
        let mut shift = 0isize;
        for (k, &(at, end, len)) in runs.iter().enumerate() {
            let start = at.wrapping_add_signed(shift);
            visits.push(start..start + len);
            shift += len as isize - (end - at) as isize;
            let next = runs
                .get(k + 1)
                .map_or(tables.items.len(), |r| r.0.wrapping_add_signed(shift));
            if shift != 0 {
                visits.push(end.wrapping_add_signed(shift)..next);
            }
        }
        let (mut shifted, mut visited) = (0, 0);
        for i in visits.into_iter().flatten() {
            visited += 1;
            let n = tables.items[i].node.node;
            let id = numbers.id(n).ok_or("a published number names no node")?;
            if let Some((row, frame)) = placed.remove(&id) {
                last.rows.insert(&row, i, frame);
            } else if last.rows.index(id).is_some_and(|at| at != i) {
                last.rows.place(id, i).map_err(fault)?;
                shifted += 1;
            }
        }
        if !placed.is_empty() {
            return Err("a created node was not placed among the items".into());
        }
        core.table_work().count(|c| {
            c.positions_shifted += shifted;
            c.positions_visited += visited;
        });
        Ok(())
    }
}

impl<'p> Sites<'p> {
    /// The revision `change` makes against `last`, or `None` for a change only a walk can
    /// publish, which the take then builds from the whole projection and counts: a node
    /// moved to another parent; a changed parent inside another parent's run (moved or
    /// removed with it); two runs at one place or overlapping; a created subtree holding a
    /// node the delta did not create; a back action added to or removed from a node that
    /// stays. New host numbers are staged in the order the walk issues them.
    pub(crate) fn structure(
        &self,
        core: &exact_core::CoreSession,
        numbers: &NodeNumbers,
        last: &Projection,
        change: PendingChange,
        entries: &Rows<Entry>,
    ) -> Result<Option<Built>, String> {
        let reader = core.reader();
        let held = &last.tables.items;
        let created: BTreeSet<SlotId> = change.created.iter().copied().collect();
        let removed: BTreeSet<SlotId> = change.removed.iter().copied().collect();
        let at = |id: SlotId| {
            last.rows
                .index(id)
                .ok_or("a changed node was never published")
        };
        let id_of = |n: u32| numbers.id(n).ok_or("a published number names no node");
        // The end of a held subtree: one past its last descendant.
        let end = |n: u32| -> Result<usize, String> {
            let mut i = at(id_of(n)?)?;
            while let Some(&c) = held[i].children.last() {
                i = at(id_of(c)?)?;
            }
            Ok(i + 1)
        };
        let mut staged = StagedNumbers::default();
        let mut built = Built {
            numbers: StagedNumbers::default(),
            origins: StagedOrigins::default(),
            splices: Vec::new(),
            fresh: Vec::new(),
            rebuilt: Vec::new(),
            removed: Vec::new(),
            entries: entries.clone(),
            keyed: Default::default(),
            backs: Vec::new(),
            items: Vec::new(),
            rows: Sides::default(),
            removals: Vec::new(),
        };
        // Each changed parent's run, found with provisional numbers: a number staged for a
        // created node never equals a held one, and the held ones are the numbers' values.
        let mut provisional = StagedNumbers::default();
        let mut runs: Vec<Run> = Vec::new();
        for &x in &change.parents {
            let ix = at(x)?;
            let order = reader.child_order(x);
            let ids: Vec<SlotId> = (0..order.len()).filter_map(|i| order.get(i)).collect();
            let new = (ids.iter())
                .map(|&c| numbers.stage(&mut provisional, c))
                .collect::<Result<Vec<u32>, _>>()
                .map_err(fault)?;
            let old = &held[ix].children;
            let k = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
            let rest = old.len().min(new.len()) - k;
            let m = (old.iter().rev().zip(new.iter().rev()))
                .take(rest)
                .take_while(|(a, b)| a == b)
                .count();
            let (gone, came) = (&old[k..old.len() - m], ids[k..ids.len() - m].to_vec());
            let came_numbers = &new[k..new.len() - m];
            let mut run = Run {
                x,
                ix,
                ids,
                splice: None,
            };
            if gone.is_empty() && came.is_empty() {
                runs.push(run);
                continue;
            }
            let kept: BTreeSet<u32> = gone.iter().copied().collect();
            let (at_, end_) = match (gone.first(), gone.last()) {
                (Some(&first), Some(&last_)) => (at(id_of(first)?)?, end(last_)?),
                _ if k == 0 => (ix + 1, ix + 1),
                _ => {
                    let e = end(old[k - 1])?;
                    (e, e)
                }
            };
            let mut parts = Vec::new();
            for (&c, &n) in came.iter().zip(came_numbers) {
                if created.contains(&c) {
                    parts.push(Slot::Created(c));
                } else if kept.contains(&n) {
                    parts.push(Slot::Held(at(c)?..end(n)?));
                } else {
                    return Ok(None);
                }
            }
            let moved: BTreeSet<u32> = came_numbers.iter().copied().collect();
            for &g in gone {
                if !moved.contains(&g) && !removed.contains(&id_of(g)?) {
                    return Ok(None);
                }
            }
            run.splice = Some((at_, end_, parts));
            runs.push(run);
        }
        let mut spans: Vec<(usize, usize)> = (runs.iter())
            .filter_map(|r| r.splice.as_ref().map(|&(a, e, _)| (a, e)))
            .collect();
        spans.sort_unstable();
        // Two runs at one place would have no order between them: only a walk orders them.
        if (spans.windows(2)).any(|w| w[0].1 > w[1].0 || w[0].0 == w[1].0) {
            return Ok(None);
        }
        // A changed parent inside another parent's run is moved or removed with it, and its
        // own run's place is in the moved items: only a walk places it.
        for r in &runs {
            let i = spans.partition_point(|&(a, _)| a <= r.ix);
            if i > 0 && r.ix < spans[i - 1].1 {
                return Ok(None);
            }
        }
        // Stage the numbers as the walk issues them, a node's children when it is visited in
        // the new preorder: no changed parent is in a run, so a parent's place is its held
        // index, and a created child's is its run's, after every held item before the run.
        let mut events: Vec<((usize, usize), usize, Option<usize>)> = Vec::new();
        for (r, run) in runs.iter().enumerate() {
            events.push(((2 * run.ix + 1, 0), r, None));
            if let Some((at_, _, parts)) = &run.splice {
                for (j, p) in parts.iter().enumerate() {
                    if matches!(p, Slot::Created(_)) {
                        events.push(((2 * at_, j + 1), r, Some(j)));
                    }
                }
            }
        }
        events.sort_unstable();
        let mut parents = std::collections::BTreeMap::new();
        for (_, r, part) in events {
            let run = &mut runs[r];
            let Some(j) = part else {
                let new = (run.ids.iter())
                    .map(|&c| numbers.stage(&mut staged, c))
                    .collect::<Result<Vec<u32>, _>>()
                    .map_err(fault)?;
                parents.insert(run.x, new);
                continue;
            };
            let parts = &mut run.splice.as_mut().expect("a run's created child").2;
            let Slot::Created(c) = parts[j] else {
                unreachable!("an event names a created child")
            };
            let n = numbers.stage(&mut staged, c).map_err(fault)?;
            match self.created(core, numbers, &mut staged, &created, c, n, &mut built)? {
                Some(f) => parts[j] = Slot::Fresh(f),
                None => return Ok(None),
            }
        }
        for run in runs {
            let Some((at_, end_, slots)) = run.splice else {
                continue;
            };
            let mut parts = Vec::new();
            for slot in slots {
                match slot {
                    Slot::Held(r) => parts.push(Part::Held(r)),
                    Slot::Fresh(f) => parts.extend(f.map(Part::Fresh)),
                    Slot::Created(_) => unreachable!("each created child is projected"),
                }
            }
            built.splices.push(Splice::new(at_, end_, parts));
        }
        built.splices.sort_by_key(|s| s.at);
        // Every held item a splice drops is a removed node, and every removed node is one.
        let dropped: usize = (built.splices.iter())
            .map(|s| s.end - s.at - s.held())
            .sum();
        for &r in &removed {
            let i = at(r)?;
            if !built.splices.iter().any(|s| s.drops(i)) {
                return Ok(None);
            }
            let node = held[i].node.node;
            built.removed.push((i, node, held[i].node.key()));
            if last.keyed.nodes.contains_key(&node) {
                built.keyed.insert(node, None);
            }
            if last.keyed.backs.contains(&node) {
                built.backs.push((node, false));
            }
        }
        if dropped != removed.len() {
            return Ok(None);
        }
        built.removed.sort_unstable();
        // The rows the delta updates and the rows whose published frame they move.
        let frame = |row: &TextNode| core.host_frame(row);
        let fresh = |id: SlotId| created.contains(&id);
        let (changes, origins) = (last.rows)
            .staged(&reader, change.updated, frame, fresh)
            .map_err(fault)?;
        built.origins = origins;
        let mut rows: std::collections::BTreeMap<SlotId, (usize, TextNode)> = (changes.into_iter())
            .map(|(i, row)| (row.id, (i, row)))
            .collect();
        for (&x, _) in &parents {
            if !rows.contains_key(&x) {
                let row = reader.get(x).ok_or("a changed parent is not mounted")?;
                rows.insert(x, (at(x)?, row));
            }
        }
        for (id, (i, row)) in rows {
            let node = numbers.stage(&mut staged, id).map_err(fault)?;
            // A back action added to or removed from a node that stays moves the outlet of
            // every keyed node below it: only a walk finds them.
            let back = row
                .properties
                .string(StringProperty::NavigationBack)
                .is_some();
            if back != last.keyed.backs.contains(&node) {
                return Ok(None);
            }
            let key = key_of(&row)?;
            if key.is_some() || last.keyed.nodes.contains_key(&node) {
                let outlet = match last.keyed.nodes.get(&node) {
                    Some(&(_, outlet)) => Some(outlet),
                    None => outlet(&reader, numbers, &mut staged, &row)?,
                };
                built.keyed.insert(node, key.zip(outlet));
            }
            let children = parents.remove(&id);
            self.rebuild(core, last, i, node, row, children, &mut built)?;
        }
        for f in 0..built.fresh.len() {
            let (row, node) = (&built.fresh[f].row, built.fresh[f].item.node.node);
            if row
                .properties
                .string(StringProperty::NavigationBack)
                .is_some()
            {
                built.backs.push((node, true));
            }
            if let Some(key) = key_of(row)? {
                let outlet = outlet(&reader, numbers, &mut staged, row)?;
                if let Some(outlet) = outlet {
                    built.keyed.insert(node, Some((key, outlet)));
                }
            }
        }
        built.numbers = staged;
        self.entries(core, last, numbers, &mut built)?;
        Ok(Some(built))
    }

    /// The created subtree under `id`, numbered `n`, in preorder: the indices of its items
    /// in `built.fresh`, or `None` where it holds a node the delta did not create.
    #[allow(clippy::too_many_arguments)]
    fn created(
        &self,
        core: &exact_core::CoreSession,
        numbers: &NodeNumbers,
        staged: &mut StagedNumbers,
        created: &BTreeSet<SlotId>,
        id: SlotId,
        n: u32,
        built: &mut Built,
    ) -> Result<Option<std::ops::Range<usize>>, String> {
        let reader = core.reader();
        let start = built.fresh.len();
        let mut pending = vec![(id, n)];
        while let Some((id, node)) = pending.pop() {
            if !created.contains(&id) {
                return Ok(None);
            }
            let row = reader.get(id).ok_or("a created node is not mounted")?;
            let order = reader.child_order(id);
            let ids: Vec<SlotId> = (0..order.len()).filter_map(|i| order.get(i)).collect();
            let children = (ids.iter())
                .map(|&c| numbers.stage(staged, c))
                .collect::<Result<Vec<u32>, _>>()
                .map_err(fault)?;
            pending.extend(ids.into_iter().zip(children.iter().copied()).rev());
            let generation = (id.generation.checked_add(1)).ok_or("generation overflow")?;
            let host = HostRow {
                node,
                generation,
                children,
                row: row.clone(),
                outlet: None,
                key: None,
            };
            let mut sides = Sides::default();
            let item = self.row(core, host, &mut sides)?;
            core.table_work().count(|c| c.sites_projected += 1);
            let frame = core.host_frame(&row);
            built.fresh.push(Fresh {
                row,
                frame,
                item,
                sides,
            });
        }
        Ok(Some(start..built.fresh.len()))
    }

    /// One held node's record rebuilt, with its new child list where its children changed:
    /// published when it differs, with its children, and each side row that differs.
    #[allow(clippy::too_many_arguments)]
    fn rebuild(
        &self,
        core: &exact_core::CoreSession,
        last: &Projection,
        i: usize,
        node: u32,
        row: TextNode,
        children: Option<Vec<u32>>,
        built: &mut Built,
    ) -> Result<(), String> {
        let held = &last.tables.items[i];
        // The record reads only whether the node has children.
        let stand_in = || held.children.first().map_or(Vec::new(), |&c| vec![c]);
        let read = children.clone().unwrap_or_else(stand_in);
        let host = HostRow::update(node, row, read).map_err(fault)?;
        let mut fresh = Sides::default();
        let record = self.row(core, host, &mut fresh)?.node;
        core.table_work().count(|c| {
            c.sites_projected += 1;
            c.entries_compared += 1;
        });
        let moved = children.as_ref().is_some_and(|c| *c != held.children);
        if record != held.node || moved {
            let listed = children.clone().unwrap_or_else(|| held.children.clone());
            core.table_work()
                .count(|c| c.bytes_copied += 4 * listed.len() as u64);
            built.items.push((
                i,
                Item {
                    node: record,
                    children: listed,
                },
            ));
        }
        let mut diff = Changed {
            key: u64::from(node),
            held: &last.tables.sides,
            now: &fresh,
            rows: &mut built.rows,
            removals: &mut built.removals,
            compared: 0,
        };
        exact_scene::each_side(&mut diff);
        let compared = diff.compared;
        core.table_work().count(|c| c.entries_compared += compared);
        built.rebuilt.push((i, node, record, children, fresh));
        Ok(())
    }

    /// The navigation entries, each visit's naming the first keyed node in the new preorder
    /// whose key is the visit's, against the held ones.
    fn entries(
        &self,
        core: &exact_core::CoreSession,
        last: &Projection,
        numbers: &NodeNumbers,
        built: &mut Built,
    ) -> Result<(), String> {
        let fresh: std::collections::BTreeMap<u32, (usize, usize)> = (built.fresh_places())
            .into_iter()
            .map(|(place, f)| (built.fresh[f].item.node.node, place))
            .collect();
        let place = |node: u32| -> Result<(usize, usize), String> {
            if let Some(&p) = fresh.get(&node) {
                return Ok(p);
            }
            let id = numbers.id(node).ok_or("a keyed number names no node")?;
            let i = last
                .rows
                .index(id)
                .ok_or("a keyed node was never published")?;
            Ok(built.place(i))
        };
        // The changed keyed nodes by key, once: each visit reads only its own.
        let mut changed_by_key = std::collections::BTreeMap::<u64, Vec<(u32, u32)>>::new();
        for (&n, k) in &built.keyed {
            if let Some((key, outlet)) = *k {
                changed_by_key.entry(key).or_default().push((n, outlet));
            }
        }
        let mut inspected = 0;
        let mut filled = Vec::new();
        for (&visit, (row, _)) in &built.entries {
            let held = last.keyed.by_key.get(&visit).into_iter().flatten();
            let staying = held.filter(|n| !built.keyed.contains_key(n));
            let changed = changed_by_key.get(&visit).into_iter().flatten().copied();
            let mut first: Option<((usize, usize), u32, u32)> = None;
            for (node, outlet) in staying.map(|&n| (n, last.keyed.nodes[&n].1)).chain(changed) {
                inspected += 1;
                let p = place(node)?;
                if first.is_none_or(|(q, ..)| p < q) {
                    first = Some((p, node, outlet));
                }
            }
            let (node, outlet) = first.map_or((0, 0), |(_, n, o)| (n, o));
            if (row.node, row.outlet) != (node, outlet) {
                filled.push((visit, node, outlet));
            }
        }
        for (visit, node, outlet) in filled {
            let row = &mut built.entries.get_mut(&visit).expect("a filled entry").0;
            (row.node, row.outlet) = (node, outlet);
        }
        let held = &last.tables.sides.entries;
        let mut compared = 0;
        for (key, row) in &built.entries {
            compared += 1;
            if held.get(key) != Some(row) {
                built.rows.entries.insert(*key, row.clone());
            }
        }
        for key in held.keys().filter(|k| !built.entries.contains_key(k)) {
            compared += 1;
            let table = <Entry as exact_scene::Side>::TABLE as u32;
            built.removals.push(Removal::new(*key, table));
        }
        core.table_work().count(|c| {
            c.entries_compared += compared;
            c.keys_compared += inspected;
        });
        Ok(())
    }
}

/// A row's navigation key, as the walk reads it.
fn key_of(row: &TextNode) -> Result<Option<u64>, String> {
    let key = row.properties.owned(StringProperty::NavigationKey);
    Ok(key.map_err(fault)?.and_then(|s| s.parse().ok()))
}

/// The number of the nearest strict ancestor of `row` with a back action.
fn outlet(
    reader: &exact_core::scene_delta::ReaderProjection,
    numbers: &NodeNumbers,
    staged: &mut StagedNumbers,
    row: &TextNode,
) -> Result<Option<u32>, String> {
    let mut parent = row.layout.and_then(|l| l.parent);
    while let Some(id) = parent {
        let above = reader.get(id).ok_or("an ancestor is not mounted")?;
        if above
            .properties
            .string(StringProperty::NavigationBack)
            .is_some()
        {
            return numbers.stage(staged, id).map(Some).map_err(fault);
        }
        parent = above.layout.and_then(|l| l.parent);
    }
    Ok(None)
}
