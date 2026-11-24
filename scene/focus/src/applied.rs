//! Apply the selected extension and the base revision as one publication.

use crate::{
    entries::{Binding, Entries},
    rank::{Path, Ranks, Work},
    wire::{self, node_flags, policy, Fact, HeldGroup},
    Child, Key, Node, Position, Publication, Scope, Snapshot,
};
use exact_scene::{flag, Header, Item, Revision, Table};
use std::collections::{BTreeMap, BTreeSet};

const LOCAL_GATE: u32 =
    flag::DISABLED | flag::FOCUSABLE | node_flags::TAB_STOP | node_flags::HIDDEN;

#[derive(Default)]
pub struct Applied {
    scene: exact_scene::Snapshot,
    roots: Vec<Key>,
    entries: Entries,
    positions: BTreeMap<Key, Position>,
    gaps: BTreeMap<Key, Position>,
    ranks: Ranks,
    groups: BTreeMap<Key, HeldGroup>,
    members: BTreeMap<Key, Key>,
    #[cfg(debug_assertions)]
    rank_work: [usize; 4],
    #[cfg(debug_assertions)]
    publication_work: [usize; 4],
}

#[derive(Default)]
struct Patch {
    gone: BTreeSet<Key>,
    ranks: BTreeMap<Key, i64>,
    groups: BTreeMap<Key, Option<Edit>>,
    positions: BTreeMap<Key, Position>,
    gaps: BTreeMap<Key, Position>,
    gap_work: GapWork,
    entries: BTreeMap<u64, Option<Binding>>,
    local_gates: BTreeSet<Key>,
    branches: BTreeSet<Key>,
}

struct Edit {
    policy: u32,
    preferred: Key,
    start: usize,
    end: usize,
    insert: Vec<Key>,
}

impl Edit {
    fn removes(&self, at: Position) -> bool {
        (self.start..self.end).contains(&(at.slot as usize))
    }
}

impl Applied {
    /// Apply both channels or keep the previous applied revision.
    pub fn apply(&mut self, publication: &Publication) -> Result<(), String> {
        let revision = &publication.scene;
        let whole = revision.header.whole != 0;
        self.check_header(&revision.header)?;
        match (publication.focus_expected, publication.focus.is_empty()) {
            (true, true) => {
                return Err("missing focus extension; republish the whole revision".into())
            }
            (false, false) => {
                return Err("unexpected focus extension; republish the whole revision".into())
            }
            _ => {}
        }
        let mut patch = self.prepare(revision, &publication.focus)?;
        let mut work = Work::default();
        let mut affected: BTreeSet<_> = patch
            .ranks
            .keys()
            .chain(patch.gone.iter())
            .chain(&patch.local_gates)
            .copied()
            .collect();
        if !whole {
            let paths: BTreeSet<_> = patch
                .branches
                .iter()
                .chain(patch.positions.keys())
                .filter_map(|&key| self.path(key, &mut work))
                .collect();
            let mut previous: Option<Path> = None;
            for path in paths {
                if previous.as_ref().is_some_and(|parent| path.is_within(parent)) {
                    continue;
                }
                self.ranks.affected(&path, &mut affected, &mut work);
                previous = Some(path);
            }
        }
        let h = revision.header;
        let focus_only = !whole
            && h.tables == 0
            && revision.children.len() == h.roots as usize
            && revision.size() == size_of::<Header>() + size_of::<u32>() * revision.children.len()
            && revision.children.iter().copied().eq(self.roots.iter().map(|&root| root as u32));
        if focus_only {
            self.scene.header = h;
        } else {
            self.scene.apply(revision)?;
        }
        #[cfg(debug_assertions)]
        {
            let [ancestry, siblings] = patch.gap_work.counts;
            self.publication_work = [0, usize::from(!focus_only), ancestry, siblings];
        }
        if whole {
            self.ranks = Ranks::default();
            self.groups.clear();
            self.members.clear();
            self.positions.clear();
            self.roots.clear();
            self.entries = Entries::default();
        }
        for key in patch.gone {
            self.positions.remove(&key);
            if self.groups.contains_key(&key) {
                patch.groups.insert(key, None);
            }
        }
        self.positions.extend(patch.positions);
        self.gaps = patch.gaps;
        for &root in &revision.children[..revision.header.roots as usize] {
            let key = self.node_key(root).expect("the applied root has a record");
            self.positions.remove(&key);
        }
        let rank_only = focus_only && patch.groups.is_empty();
        self.install_groups(patch.groups);
        self.entries.apply(patch.entries);
        self.roots = revision.children[..revision.header.roots as usize]
            .iter()
            .filter_map(|&root| self.node_key(root))
            .collect();
        work.receipts(
            patch.ranks.len()
                + revision.nodes.len()
                + revision.removals.len()
                + revision.entries.len(),
        );
        let changed: Vec<_> = affected
            .into_iter()
            .filter_map(|key| {
                if rank_only {
                    if let Some(&rank) = patch.ranks.get(&key) {
                        if self.ranks.change_value(key, rank, &mut work) {
                            return None;
                        }
                    }
                }
                let old = self.ranks.remove(key, &mut work);
                let rank = patch.ranks.remove(&key).unwrap_or(old);
                (rank > 0).then_some((key, rank))
            })
            .collect();
        for (key, rank) in changed {
            if let Some(path) = self.path(key, &mut work) {
                let scope = self.rank_scope(key, &mut work);
                self.ranks.insert(key, rank, path, scope, &mut work);
            }
        }
        #[cfg(debug_assertions)]
        {
            self.rank_work = work.counts;
        }
        Ok(())
    }

