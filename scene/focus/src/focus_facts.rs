//! The selected publisher's projection of settled focus inputs (LLP 1177.024).

use crate::{
    wire::{self, node_flags, policy, Fact, Group, HeldGroup},
    Key,
};
use exact_kernel::{
    ControlKind, Display, Kernel, NodeRef, PropId, PropValue, RoleAxis, RoleKeys, StyleId,
    Visibility, ROLE_KEYS,
};
use exact_scene::{flag, Revision, Snapshot, Table};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct FocusFacts {
    stamp: Option<(u64, u64)>,
    #[cfg(debug_assertions)]
    pub(crate) group_work: [usize; 4],
    ranks: BTreeMap<Key, i64>,
    groups: BTreeMap<Key, HeldGroup>,
    owners: BTreeMap<Key, Key>,
    flags: BTreeMap<Key, u32>,
    inputs: BTreeMap<Key, GroupInput>,
}

pub(crate) struct Change {
    stamp: (u64, u64),
    whole: bool,
    rows: BTreeMap<Key, Row>,
    gone: BTreeSet<Key>,
    pub(crate) bytes: Vec<u8>,
    group_work: GroupWork,
    facts: Vec<Fact>,
    pub(crate) flags: BTreeMap<Key, u32>,
}

#[derive(Default)]
struct GroupWork {
    #[cfg(debug_assertions)]
    counts: [usize; 4],
}

impl GroupWork {
    fn visit(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counts[0] += 1;
        }
    }

    fn edge(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counts[1] += 1;
        }
    }

    fn copy_edges(&mut self, _count: usize) {
        #[cfg(debug_assertions)]
        {
            self.counts[2] += _count;
        }
    }

    fn index(&mut self, _count: usize) {
        #[cfg(debug_assertions)]
        {
            self.counts[3] += _count;
        }
    }

    fn same_children(&mut self, left: &[u32], right: &[u32]) -> bool {
        left.len() == right.len()
            && left.iter().zip(right).all(|(a, b)| {
                self.edge();
                a == b
            })
    }
}

struct Row {
    rank: i64,
    input: Option<GroupInput>,
    flags: u32,
}

#[derive(PartialEq, Eq)]
struct GroupInput {
    parent: Option<u32>,
    children: Box<[u32]>,
    value: GroupValue,
}

#[derive(PartialEq, Eq)]
struct GroupValue {
    role: Option<String>,
    semantic: Option<String>,
    control: Option<ControlKind>,
    link: bool,
    selected: bool,
    checked: bool,
    native_checked: bool,
    vertical: bool,
    container: bool,
    eligibility: u32,
}

impl GroupValue {
    fn new(node: &NodeRef<'_>, flags: u32, base: u32) -> Self {
        let props = node.props;
        Self {
            role: props.str(PropId::AccessibilityRole).map(str::to_owned),
            semantic: props.str(PropId::SemanticTag).map(str::to_owned),
            control: ControlKind::of(node.node_type, props),
            link: props.str(PropId::Href).is_some(),
            selected: props.bool(PropId::AccessibilitySelected) == Some(true),
            checked: props.bool(PropId::AccessibilityChecked) == Some(true),
            native_checked: props.bool(PropId::Checked) == Some(true),
            vertical: props.str(PropId::AccessibilityOrientation) == Some("vertical"),
            container: props
                .str(PropId::AccessibilityActiveDescendant)
                .is_some_and(|id| !id.is_empty()),
            eligibility: (flags & !node_flags::TAB_STOP)
                | (base & (flag::FOCUSABLE | flag::DISABLED)),
        }
    }
}

fn group_dirty(groups: &mut BTreeMap<Key, bool>, owner: Key, edge_only: bool) {
    groups.entry(owner).and_modify(|was| *was &= edge_only).or_insert(edge_only);
}

