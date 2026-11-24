//! Focus queries over the applied revision (LLP 1177.024).

pub type Key = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Address(pub Key, pub u64, pub u32, pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Mounted(Key),
    Realize(Address),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub parent: Key,
    pub slot: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Node {
    pub position: Option<Position>,
    pub member_of: Option<Key>,
    pub fallback_member_of: Option<Key>,
    pub peer_group: Option<Key>,
    pub multiple_preferred: bool,
    pub preferred: bool,
    pub structural_children: bool,
    pub children: u32,
    pub focusable: bool,
    pub editable: bool,
    pub disabled: bool,
    pub aria_disabled: bool,
    pub hidden: bool,
    pub inert: bool,
    pub boundary: bool,
    pub tab_index: i64,
    pub nested_ranks: Option<u32>,
    pub composite: Option<Composite>,
    pub role_composite: Option<Composite>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Composite {
    pub len: u32,
    pub preferred: Option<u32>,
    pub container_entry: bool,
    pub axis: Axis,
    pub wrap: bool,
    pub ends: bool,
    pub aria_disabled_focusable: bool,
    pub unprojected: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Scope {
    pub root: Key,
    pub ranks: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Child {
    Mounted(Key),
    Unrealized { address: Address, editable: bool },
}

/// A validated projection. Rank lists contain reachable positive entries in
/// scope-local order. Members name structural descendants or peers in policy order.
pub trait Snapshot {
    fn scope(&self) -> Option<Scope>;
    fn node(&self, key: Key) -> Option<Node>;
    fn child(&self, position: Position) -> Option<Child>;
    fn ranked(&self, scope: Scope, slot: u32) -> Option<Key>;
    fn rank_position(&self, scope: Scope, key: Key) -> Option<u32>;
    fn member(&self, group: Key, slot: u32) -> Option<Key>;
    fn member_position(&self, group: Key, key: Key) -> Option<u32>;
    fn role_member(&self, group: Key, slot: u32) -> Option<Key>;
    fn role_member_position(&self, group: Key, key: Key) -> Option<u32>;
    fn removed_position(&self, key: Key) -> Option<Position>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    First,
    Last,
    Next(Key),
    Previous(Key),
    NextField(Key),
    Arrow(Key, Arrow, Direction),
    Home(Key),
    End(Key),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    MissingNode(Key),
    MissingChild(Position),
    OutsideScope(Key),
    InvalidRank(Key),
    MissingRank(u32),
    MissingMember(Position),
    InvalidRemoval(Key),
    Unprojected(Key),
}

type Answer = Result<Option<Target>, ReadError>;

/// Offer candidates until one landing succeeds.
pub fn find(snapshot: &impl Snapshot, query: Query, land: impl FnMut(Target) -> bool) -> Answer {
    let Some(root) = snapshot.scope() else { return Ok(None) };
    let backward = matches!(query, Query::Previous(_) | Query::Last);
    let fields = matches!(query, Query::NextField(_));
    let mut reader = Reader { snapshot, root, land, backward, fields };
    match query {
        Query::First | Query::Last => reader.scan(root, None, false, false),
        Query::Next(key) | Query::Previous(key) | Query::NextField(key) => reader.resume(key),
        Query::Arrow(key, ..) | Query::Home(key) | Query::End(key) => reader.rove(key, query),
    }
}

#[derive(Clone, Copy)]
struct At {
    target: Target,
    node: Node,
}

impl At {
    fn key(self) -> Key {
        match self.target {
            Target::Mounted(key) => key,
            Target::Realize(_) => unreachable!("only mounted nodes own children or scopes"),
        }
    }

    fn eligible(self) -> bool {
        self.node.focusable && !self.node.disabled && !self.node.hidden
    }
}

struct Reader<'a, S, F> {
    snapshot: &'a S,
    root: Scope,
    land: F,
    backward: bool,
    fields: bool,
}

impl<S: Snapshot, F: FnMut(Target) -> bool> Reader<'_, S, F> {
    fn load(&self, key: Key) -> Result<At, ReadError> {
        let node = self.snapshot.node(key).ok_or(ReadError::MissingNode(key))?;
        Ok(At { target: Target::Mounted(key), node })
    }

    fn child(&self, position: Position) -> Result<At, ReadError> {
        match self.snapshot.child(position).ok_or(ReadError::MissingChild(position))? {
            Child::Mounted(key) => self.load(key),
            Child::Unrealized { address, editable } => Ok(At {
                target: Target::Realize(address),
                node: Node {
                    position: Some(position),
                    focusable: true,
                    editable,
                    ..Node::default()
                },
            }),
        }
    }

    fn open(&self, at: At) -> bool {
        !at.node.inert && (!at.node.boundary || at.target == Target::Mounted(self.root.root))
    }

    fn descend(&self, scope: Scope, at: At) -> bool {
        self.open(at)
            && at.node.member_of.is_none()
            && (at.node.composite.is_none() || at.node.structural_children)
            && (at.node.nested_ranks.is_none() || at.target == Target::Mounted(scope.root))
    }

    fn enclosing(&self, mut at: At, removed: bool) -> Result<(Scope, At, bool), ReadError> {
        let original = at.key();
        let mut anchor = at;
        let mut scope = None;
        let mut structural = removed;
        let mut member_of = None;
        loop {
            if at.node.boundary && at.key() != self.root.root {
                return Err(ReadError::OutsideScope(original));
            }
            if at.node.inert
                || at.node.peer_group.is_some()
                || member_of == Some(at.key())
                || (removed && at.node.composite.is_some() && at.target != anchor.target)
            {
                anchor = at;
                scope = None;
                structural = at.node.inert;
            }
            member_of = at.node.member_of.or(member_of);
            if at.key() == self.root.root {
                return Ok((scope.unwrap_or(self.root), anchor, structural));
            }
            if at.target != anchor.target {
                if let Some(ranks) = at.node.nested_ranks {
                    scope.get_or_insert(Scope { root: at.key(), ranks });
                    structural |= at.node.tab_index < 0;
                }
            }
            let position = at.node.position.ok_or(ReadError::OutsideScope(original))?;
            at = self.load(position.parent)?;
            if removed
                && anchor.key() == original
                && anchor.node.position == Some(position)
                && position.slot > at.node.children
            {
                return Err(ReadError::InvalidRemoval(anchor.key()));
            }
        }
    }

    fn resume(&mut self, key: Key) -> Answer {
        let (at, removed) = match self.load(key) {
            Ok(at) => (at, false),
            Err(error) => {
                let position = self.snapshot.removed_position(key).ok_or(error)?;
                (
                    At {
                        target: Target::Mounted(key),
                        node: Node { position: Some(position), ..Node::default() },
                    },
                    true,
                )
            }
        };
        let (mut scope, mut at, mut force_tree) = self.enclosing(at, removed)?;
        if let Some(owner) = at.node.peer_group.filter(|&owner| owner != at.key()) {
            (scope, at, force_tree) = self.enclosing(self.load(owner)?, false)?;
        }
        let mut gap = removed && at.target == Target::Mounted(key);
        let mut structural = force_tree || !self.sequential(at);
        if !self.backward && !gap {
            if let Some(nested) = self.nested(scope, at) {
                if let Some(target) = self.scan(nested, None, false, structural)? {
                    return Ok(Some(target));
                }
            }
        }
        loop {
            if let Some(target) = self.scan(scope, Some(at), gap, structural)? {
                return Ok(Some(target));
            }
            if scope.root == self.root.root {
                return Ok(None);
            }
            at = self.load(scope.root)?;
            scope = self.outer(at)?;
            structural |= at.node.tab_index < 0;
            gap = false;
            if self.backward && at.node.tab_index >= 0 {
                if let Some(target) = self.offer(at) {
                    return Ok(Some(target));
                }
            }
        }
    }

    fn outer(&self, mut at: At) -> Result<Scope, ReadError> {
        while let Some(position) = at.node.position {
            at = self.load(position.parent)?;
            if at.key() == self.root.root {
                return Ok(self.root);
            }
            if let Some(ranks) = at.node.nested_ranks {
                return Ok(Scope { root: at.key(), ranks });
            }
        }
        Err(ReadError::OutsideScope(at.key()))
    }

    fn sequential(&self, at: At) -> bool {
        self.open(at) && at.node.tab_index >= 0 && (at.eligible() || at.node.composite.is_some())
    }

    fn nested(&self, scope: Scope, at: At) -> Option<Scope> {
        (self.open(at) && at.target != Target::Mounted(scope.root))
            .then_some(at.node.nested_ranks)
            .flatten()
            .map(|ranks| Scope { root: at.key(), ranks })
    }

    fn scan(&mut self, scope: Scope, current: Option<At>, gap: bool, structural: bool) -> Answer {
        let reverse = self.backward;
        let rank = if !structural {
            current
                .filter(|at| at.node.tab_index > 0)
                .map(|at| {
                    self.snapshot
                        .rank_position(scope, at.key())
                        .filter(|&slot| slot < scope.ranks)
                        .ok_or(ReadError::InvalidRank(at.key()))
                })
                .transpose()?
        } else {
            None
        };
        if let Some(slot) = rank.filter(|_| reverse) {
            return self.ranks(scope, 0..slot);
        }
        if !reverse && !structural && (current.is_none() || rank.is_some()) {
            if let Some(target) = self.ranks(scope, rank.map_or(0, |slot| slot + 1)..scope.ranks)? {
                return Ok(Some(target));
            }
        }

        let mut next = match current {
            Some(at) if rank.is_none() => self.step(scope, at, gap)?,
            _ => {
                let root = self.load(scope.root)?;
                Some(if reverse { self.tail(scope, root)? } else { root })
            }
        };
        while let Some(at) = next {
            if (scope.root == self.root.root || at.target != Target::Mounted(scope.root))
                && (structural || at.node.tab_index == 0)
            {
                if let Some(target) = self.visit(scope, at, structural)? {
                    return Ok(Some(target));
                }
            }
            next = self.step(scope, at, false)?;
        }
        if reverse && !structural {
            return self.ranks(scope, 0..scope.ranks);
        }
        Ok(None)
    }

    fn ranks(&mut self, scope: Scope, mut slots: std::ops::Range<u32>) -> Answer {
        while let Some(slot) = if self.backward { slots.next_back() } else { slots.next() } {
            let key = self.snapshot.ranked(scope, slot).ok_or(ReadError::MissingRank(slot))?;
            let at = self.load(key)?;
            if at.node.tab_index <= 0 || !self.open(at) {
                return Err(ReadError::InvalidRank(key));
            }
            if let Some(target) = self.visit(scope, at, false)? {
                return Ok(Some(target));
            }
        }
        Ok(None)
    }

    fn visit(&mut self, scope: Scope, at: At, structural: bool) -> Answer {
        if !self.open(at) || at.node.member_of.is_some() {
            return Ok(None);
        }
        let nested = self.nested(scope, at);
        if self.backward {
            if let Some(nested) = nested.filter(|_| structural || at.node.tab_index >= 0) {
                if let Some(target) = self.scan(nested, None, false, structural)? {
                    return Ok(Some(target));
                }
            }
        }
        if at.node.tab_index >= 0 {
            if let Some(target) = self.entry(at)? {
                return Ok(Some(target));
            }
        }
        if let Some(nested) =
            nested.filter(|_| !self.backward && (structural || at.node.tab_index >= 0))
        {
            return self.scan(nested, None, false, structural);
        }
        Ok(None)
    }

    fn offer(&mut self, at: At) -> Option<Target> {
        (at.eligible() && (!self.fields || at.node.editable) && (self.land)(at.target))
            .then_some(at.target)
    }

    fn entry(&mut self, at: At) -> Answer {
        let Some(group) = at.node.composite.filter(|group| !group.container_entry) else {
            return Ok(self.offer(at));
        };
        let id = at.key();
        if group.unprojected {
            return Ok(None);
        }
        if let Some(slot) = group.preferred {
            if let Some(target) = self.try_member(id, group, slot, true, None)? {
                return Ok(Some(target));
            }
        }
        let passes: &[Option<bool>] =
            if at.node.multiple_preferred { &[Some(true), Some(false)] } else { &[None] };
        for &preferred in passes {
            for slot in (0..group.len).filter(|slot| Some(*slot) != group.preferred) {
                if let Some(target) = self.try_member(id, group, slot, true, preferred)? {
                    return Ok(Some(target));
                }
            }
        }
        Ok(None)
    }

    fn try_member(
        &mut self,
        id: Key,
        group: Composite,
        slot: u32,
        sequential: bool,
        preferred: Option<bool>,
    ) -> Answer {
        let position = Position { parent: id, slot };
        let member = if sequential {
            self.snapshot.member(id, slot)
        } else {
            self.snapshot.role_member(id, slot)
        };
        let key = member.ok_or(ReadError::MissingMember(position))?;
        let at = self.load(key)?;
        let peer = at.node.peer_group == Some(id);
        if !self.open(at)
            || at.node.disabled
            || at.node.hidden
            || (at.node.aria_disabled && (sequential || !group.aria_disabled_focusable))
            || (sequential && (at.node.tab_index < 0 || (!peer && at.node.member_of != Some(id))))
            || preferred.is_some_and(|preferred| at.node.preferred != preferred)
        {
            return Ok(None);
        }
        let mut current = at;
        loop {
            if peer && current.key() == self.root.root {
                return Ok(self.offer(at));
            }
            let Some(parent) = current.node.position.map(|p| p.parent) else {
                return if peer { Ok(None) } else { Err(ReadError::MissingMember(position)) };
            };
            if !peer && parent == id {
                break;
            }
            current = self.load(parent)?;
            if !self.open(current) {
                return Ok(None);
            }
        }
        if !sequential && !group.aria_disabled_focusable {
            return Ok((self.land)(at.target).then_some(at.target));
        }
        self.entry(at)
    }

    fn rove(&mut self, key: Key, query: Query) -> Answer {
        let mut at = self.load(key)?;
        if let Some(owner) = at.node.peer_group {
            let group = self.load(owner)?.node.composite;
            let slot = self.snapshot.member_position(owner, key);
            return match (group, slot) {
                (Some(group), Some(slot)) => {
                    self.members(owner, group, slot, query, false, true).unwrap_or(Ok(None))
                }
                _ => Ok(None),
            };
        }
        let owners = [at.node.member_of, at.node.fallback_member_of];
        let mut policies = [None; 2];
        loop {
            if at.node.boundary && at.key() != self.root.root {
                return Err(ReadError::OutsideScope(key));
            }
            for (owner, policy) in owners.into_iter().zip(&mut policies) {
                if owner == Some(at.key()) {
                    *policy =
                        at.node.role_composite.or(at.node.composite).map(|group| (group, false));
                }
                if let Some((_, blocked)) = policy {
                    *blocked |= at.node.inert;
                }
            }
            if at.key() == self.root.root {
                break;
            }
            let position = at.node.position.ok_or(ReadError::OutsideScope(key))?;
            at = self.load(position.parent)?;
        }
        let mut candidates = [(owners[0], policies[0]), (owners[1], policies[1])];
        if policies[0].is_some_and(|(group, _)| group.aria_disabled_focusable) {
            candidates.swap(0, 1);
        }
        for (owner, policy) in candidates {
            if let (Some(owner), Some((group, blocked))) = (owner, policy) {
                if let Some(slot) = self.snapshot.role_member_position(owner, key) {
                    if let Some(answer) = self.members(owner, group, slot, query, blocked, false) {
                        return answer;
                    }
                }
            }
        }
        Ok(None)
    }

    fn members(
        &mut self,
        id: Key,
        group: Composite,
        slot: u32,
        query: Query,
        blocked: bool,
        peer: bool,
    ) -> Option<Answer> {
        let (reverse, first, wrap) = match query {
            Query::Home(_) if group.ends => (false, 0..group.len, 0..0),
            Query::End(_) if group.ends => (true, 0..group.len, 0..0),
            Query::Arrow(_, arrow, direction) => {
                let forward = match arrow {
                    Arrow::Down if group.axis != Axis::Horizontal => true,
                    Arrow::Up if group.axis != Axis::Horizontal => false,
                    Arrow::Right if group.axis != Axis::Vertical => direction == Direction::Ltr,
                    Arrow::Left if group.axis != Axis::Vertical => direction == Direction::Rtl,
                    _ => return None,
                };
                let before = 0..slot;
                let after = slot + 1..group.len;
                let (first, wrap) = if forward { (after, before) } else { (before, after) };
                (!forward, first, if group.wrap { wrap } else { 0..0 })
            }
            _ => return None,
        };
        if blocked {
            return Some(Ok(None));
        }
        if group.unprojected {
            return Some(Err(ReadError::Unprojected(id)));
        }
        for mut range in [first, wrap] {
            while let Some(slot) = if reverse { range.next_back() } else { range.next() } {
                if peer {
                    let position = Position { parent: id, slot };
                    let answer = (|| {
                        let key = self
                            .snapshot
                            .member(id, slot)
                            .ok_or(ReadError::MissingMember(position))?;
                        let at = self.load(key)?;
                        Ok((!at.node.disabled).then_some(at.target))
                    })();
                    match answer {
                        Ok(None) => continue,
                        Ok(Some(target)) => return Some(Ok((self.land)(target).then_some(target))),
                        Err(error) => return Some(Err(error)),
                    }
                }
                let answer = self.try_member(id, group, slot, false, None);
                if answer != Ok(None) {
                    return Some(answer);
                }
            }
        }
        Some(Ok(None))
    }

    fn step(&self, scope: Scope, mut at: At, gap: bool) -> Result<Option<At>, ReadError> {
        if self.backward {
            if at.target == Target::Mounted(scope.root) {
                return Ok(None);
            }
            let position = at.node.position.ok_or_else(|| ReadError::OutsideScope(at.key()))?;
            return match position.slot.checked_sub(1) {
                Some(slot) => {
                    self.tail(scope, self.child(Position { slot, ..position })?).map(Some)
                }
                None => self.load(position.parent).map(Some),
            };
        }
        if self.descend(scope, at) && at.node.children > 0 {
            return self.child(Position { parent: at.key(), slot: 0 }).map(Some);
        }
        let mut advance = !gap;
        while at.target != Target::Mounted(scope.root) {
            let position = at.node.position.ok_or_else(|| ReadError::OutsideScope(at.key()))?;
            let parent = self.load(position.parent)?;
            let slot = position.slot + u32::from(advance);
            if slot < parent.node.children {
                return self.child(Position { slot, ..position }).map(Some);
            }
            at = parent;
            advance = true;
        }
        Ok(None)
    }

    fn tail(&self, scope: Scope, mut at: At) -> Result<At, ReadError> {
        while let Some(slot) = at.node.children.checked_sub(1).filter(|_| self.descend(scope, at)) {
            at = self.child(Position { parent: at.key(), slot })?;
        }
        Ok(at)
    }
}