    fn check_header(&self, header: &Header) -> Result<(), String> {
        let held = self.scene.header;
        let whole = header.whole != 0;
        if header.schema != exact_scene::SCHEMA {
            return Err(format!(
                "scene schema {} is unsupported; rebuild the focus reader",
                header.schema
            ));
        }
        if held.revision != 0
            && (header.session, header.generation) != (held.session, held.generation)
        {
            return Err("another session or generation's revision; restart this consumer".into());
        }
        if (!whole && (held.revision == 0 || header.base != held.revision))
            || header.revision <= held.revision
        {
            return Err(format!(
                "revision {} on base {} does not follow the held {}; republish the whole revision",
                header.revision, header.base, held.revision
            ));
        }
        Ok(())
    }

    fn prepare(&self, revision: &Revision, focus: &[u8]) -> Result<Patch, String> {
        let whole = revision.header.whole != 0;
        let refuse =
            |reason: &str| format!("focus projection {reason}; republish the whole revision");
        let mut patch = Patch::default();
        if !whole {
            patch.gone.extend(
                revision
                    .removals
                    .iter()
                    .filter(|row| row.table == Table::Node as u32)
                    .map(|row| row.key),
            );
        }
        let upserts: BTreeMap<_, _> = revision.nodes.iter().map(|node| (node.node, node)).collect();
        let after = |id: u32| {
            upserts.get(&id).map(|node| node.key()).or_else(|| {
                (!whole)
                    .then(|| self.node_key(id))
                    .flatten()
                    .filter(|key| !patch.gone.contains(key))
            })
        };
        let exists = |key: Key| after(key as u32) == Some(key);
        let (entries, branches) = self.entries.prepare(revision, &patch.gone, after);
        patch.entries = entries;
        patch.branches = branches;
        let roots = revision
            .children
            .get(..revision.header.roots as usize)
            .ok_or_else(|| refuse("has a truncated root list"))?;
        for &root in roots {
            if let Some(key) = after(root) {
                if !whole && self.positions.contains_key(&key) {
                    patch.branches.insert(key);
                }
            }
        }

        for node in &revision.nodes {
            let key = node.key();
            let old = (!whole).then(|| self.item(key)).flatten();
            if let Some(previous) = (!whole)
                .then(|| self.node_key(node.node))
                .flatten()
                .filter(|&previous| previous != key)
            {
                if let Some(position) = self.positions.get(&previous) {
                    if exists(position.parent) {
                        patch.positions.entry(key).or_insert(*position);
                    }
                }
            }
            let offset = node.children_offset as usize;
            let end = offset
                .checked_add(node.children_count as usize)
                .ok_or_else(|| refuse("has an overflowing child extent"))?;
            let children = revision
                .children
                .get(offset..end)
                .ok_or_else(|| refuse("has a truncated child list"))?;
            if old.is_none_or(|old| old.children != children) {
                for (slot, &child) in children.iter().enumerate() {
                    if let Some(child) = after(child) {
                        let position = Position { parent: key, slot: slot as u32 };
                        if whole || self.positions.get(&child) != Some(&position) {
                            patch.positions.insert(child, position);
                        }
                    }
                }
            }
            let previous = old.map_or(0, |item| item.node.flags);
            if (previous ^ node.flags) & LOCAL_GATE != 0 {
                patch.local_gates.insert(key);
            }
            if (previous ^ node.flags) & (node_flags::INERT | node_flags::SCOPE) != 0 {
                patch.branches.insert(key);
            }
        }
        for fact in wire::decode(focus)? {
            match fact {
                Fact::Rank(key, rank) => {
                    if !exists(key)
                        || (rank == 0 && (whole || self.ranks.value(key) == 0))
                        || patch.ranks.insert(key, rank).is_some()
                    {
                        return Err(refuse("has a rank row for an invalid or duplicate owner"));
                    }
                }
                Fact::RemoveComposite(key) => {
                    if whole
                        || !exists(key)
                        || !self.groups.contains_key(&key)
                        || patch.groups.insert(key, None).is_some()
                    {
                        return Err(refuse("removes a composite that is absent or duplicated"));
                    }
                    patch.branches.insert(key);
                }
                Fact::Composite { key, policy, preferred, start, removed, insert } => {
                    let old = (!whole).then(|| self.groups.get(&key)).flatten();
                    let len = old.map_or(0, |group| group.members.len() as usize);
                    let end = start
                        .checked_add(removed)
                        .filter(|&end| end <= len)
                        .ok_or_else(|| refuse("splices outside a composite order"))?;
                    let edit = Edit { policy, preferred, start, end, insert };
                    if !exists(key) || patch.groups.insert(key, Some(edit)).is_some() {
                        return Err(refuse(
                            "has a composite row for an invalid or duplicate owner",
                        ));
                    }
                    if old.is_none() {
                        patch.branches.insert(key);
                    }
                }
            }
        }
        let replaces = |key: Key, owner: Key| {
            let at =
                || self.member_position(owner, key).map(|slot| Position { parent: owner, slot });

            patch.gone.contains(&owner)
                || patch.groups.get(&owner).is_some_and(|edit| {
                    edit.as_ref().is_none_or(|edit| at().is_some_and(|at| edit.removes(at)))
                })
        };
        for key in &patch.gone {
            if self.members.get(key).is_some_and(|&owner| !replaces(*key, owner)) {
                return Err(refuse("keeps a removed composite member in its order"));
            }
        }
        let position = |key: Key| {
            if roots.contains(&(key as u32)) {
                return None;
            }
            patch
                .positions
                .get(&key)
                .or_else(|| (!whole).then(|| self.positions.get(&key)).flatten())
                .copied()
                .filter(|position| exists(position.parent))
        };
        let parent = |key| position(key).map(|p| p.parent);
        let descendant = |member: Key, owner: Key| {
            let mut pending = parent(member);
            let mut seen = BTreeSet::new();
            while let Some(key) = pending {
                if key == owner {
                    return true;
                }
                if !seen.insert(key) {
                    return false;
                }
                pending = parent(key);
            }
            false
        };
        for &key in patch.positions.keys() {
            if let Some(&owner) = (!whole).then(|| self.members.get(&key)).flatten() {
                if !replaces(key, owner) && !descendant(key, owner) {
                    return Err(refuse("moves a composite member without editing its order"));
                }
            }
        }
        let mut added = BTreeSet::new();
        for (&owner, edit) in &patch.groups {
            let Some(edit) = edit else { continue };
            for &member in &edit.insert {
                let held = (!whole).then(|| self.members.get(&member)).flatten();
                if member == owner
                    || !exists(member)
                    || !descendant(member, owner)
                    || !added.insert(member)
                    || held.is_some_and(|&owner| !replaces(member, owner))
                {
                    return Err(refuse("has an invalid or duplicate composite member"));
                }
            }
            let preference = edit.preferred;
            if preference != 0
                && !edit.insert.contains(&preference)
                && (whole
                    || !self.members.get(&preference).is_some_and(|&group| {
                        group == owner && !replaces(preference, group) && exists(preference)
                    }))
            {
                return Err(refuse("prefers a key outside its composite order"));
            }
        }
        for (&owner, edit) in &patch.groups {
            if let Some(group) = self.groups.get(&owner).filter(|_| !whole) {
                let range = removal_range(group, edit.as_ref());
                patch.branches.extend(range.filter_map(|slot| group.members.at(slot)));
            }
            if let Some(edit) = edit {
                patch.branches.extend(&edit.insert);
            }
        }
        let successor = |id, parent| {
            self.node_key(id)
                .filter(|&key| exists(key))
                .and_then(position)
                .filter(|pos| pos.parent == parent)
                .map(|pos| pos.slot)
        };
        let child_count =
            |parent: Key| upserts.get(&(parent as u32)).map(|node| node.children_count);
        let (gaps, work) = self.former_gaps(&patch.gone, successor, child_count);
        patch.gaps = gaps;
        patch.gap_work = work;
        Ok(patch)
    }