impl FocusFacts {
    // Run only in the selected publisher, after core records settle. Receipt
    // expiry reads the same mounted projection as the whole-publication path.
    pub(crate) fn collect(
        &self,
        kernel: &Kernel,
        scene: &Snapshot,
        revision: Option<&Revision>,
    ) -> Result<Change, String> {
        let stamp = (kernel.incarnation(), kernel.epoch());
        let whole = revision.as_ref().is_some_and(|r| r.header.whole != 0);
        let commits = self
            .stamp
            .filter(|s| !whole && s.0 == stamp.0)
            .and_then(|s| kernel.receipts_since(s.1));
        let rebuild = commits.is_none();
        let mut changed = BTreeSet::new();
        let mut gone = BTreeSet::new();
        if let Some(commits) = commits {
            for commit in commits {
                changed.extend(
                    commit
                        .created
                        .into_iter()
                        .chain(commit.touched)
                        .chain(commit.renewed)
                        .filter_map(|key| kernel.node_by_key(key).map(|node| node.id)),
                );
            }
        } else {
            changed.extend(scene.all_reading_order());
        }
        let structural = changed.clone();
        if let Some(revision) = revision {
            changed.extend(revision.nodes.iter().map(|node| node.node));
            gone.extend(
                revision.removals.iter().filter(|r| r.table == Table::Node as u32).map(|r| r.key),
            );
        }
        if rebuild && !whole {
            gone.extend(
                self.ranks
                    .keys()
                    .chain(self.groups.keys())
                    .chain(self.flags.keys())
                    .chain(self.inputs.keys())
                    .copied()
                    .filter(|key| !held(scene, *key)),
            );
        }
        let mut composites = BTreeMap::new();
        let mut rows = BTreeMap::new();
        let mut group_work = GroupWork::default();
        for id in changed {
            let Some(node) = kernel.node(id).filter(|n| held(scene, key(n))) else { continue };
            let owner = key(&node);
            let tab_index = node.props.get(PropId::TabIndex).and_then(PropValue::as_int);
            let flags = gates(&node, tab_index);
            let item = scene.item(id).expect("mounted focus input has a record");
            let mut row = Row { rank: tab_index.unwrap_or_default().max(0), input: None, flags };
            if rebuild || structural.contains(&id) || !self.inputs.contains_key(&owner) {
                let value = GroupValue::new(&node, flags, item.node.flags);
                let previous = (!whole).then(|| self.inputs.get(&owner)).flatten();
                let value_changed = previous.is_some_and(|old| old.value != value);
                if previous.is_none_or(|old| {
                    value_changed
                        || old.parent != node.parent
                        || !group_work.same_children(&old.children, &item.children)
                }) {
                    group_work.copy_edges(item.children.len());
                    row.input = Some(GroupInput {
                        parent: node.parent,
                        children: item.children.as_slice().into(),
                        value,
                    });
                    let moves = previous.is_some_and(|old| old.parent != node.parent);
                    if value_changed || moves || group_role(&node).is_none() {
                        if let Some(&old) = self.owners.get(&owner) {
                            group_dirty(&mut composites, old, !value_changed);
                        }
                    }
                    let mut at = Some(node);
                    while let Some(n) = at {
                        let was_group = self.groups.contains_key(&key(&n));
                        let is_group = group_role(&n).is_some();
                        if is_group || was_group {
                            let edge_only =
                                !value_changed && (n.id == node.id || node.parent == Some(n.id));
                            group_dirty(&mut composites, key(&n), edge_only);
                            if n.id != node.id || was_group == is_group {
                                break;
                            }
                        }
                        at = n.parent.and_then(|parent| kernel.node(parent));
                    }
                }
            }
            rows.insert(owner, row);
        }
        for key in &gone {
            if let Some(&owner) = self.owners.get(key) {
                group_dirty(&mut composites, owner, true);
            }
        }
        let mut facts = Vec::new();
        for (owner, edge_only) in composites {
            let Some(node) =
                kernel.node(owner as u32).filter(|n| key(n) == owner && held(scene, owner))
            else {
                continue;
            };
            let old = (!whole).then(|| self.groups.get(&owner)).flatten();
            match group_role(&node) {
                Some(role) => {
                    if edge_only {
                        if let Some(old) = old {
                            let before = &self.inputs[&owner].children;
                            let rebound = gone.iter().any(|key| {
                                self.owners.get(key) == Some(&owner)
                                    && scene.item(*key as u32).is_some()
                            });
                            if let Some(edit) = (!rebound)
                                .then(|| {
                                    direct_splice(
                                        kernel,
                                        scene,
                                        &node,
                                        role,
                                        old,
                                        before,
                                        &mut group_work,
                                    )
                                })
                                .flatten()
                            {
                                facts.push(edit);
                                continue;
                            }
                        }
                    }
                    let next = group(scene, node, role, &mut group_work);
                    let old_members = old.map_or_else(Vec::new, |group| group.members.keys());
                    if old.is_none_or(|old| {
                        (old.preferred, old.policy) != (next.preferred, next.policy)
                            || old_members != next.members
                    }) {
                        facts.push(Fact::group(owner, &old_members, &next));
                    }
                }
                None if old.is_some() => facts.push(Fact::RemoveComposite(owner)),
                None => {}
            }
        }
        let mut flags = BTreeMap::new();
        for (&owner, row) in &rows {
            let old_rank = if whole { 0 } else { self.ranks.get(&owner).copied().unwrap_or(0) };
            let old_flags = if whole { 0 } else { self.flags.get(&owner).copied().unwrap_or(0) };
            if row.rank != old_rank {
                facts.push(Fact::Rank(owner, row.rank));
            }
            if row.flags != old_flags {
                flags.insert(owner, row.flags);
            }
        }
        let bytes = wire::encode(&facts)?;
        Ok(Change { stamp, whole, rows, gone, bytes, flags, group_work, facts })
    }

