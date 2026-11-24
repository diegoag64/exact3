//! Focus order on the live kernel tree (LLP 1177.024).

use super::{radio_name, FocusMembers, FocusPolicy, Kernel, NodeRef, PropId, StyleId, ViewId};
use crate::{Direction, NodeType, RoleAxis};
use std::collections::{BTreeMap, BTreeSet};

/// A question about focus on a settled tree.
#[derive(Clone, Copy, Debug)]
pub enum FocusQuery<'a> {
    /// Enter at the start of the active scope.
    First,
    /// Enter at the end of the active scope.
    Last,
    /// Advance from a mounted view.
    Next(ViewId),
    /// Move backward from a mounted view.
    Previous(ViewId),
    /// Advance to a text editor.
    NextField(ViewId),
    /// Ask a composite for a named key.
    Key(ViewId, &'a str),
}

/// A read of the live kernel tree and its projected navigation scope.
pub struct FocusOrder<'a> {
    kernel: &'a Kernel,
    root: ViewId,
    inactive: BTreeSet<ViewId>,
    groups: BTreeMap<ViewId, FocusMembers>,
    owners: BTreeMap<ViewId, ViewId>,
    fallback: BTreeMap<ViewId, ViewId>,
    peers: BTreeMap<ViewId, FocusMembers>,
    preorder: BTreeMap<ViewId, usize>,
    ranks: BTreeMap<ViewId, Vec<ViewId>>,
}

impl Kernel {
    /// Read focus order at a settled epoch. The host supplies the active
    /// root and the roots of covered entries.
    pub fn focus_order(&self, root: ViewId, inactive: &[ViewId]) -> FocusOrder<'_> {
        let rows = self.preorder_where(&self.roots(), |_, _| true);
        let mut order = FocusOrder {
            kernel: self,
            root,
            inactive: inactive.iter().copied().collect(),
            groups: BTreeMap::new(),
            owners: BTreeMap::new(),
            fallback: BTreeMap::new(),
            peers: BTreeMap::new(),
            preorder: rows
                .iter()
                .enumerate()
                .map(|(slot, &id)| (id, slot))
                .collect(),
            ranks: BTreeMap::new(),
        };
        for &id in &rows {
            let node = self.node(id).expect("preorder names a live node");
            if radio_name(&node).is_some() && !order.owners.contains_key(&id) {
                if let Some(group) = self.radio_focus_members(self.radio_group(id)) {
                    order.install(group, true);
                }
            }
            if let Some(group) = self.role_focus_members(id, || {}) {
                order.install(group, false);
            }
        }
        for id in rows {
            if order.rank(id) > 0 {
                if let Some(scope) = order.rank_scope(id) {
                    order.ranks.entry(scope).or_default().push(id);
                }
            }
        }
        let preorder = &order.preorder;
        for entries in order.ranks.values_mut() {
            entries.sort_unstable_by_key(|&id| {
                let rank = self
                    .node(id)
                    .and_then(|node| node.focus_rank())
                    .unwrap_or(0);
                (rank, preorder[&id])
            });
        }
        order
    }
}