    fn former_gaps(
        &self,
        gone: &BTreeSet<Key>,
        successor: impl Fn(u32, Key) -> Option<u32>,
        child_count: impl Fn(Key) -> Option<u32>,
    ) -> (BTreeMap<Key, Position>, GapWork) {
        let mut work = GapWork::default();
        let mut highest = BTreeMap::<Key, Option<Position>>::new();
        for &key in gone {
            let mut trail = Vec::new();
            let mut current = key;
            let position = loop {
                if let Some(&found) = highest.get(&current) {
                    break found;
                }
                work.ancestry();
                trail.push(current);
                let Some(&position) = self.positions.get(&current) else { break None };
                if !gone.contains(&position.parent) {
                    break Some(position);
                }
                current = position.parent;
            };
            highest.extend(trail.into_iter().map(|node| (node, position)));
        }
        let mut old_slots = BTreeMap::<Key, BTreeMap<u32, Vec<Key>>>::new();
        for (removed, position) in highest {
            if let Some(Position { parent, slot }) = position {
                old_slots.entry(parent).or_default().entry(slot).or_default().push(removed);
            }
        }
        let mut gaps = BTreeMap::new();
        for (parent, slots) in old_slots {
            let children = &self.item(parent).expect("old parent had a record").children;
            let end = child_count(parent).unwrap_or(children.len() as u32);
            let mut cursor = 0;
            let mut last = None;
            for (slot, keys) in slots {
                if last.is_none_or(|(prior, _)| prior < slot) {
                    cursor = cursor.max(slot as usize);
                    last = children[cursor..].iter().find_map(|&id| {
                        let old = cursor;
                        cursor += 1;
                        work.sibling();
                        successor(id, parent).map(|new| (old as u32, new))
                    });
                }
                let slot = last.map_or(end, |(_, slot)| slot);
                gaps.extend(keys.into_iter().map(|key| (key, Position { parent, slot })));
            }
        }
        (gaps, work)
    }