    pub(crate) fn accept(&mut self, change: Change) {
        let Change { stamp, whole, rows, gone, mut group_work, facts, .. } = change;
        if whole {
            self.ranks.clear();
            self.groups.clear();
            self.owners.clear();
            self.flags.clear();
            self.inputs.clear();
        }
        for owner in gone {
            self.ranks.remove(&owner);
            self.flags.remove(&owner);
            self.inputs.remove(&owner);
            group_work.index(self.remove_group(owner));
        }
        for (key, row) in rows {
            set_nonzero(&mut self.ranks, key, row.rank);
            set_nonzero(&mut self.flags, key, row.flags);
            if let Some(input) = row.input {
                self.inputs.insert(key, input);
            }
        }
        // A key can move between groups in the same revision. Remove the
        // old bindings before inserting any new ones.
        for fact in &facts {
            match fact {
                Fact::RemoveComposite(owner) => group_work.index(self.remove_group(*owner)),
                Fact::Composite { key, start, removed, .. } if *removed > 0 => {
                    let group = self.groups.get_mut(key).expect("splice names its group");
                    for slot in (*start..*start + *removed).rev() {
                        let member =
                            group.members.at(slot as u32).expect("splice names its member");
                        group.members.remove(member);
                        self.owners.remove(&member);
                        group_work.index(1);
                    }
                }
                _ => {}
            }
        }
        for fact in facts {
            if let Fact::Composite { key, policy, preferred, start, insert, .. } = fact {
                let group = self.groups.entry(key).or_default();
                for (offset, member) in insert.into_iter().enumerate() {
                    group.members.insert((start + offset) as u32, member);
                    self.owners.insert(member, key);
                    group_work.index(1);
                }
                (group.policy, group.preferred) = (policy, preferred);
            }
        }
        self.stamp = Some(stamp);
        #[cfg(debug_assertions)]
        {
            self.group_work = group_work.counts;
        }
    }

    pub(crate) fn flags(&self, change: &Change, key: Key) -> u32 {
        change
            .rows
            .get(&key)
            .map(|row| row.flags)
            .or_else(|| (!change.whole).then(|| self.flags.get(&key).copied()).flatten())
            .unwrap_or(0)
    }

    fn remove_group(&mut self, owner: Key) -> usize {
        let Some(group) = self.groups.remove(&owner) else { return 0 };
        for member in group.members.keys() {
            self.owners.remove(&member);
        }
        group.members.len() as usize
    }
}

fn set_nonzero<T: Default + Eq>(rows: &mut BTreeMap<Key, T>, key: Key, value: T) {
    if value == T::default() {
        rows.remove(&key);
    } else {
        rows.insert(key, value);
    }
}