impl FocusOrder<'_> {
    fn install(&mut self, group: FocusMembers, peer: bool) {
        let owners = if group.policy.fallback {
            &mut self.fallback
        } else {
            &mut self.owners
        };
        owners.extend(group.members.iter().map(|&id| (id, group.owner)));
        let groups = if peer {
            &mut self.peers
        } else {
            &mut self.groups
        };
        groups.insert(group.owner, group);
    }

    fn group(&self, id: ViewId) -> Option<&FocusMembers> {
        self.peers.get(&id).or_else(|| self.groups.get(&id))
    }

    fn peer_owner(&self, id: ViewId) -> Option<ViewId> {
        let owner = self.owners.get(&id).copied()?;
        radio_name(&self.node(id))?;
        Some(owner)
    }

    fn node(&self, id: ViewId) -> NodeRef<'_> {
        self.kernel
            .node(id)
            .expect("focus order uses a mounted node")
    }

    fn open(&self, id: ViewId) -> bool {
        !self.node(id).focus_inert() && !self.inactive.contains(&id)
    }

    fn nested(&self, id: ViewId) -> bool {
        id != self.root && self.open(id) && self.node(id).props.contains(PropId::Popover)
    }

    fn member(&self, id: ViewId) -> Option<ViewId> {
        self.owners
            .get(&id)
            .or_else(|| self.fallback.get(&id))
            .copied()
            .filter(|&owner| owner != id)
    }

    fn descends(&self, scope: ViewId, id: ViewId) -> bool {
        self.open(id)
            && self.member(id).is_none()
            && self.group(id).is_none_or(|group| group.structural)
            && (id == scope || !self.nested(id))
    }

    fn subtree(&self, scope: ViewId, root: ViewId, backward: bool, out: &mut Vec<ViewId>) {
        let start = out.len();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            out.push(id);
            if self.descends(scope, id) {
                pending.extend(self.node(id).child_nodes().rev().map(|child| child.id));
            }
        }
        if backward {
            out[start..].reverse();
        }
    }

    fn relative(&self, scope: ViewId, cut: Cut, backward: bool) -> Vec<ViewId> {
        let mut out = Vec::new();
        let mut at = match cut {
            Cut::Node(id) => {
                if !backward && self.descends(scope, id) {
                    for child in self.node(id).child_nodes() {
                        self.subtree(scope, child.id, false, &mut out);
                    }
                }
                id
            }
            Cut::Gap(parent, slot) => {
                let children = self.node(parent).children();
                if backward {
                    for &id in children[..slot].iter().rev() {
                        self.subtree(scope, id, true, &mut out);
                    }
                    out.push(parent);
                } else {
                    for &id in &children[slot..] {
                        self.subtree(scope, id, false, &mut out);
                    }
                }
                parent
            }
        };
        while at != scope {
            let node = self.node(at);
            let Some(parent) = node.parent else { break };
            let children = self.node(parent).children();
            let slot = self.kernel.arena().child_index(node.slot);
            if backward {
                for &id in children[..slot].iter().rev() {
                    self.subtree(scope, id, true, &mut out);
                }
                out.push(parent);
            } else {
                for &id in &children[slot + 1..] {
                    self.subtree(scope, id, false, &mut out);
                }
            }
            at = parent;
        }
        out
    }

    fn rank_scope(&self, id: ViewId) -> Option<ViewId> {
        if !self.eligible(id) && self.group(id).is_none() && !self.nested(id) {
            return None;
        }
        let mut at = id;
        let mut nested = None;
        loop {
            if !self.open(at) || self.member(at).is_some() {
                return None;
            }
            if at != id && self.nested(at) {
                nested.get_or_insert(at);
            }
            if at == self.root {
                return Some(nested.unwrap_or(at));
            }
            at = self.node(at).parent?;
        }
    }

    fn rank(&self, id: ViewId) -> i64 {
        self.node(id).focus_rank().unwrap_or(0)
    }

    fn eligible(&self, id: ViewId) -> bool {
        let node = self.node(id);
        !node.is_inline_run()
            && (node.focusable()
                || (node.focus_rank().is_some_and(|rank| rank >= 0)
                    && node.props.bool(PropId::Focusable) != Some(false)))
            && node.props.bool(PropId::Disabled) != Some(true)
            && !node.focus_hidden()
    }

    fn revealed_member(&self, id: ViewId, owner: ViewId, peer: bool) -> bool {
        let mut at = id;
        loop {
            if !self.open(at) {
                return false;
            }
            if (peer && at == self.root) || (!peer && at == owner) {
                return true;
            }
            let Some(parent) = self.node(at).parent else {
                return false;
            };
            at = parent;
        }
    }

    fn entry(&self, id: ViewId, out: &mut Vec<ViewId>) {
        let Some(group) = self.group(id).filter(|group| !group.policy.container) else {
            if self.eligible(id) {
                out.push(id);
            }
            return;
        };
        if group
            .members
            .iter()
            .any(|&member| self.node(member).is_inline_run())
        {
            return;
        }
        let peer = self.peers.contains_key(&id);
        let members = group.preferred.iter().chain(
            group
                .members
                .iter()
                .filter(|m| !group.preferred.contains(m)),
        );
        for &member in members {
            let node = self.node(member);
            if (group.policy.fallback && self.member(member) != Some(id))
                || self.rank(member) < 0
                || node.focus_hidden()
                || [PropId::Disabled, PropId::AccessibilityDisabled]
                    .into_iter()
                    .any(|p| node.props.bool(p) == Some(true))
                || !self.revealed_member(member, id, peer)
            {
                continue;
            }
            if peer {
                if self.eligible(member) {
                    out.push(member);
                }
            } else {
                self.entry(member, out);
            }
        }
    }

    fn visit(
        &self,
        id: ViewId,
        scope: ViewId,
        backward: bool,
        structural: bool,
        out: &mut Vec<ViewId>,
    ) {
        if !self.open(id) || self.member(id).is_some() {
            return;
        }
        let nested = id != scope && self.nested(id) && (structural || self.rank(id) >= 0);
        if backward && nested {
            self.scan(id, None, backward, structural, out);
        }
        if self.rank(id) >= 0 {
            self.entry(id, out);
        }
        if !backward && nested {
            self.scan(id, None, backward, structural, out);
        }
    }

    fn scan(
        &self,
        scope: ViewId,
        cut: Option<Cut>,
        backward: bool,
        structural: bool,
        out: &mut Vec<ViewId>,
    ) {
        let ranks = self
            .ranks
            .get(&scope)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let rank = cut.and_then(|cut| match cut {
            Cut::Node(id) if !structural && self.rank(id) > 0 => {
                ranks.iter().position(|&candidate| candidate == id)
            }
            _ => None,
        });
        if backward {
            if let Some(rank) = rank {
                for &id in ranks[..rank].iter().rev() {
                    self.visit(id, scope, true, false, out);
                }
                return;
            }
        } else if !structural && (cut.is_none() || rank.is_some()) {
            for &id in &ranks[rank.map_or(0, |rank| rank + 1)..] {
                self.visit(id, scope, false, false, out);
            }
        }

        let slots = if let Some(cut) = cut.filter(|_| rank.is_none()) {
            self.relative(scope, cut, backward)
        } else {
            let mut slots = Vec::new();
            self.subtree(scope, scope, backward, &mut slots);
            slots
        };
        for id in slots {
            if (scope == self.root || id != scope) && (structural || self.rank(id) == 0) {
                self.visit(id, scope, backward, structural, out);
            }
        }
        if backward && !structural {
            for &id in ranks.iter().rev() {
                self.visit(id, scope, true, false, out);
            }
        }
    }

    fn enclosing(
        &self,
        current: ViewId,
        gap: bool,
    ) -> Result<(ViewId, ViewId, bool, bool), ViewId> {
        let mut anchor = current;
        let mut containing = None;
        let mut structural = gap;
        let mut virtual_cut = gap;
        let mut member = None;
        let mut at = current;
        loop {
            if self.inactive.contains(&at) {
                return Err(current);
            }
            let peer = self.peer_owner(at).is_some();
            if !self.open(at)
                || peer
                || member == Some(at)
                || (gap && self.group(at).is_some() && (virtual_cut || at != anchor))
            {
                anchor = at;
                containing = None;
                structural = !self.open(at);
                virtual_cut = false;
            }
            member = self.member(at).or(member);
            if at == self.root {
                return Ok((containing.unwrap_or(at), anchor, structural, virtual_cut));
            }
            if (at != anchor || virtual_cut) && self.nested(at) {
                containing.get_or_insert(at);
                structural |= self.rank(at) < 0;
            }
            at = self.node(at).parent.ok_or(current)?;
        }
    }

    fn resume(
        &self,
        scope: ViewId,
        anchor: ViewId,
        cut: Cut,
        backward: bool,
        mut structural: bool,
        out: &mut Vec<ViewId>,
    ) {
        structural |= self.rank(anchor) < 0
            || !self.open(anchor)
            || (!self.eligible(anchor) && self.group(anchor).is_none());
        if !backward && matches!(cut, Cut::Node(_)) && self.nested(anchor) && scope != anchor {
            self.scan(anchor, None, false, structural, out);
        }
        let (mut scope, mut cut) = (scope, cut);
        loop {
            self.scan(scope, Some(cut), backward, structural, out);
            if scope == self.root {
                break;
            }
            let owner = scope;
            let Ok((outside, _, _, _)) = self.enclosing(owner, false) else {
                break;
            };
            scope = outside;
            structural |= self.rank(owner) < 0;
            cut = Cut::Node(owner);
            if backward && self.rank(owner) >= 0 && self.eligible(owner) {
                out.push(owner);
            }
        }
    }

    /// The mounted offers for a query. An error names a current outside
    /// the selected scope. The caller can try the offers in order.
    pub fn offers(&self, query: FocusQuery<'_>) -> Result<Vec<ViewId>, ViewId> {
        let mut out = Vec::new();
        match query {
            FocusQuery::First | FocusQuery::Last => {
                self.scan(
                    self.root,
                    None,
                    matches!(query, FocusQuery::Last),
                    false,
                    &mut out,
                );
            }
            FocusQuery::Next(id) | FocusQuery::Previous(id) | FocusQuery::NextField(id) => {
                let (mut scope, mut anchor, mut structural, _) = self.enclosing(id, false)?;
                if let Some(owner) = self.peer_owner(anchor).filter(|&owner| owner != anchor) {
                    (scope, anchor, structural, _) = self.enclosing(owner, false)?;
                }
                self.resume(
                    scope,
                    anchor,
                    Cut::Node(anchor),
                    matches!(query, FocusQuery::Previous(_)),
                    structural,
                    &mut out,
                );
                if matches!(query, FocusQuery::NextField(_)) {
                    out.retain(|&id| self.node(id).node_type == NodeType::TextInput);
                }
            }
            FocusQuery::Key(id, key) => self.composite_key(id, key, &mut out)?,
        }
        Ok(out)
    }

    /// Offers on one side of a former child position, re-resolved in this tree.
    pub fn gap_offers(
        &self,
        parent: ViewId,
        successor: Option<ViewId>,
        backward: bool,
    ) -> Result<Vec<ViewId>, ViewId> {
        let mut out = Vec::new();
        let (mut scope, mut anchor, mut structural, virtual_cut) = self.enclosing(parent, true)?;
        let mut cut = if virtual_cut {
            let slot = successor.map_or_else(
                || self.node(parent).child_nodes().len(),
                |id| self.kernel.arena().child_index(self.node(id).slot),
            );
            Cut::Gap(parent, slot)
        } else {
            Cut::Node(anchor)
        };
        if matches!(cut, Cut::Node(_)) {
            if let Some(owner) = self.peer_owner(anchor).filter(|&owner| owner != anchor) {
                (scope, anchor, structural, _) = self.enclosing(owner, false)?;
                cut = Cut::Node(anchor);
            }
        }
        self.resume(scope, anchor, cut, backward, structural, &mut out);
        Ok(out)
    }

    fn composite_key(&self, id: ViewId, key: &str, out: &mut Vec<ViewId>) -> Result<(), ViewId> {
        if let Some(owner) = self.peer_owner(id) {
            let direction = self
                .node(owner)
                .computed_row(StyleId::Direction, |s| s.direction);
            if let KeyMove::Step(forward) = key_move(key, self.peers[&owner].policy, direction) {
                out.extend(self.kernel.radio_step(id, forward));
            }
            return Ok(());
        }
        self.enclosing(id, false)?;
        let mut owners = [self.owners.get(&id), self.fallback.get(&id)];
        if owners[0].is_some_and(|owner| self.groups[owner].policy.discoverable) {
            owners.swap(0, 1);
        }
        let group = owners.into_iter().flatten().find_map(|&owner| {
            let group = &self.groups[&owner];
            let direction = self
                .node(owner)
                .computed_row(StyleId::Direction, |s| s.direction);
            if matches!(key_move(key, group.policy, direction), KeyMove::No) {
                return None;
            }
            Some((owner, group, direction))
        });
        let Some((owner, group, direction)) = group else {
            return Ok(());
        };
        let mut at = Some(owner);
        while let Some(id) = at {
            if !self.open(id) {
                return Ok(());
            }
            if id == self.root {
                break;
            }
            at = self.node(id).parent;
        }
        let order = key_members(id, key, group.policy, direction, &group.members);
        for candidate in order {
            let node = self.node(candidate);
            if !self.revealed_member(candidate, owner, false)
                || node.focus_hidden()
                || node.props.bool(PropId::Disabled) == Some(true)
                || (!group.policy.discoverable
                    && node.props.bool(PropId::AccessibilityDisabled) == Some(true))
            {
                continue;
            }
            if group.policy.discoverable {
                self.entry(candidate, out);
            } else {
                out.push(candidate);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Cut {
    Node(ViewId),
    Gap(ViewId, usize),
}

pub(in crate::control) enum KeyMove {
    Step(bool),
    End(bool),
    No,
}

pub(in crate::control) fn key_move(
    key: &str,
    policy: FocusPolicy,
    direction: Direction,
) -> KeyMove {
    let rtl = direction == Direction::Rtl;
    match key {
        "ArrowDown" if policy.axis != RoleAxis::Horizontal => KeyMove::Step(true),
        "ArrowUp" if policy.axis != RoleAxis::Horizontal => KeyMove::Step(false),
        "ArrowRight" if policy.axis != RoleAxis::Vertical => KeyMove::Step(!rtl),
        "ArrowLeft" if policy.axis != RoleAxis::Vertical => KeyMove::Step(rtl),
        "Home" if policy.ends => KeyMove::End(false),
        "End" if policy.ends => KeyMove::End(true),
        _ => KeyMove::No,
    }
}

pub(in crate::control) fn key_members(
    view: ViewId,
    key: &str,
    policy: FocusPolicy,
    direction: Direction,
    all: &[ViewId],
) -> Vec<ViewId> {
    let Some(at) = all.iter().position(|&id| id == view) else {
        return vec![];
    };
    let (before, after) = (&all[..at], &all[at + 1..]);
    match key_move(key, policy, direction) {
        KeyMove::Step(true) => after
            .iter()
            .chain(before.iter().filter(|_| policy.wraps))
            .copied()
            .collect(),
        KeyMove::Step(false) => before
            .iter()
            .rev()
            .chain(after.iter().rev().filter(|_| policy.wraps))
            .copied()
            .collect(),
        KeyMove::End(false) => all.to_vec(),
        KeyMove::End(true) => all.iter().rev().copied().collect(),
        KeyMove::No => vec![],
    }
}