    fn install_groups(&mut self, edits: BTreeMap<Key, Option<Edit>>) {
        for (&owner, edit) in &edits {
            if let Some(group) = self.groups.get_mut(&owner) {
                let range = removal_range(group, edit.as_ref());
                for slot in range.rev() {
                    let member = group.members.at(slot).expect("validated member removal");
                    group.members.remove(member);
                    self.members.remove(&member);
                    #[cfg(debug_assertions)]
                    {
                        self.publication_work[0] += 1;
                    }
                }
            }
        }
        for (owner, edit) in edits {
            let Some(Edit { policy, preferred, start, insert, .. }) = edit else {
                self.groups.remove(&owner);
                continue;
            };
            let group = self.groups.entry(owner).or_default();
            (group.preferred, group.policy) = (preferred, policy);
            for (offset, member) in insert.into_iter().enumerate() {
                group.members.insert((start + offset) as u32, member);
                self.members.insert(member, owner);
                #[cfg(debug_assertions)]
                {
                    self.publication_work[0] += 1;
                }
            }
        }
    }

    fn node_key(&self, id: u32) -> Option<Key> {
        Some(self.scene.item(id)?.node.key())
    }

    fn item(&self, key: Key) -> Option<&Item> {
        self.scene.item(key as u32).filter(|item| item.node.key() == key)
    }

    fn path(&self, mut key: Key, work: &mut Work) -> Option<Path> {
        self.item(key)?;
        let mut edges = Vec::new();
        while let Some(position) = self.positions.get(&key) {
            work.edge();
            edges.push(position.slot);
            key = position.parent;
        }
        edges.reverse();
        Some(Path { root: key, edges })
    }