fn held(scene: &Snapshot, owner: Key) -> bool {
    scene.item(owner as u32).is_some_and(|item| item.node.key() == owner)
}

fn key(node: &NodeRef<'_>) -> Key {
    u64::from(node.id) | (u64::from(node.key.generation) << 32)
}

fn gates(node: &NodeRef<'_>, tab_index: Option<i64>) -> u32 {
    let absent = node.style.display == Display::None;
    let hidden =
        absent || node.computed_row(StyleId::Visibility, |s| s.visibility) != Visibility::Visible;
    let inert = absent || node.props.bool(PropId::Inert) == Some(true);
    let aria_disabled = node.props.bool(PropId::AccessibilityDisabled) == Some(true);
    let by_tab =
        tab_index.is_some_and(|tab| tab >= 0) && node.props.bool(PropId::Focusable) != Some(false);
    let scope = node.props.contains(PropId::Popover);
    (if scope { node_flags::SCOPE } else { 0 })
        | (if hidden { node_flags::HIDDEN } else { 0 })
        | (if inert { node_flags::INERT } else { 0 })
        | (if aria_disabled { node_flags::ARIA_DISABLED } else { 0 })
        | (if tab_index.is_some_and(|tab| tab < 0) { node_flags::NEGATIVE } else { 0 })
        | (if by_tab { node_flags::TAB_STOP } else { 0 })
}

#[derive(Clone, Copy)]
enum Role {
    Kernel(&'static RoleKeys),
    Toolbar,
}

fn group_role(node: &NodeRef<'_>) -> Option<Role> {
    let role = node.props.str(PropId::AccessibilityRole)?;
    if role == "toolbar" {
        Some(Role::Toolbar)
    } else {
        ROLE_KEYS.iter().find(|row| row.role == role).map(Role::Kernel)
    }
}

fn member(scene: &Snapshot, node: &NodeRef<'_>, row: &RoleKeys) -> bool {
    if ControlKind::of(node.node_type, node.props) == Some(ControlKind::Radio) {
        return row.role == "radiogroup";
    }
    let role = node.props.str(PropId::AccessibilityRole).unwrap_or("");
    let link = node.props.str(PropId::Href).is_some()
        && (node.node_type == exact_kernel::NodeType::Pressable || node.is_inline_run());
    row.member_roles.iter().any(|pattern| {
        pattern.strip_suffix('*').map_or(role == *pattern, |prefix| role.starts_with(prefix))
    }) || row.member_tags.iter().any(|tag| match *tag {
        "button" => {
            !link
                && scene.item(node.id).and_then(|i| exact_scene::Kind::of(i.node.kind)).is_some_and(
                    |kind| {
                        kind == exact_scene::Kind::Button
                            || (kind == exact_scene::Kind::Pressable
                                && node
                                    .props
                                    .str(PropId::SemanticTag)
                                    .is_none_or(|tag| tag == "button"))
                    },
                )
        }
        "a[href]" => link,
        _ => false,
    })
}

fn is_member(scene: &Snapshot, child: &NodeRef<'_>, role: Role, nested: bool) -> bool {
    match role {
        Role::Toolbar => {
            nested || scene.item(child.id).is_some_and(|i| i.node.flags & flag::FOCUSABLE != 0)
        }
        Role::Kernel(row) => !nested && member(scene, child, row),
    }
}

fn wants_entry(child: &NodeRef<'_>, role: Role) -> bool {
    match role {
        Role::Kernel(row)
            if row.role == "radiogroup"
                && ControlKind::of(child.node_type, child.props) == Some(ControlKind::Radio) =>
        {
            child.props.bool(PropId::Checked) == Some(true)
        }
        Role::Kernel(row) => {
            row.tab_entry.is_some_and(|entry| child.props.bool(entry) == Some(true))
        }
        Role::Toolbar => false,
    }
}

fn direct_splice(
    kernel: &Kernel,
    scene: &Snapshot,
    owner: &NodeRef<'_>,
    role: Role,
    old: &HeldGroup,
    before: &[u32],
    work: &mut GroupWork,
) -> Option<Fact> {
    if old.policy & policy::STRUCTURAL != 0 || old.members.len() as usize != before.len() {
        return None;
    }
    let after = &scene.item(owner.id)?.children;
    let mut prefix = 0;
    for (old, next) in before.iter().zip(after) {
        work.edge();
        if old != next {
            break;
        }
        prefix += 1;
    }
    let mut suffix = 0;
    for (old, next) in before[prefix..].iter().rev().zip(after[prefix..].iter().rev()) {
        work.edge();
        if old != next {
            break;
        }
        suffix += 1;
    }
    let removed = before.len() - prefix - suffix;
    let inserted = &after[prefix..after.len() - suffix];
    if (removed == 0 && inserted.is_empty())
        || (removed > 0 && !inserted.is_empty())
        || before[prefix..prefix + removed].contains(&(old.preferred as u32))
    {
        return None;
    }
    let mut insert = Vec::with_capacity(inserted.len());
    for &id in inserted {
        work.visit();
        let child = kernel.node(id)?;
        if !is_member(scene, &child, role, group_role(&child).is_some())
            || wants_entry(&child, role)
            || matches!(role, Role::Kernel(row) if row.descendants && !scene.item(id)?.children.is_empty())
        {
            return None;
        }
        insert.push(key(&child));
    }
    for _ in 0..removed {
        work.visit();
    }
    Some(Fact::Composite {
        key: key(owner),
        policy: old.policy,
        preferred: old.preferred,
        start: prefix,
        removed,
        insert,
    })
}

fn group(scene: &Snapshot, node: NodeRef<'_>, role: Role, work: &mut GroupWork) -> Group {
    let mut members = Vec::new();
    let mut structural = false;
    let mut authored = None;
    let mut eligible = None;
    let mut pending: Vec<_> = node.child_nodes().rev().map(|child| (child, false)).collect();
    while let Some((child, covered)) = pending.pop() {
        work.visit();
        let child_key = key(&child);
        let Some(item) = scene.item(child.id).filter(|item| item.node.key() == child_key) else {
            continue;
        };
        let nested = group_role(&child).is_some();
        let include = is_member(scene, &child, role, nested);
        let inert = covered
            || child.style.display == Display::None
            || child.props.bool(PropId::Inert) == Some(true);
        if child.parent == Some(node.id) && !include {
            structural = true;
        }
        if include {
            if wants_entry(&child, role) {
                authored.get_or_insert(child_key);
                let tab = child.props.get(PropId::TabIndex).and_then(PropValue::as_int);
                let unavailable =
                    node_flags::HIDDEN | node_flags::ARIA_DISABLED | node_flags::NEGATIVE;
                if !inert
                    && gates(&child, tab) & unavailable == 0
                    && item.node.flags & flag::DISABLED == 0
                {
                    eligible.get_or_insert(child_key);
                }
            }
            members.push(child_key);
        }
        if !nested && matches!(role, Role::Kernel(row) if row.descendants) {
            pending.extend(child.child_nodes().rev().map(|child| (child, inert)));
        }
    }
    let vertical = node.props.str(PropId::AccessibilityOrientation) == Some("vertical");
    let rules = match role {
        Role::Toolbar => {
            policy::ENDS | policy::DISCOVERABLE | (if vertical { policy::VERTICAL } else { 0 })
        }
        Role::Kernel(row) => {
            let axis = if row.orientation && vertical { RoleAxis::Vertical } else { row.axis };
            let axis = match axis {
                RoleAxis::Horizontal => 0,
                RoleAxis::Vertical => policy::VERTICAL,
                RoleAxis::Both => policy::BOTH,
            };
            axis | (if row.wraps { policy::WRAP } else { 0 })
                | (if row.ends { policy::ENDS } else { 0 })
                | (if row.press { policy::ACTIVATE } else { 0 })
                | (if matches!(row.role, "tablist" | "menu") { policy::DISCOVERABLE } else { 0 })
        }
    };
    let container =
        node.props.str(PropId::AccessibilityActiveDescendant).is_some_and(|id| !id.is_empty());
    let policy = rules
        | if container { policy::CONTAINER } else { 0 }
        | if structural { policy::STRUCTURAL } else { 0 };
    Group { preferred: eligible.or(authored).unwrap_or(0), policy, members }
}