    fn rank_scope(&self, mut key: Key, work: &mut Work) -> Option<Key> {
        let record = self.item(key)?.node;
        let flags = record.flags;
        if !self.groups.contains_key(&key)
            && flags & node_flags::SCOPE == 0
            && (flags & (node_flags::HIDDEN | flag::DISABLED) != 0
                || flags & (node_flags::TAB_STOP | flag::FOCUSABLE) == 0)
        {
            return None;
        }
        let origin = key;
        let mut nested = None;
        loop {
            let flags = self.item(key)?.node.flags;
            if flags & node_flags::INERT != 0 || self.members.contains_key(&key) {
                return None;
            }
            if key != origin && flags & node_flags::SCOPE != 0 {
                nested.get_or_insert(key);
            }
            if self.entries.has(key) {
                return Some(nested.unwrap_or(key));
            }
            let Some(position) = self.positions.get(&key) else {
                return Some(nested.unwrap_or(key));
            };
            work.edge();
            key = position.parent;
        }
    }

    /// Whether an accepted arrow move also activates its member.
    pub fn activates_on_arrow(&self, group: Key) -> bool {
        self.groups.get(&group).is_some_and(|group| group.policy & policy::ACTIVATE != 0)
    }

    #[cfg(debug_assertions)]
    pub fn publication_work(&self) -> [usize; 4] {
        self.publication_work
    }

    #[cfg(debug_assertions)]
    pub fn rank_work(&self) -> [usize; 4] {
        self.rank_work
    }
}

impl Snapshot for Applied {
    fn scope(&self) -> Option<Scope> {
        let root = self.entries.scope().unwrap_or_else(|| self.roots.first().copied())?;
        Some(Scope { root, ranks: self.ranks.count(root) })
    }

    fn node(&self, key: Key) -> Option<Node> {
        let item = self.item(key)?;
        let flags = item.node.flags;
        let rank = self.ranks.value(key);
        let tab_index = if flags & node_flags::NEGATIVE != 0 { -1 } else { rank };
        let composite = self
            .groups
            .get(&key)
            .map(|group| group.compose(self.member_position(key, group.preferred)));
        Some(Node {
            position: self.positions.get(&key).copied(),
            member_of: self.members.get(&key).copied(),
            structural_children: self
                .groups
                .get(&key)
                .is_some_and(|group| group.policy & policy::STRUCTURAL != 0),
            children: item.children.len() as u32,
            focusable: flags & (flag::FOCUSABLE | node_flags::TAB_STOP) != 0,
            editable: flags & flag::EDITABLE != 0,
            disabled: flags & flag::DISABLED != 0,
            aria_disabled: flags & node_flags::ARIA_DISABLED != 0,
            hidden: flags & node_flags::HIDDEN != 0,
            inert: flags & node_flags::INERT != 0,
            boundary: self.entries.has(key),
            tab_index,
            nested_ranks: (flags & node_flags::SCOPE != 0).then(|| self.ranks.count(key)),
            composite,
        })
    }

    fn child(&self, position: Position) -> Option<Child> {
        let child = *self.item(position.parent)?.children.get(position.slot as usize)?;
        Some(Child::Mounted(self.node_key(child)?))
    }

    fn ranked(&self, scope: Scope, slot: u32) -> Option<Key> {
        self.ranks.at(scope, slot)
    }

    fn rank_position(&self, scope: Scope, key: Key) -> Option<u32> {
        self.ranks.position(scope, key)
    }

    fn member(&self, group: Key, slot: u32) -> Option<Key> {
        self.groups.get(&group)?.members.at(slot)
    }

    fn member_position(&self, group: Key, key: Key) -> Option<u32> {
        self.groups.get(&group)?.members.position(key)
    }

    fn removed_position(&self, key: Key) -> Option<Position> {
        self.gaps.get(&key).copied()
    }
}

fn removal_range(group: &HeldGroup, edit: Option<&Edit>) -> std::ops::Range<u32> {
    edit.map_or(0..group.members.len(), |edit| edit.start as u32..edit.end as u32)
}

#[derive(Default)]
struct GapWork {
    #[cfg(debug_assertions)]
    counts: [usize; 2],
}

impl GapWork {
    fn ancestry(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counts[0] += 1;
        }
    }

    fn sibling(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counts[1] += 1;
        }
    }
}
