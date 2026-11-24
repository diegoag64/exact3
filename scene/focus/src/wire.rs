use crate::{members::Members, Axis, Composite, Key};
use std::collections::BTreeMap;

include!(concat!(env!("OUT_DIR"), "/scene-focus.rs"));

const KIND: u32 = 0xff;
const POLICY: u32 = policy::VERTICAL
    | policy::BOTH
    | policy::WRAP
    | policy::ENDS
    | policy::CONTAINER
    | policy::DISCOVERABLE
    | policy::ACTIVATE
    | policy::STRUCTURAL
    | policy::PEER
    | policy::MULTIPLE_PREFERRED
    | policy::FALLBACK
    | policy::UNPROJECTED;

/// One mounted node can carry a structural role order and a native peer order.
pub(crate) type GroupKey = (Key, bool);

pub(crate) fn group_key(key: Key, policy: u32) -> GroupKey {
    (key, policy & policy::PEER != 0)
}

#[derive(Default)]
pub(crate) struct Owners([BTreeMap<Key, GroupKey>; 2]);

impl Owners {
    pub(crate) fn slot(policy: u32) -> usize {
        usize::from(policy & policy::FALLBACK != 0)
    }

    pub(crate) fn of(&self, member: Key) -> [Option<GroupKey>; 2] {
        self.0.each_ref().map(|owners| owners.get(&member).copied())
    }

    pub(crate) fn primary(&self, member: Key) -> Option<GroupKey> {
        let [exclusive, fallback] = self.of(member);
        exclusive.or(fallback)
    }

    pub(crate) fn remove(&mut self, member: Key, policy: u32) {
        self.0[Self::slot(policy)].remove(&member);
    }

    pub(crate) fn insert(&mut self, member: Key, owner: GroupKey, policy: u32) {
        self.0[Self::slot(policy)].insert(member, owner);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Group {
    pub(crate) preferred: Key,
    pub(crate) policy: u32,
    pub(crate) members: Vec<Key>,
}

#[derive(Default)]
pub(crate) struct HeldGroup {
    pub(crate) preferred: Key,
    pub(crate) policy: u32,
    pub(crate) members: Members,
}

impl HeldGroup {
    pub(crate) fn compose(&self, preferred: Option<u32>) -> Composite {
        Composite {
            len: self.members.len(),
            preferred,
            container_entry: self.policy & policy::CONTAINER != 0,
            axis: if self.policy & policy::BOTH != 0 {
                Axis::Both
            } else if self.policy & policy::VERTICAL != 0 {
                Axis::Vertical
            } else {
                Axis::Horizontal
            },
            wrap: self.policy & policy::WRAP != 0,
            ends: self.policy & policy::ENDS != 0,
            aria_disabled_focusable: self.policy & policy::DISCOVERABLE != 0,
            unprojected: self.policy & policy::UNPROJECTED != 0,
        }
    }
}

pub(crate) enum Fact {
    Rank(Key, i64),
    Composite {
        key: Key,
        policy: u32,
        preferred: Key,
        start: usize,
        removed: usize,
        insert: Vec<Key>,
    },
    RemoveComposite(GroupKey),
}

impl Fact {
    /// One contiguous splice carries any member order change. A policy change
    /// alone sends an empty splice.
    pub(crate) fn group(key: Key, old: &[Key], new: &Group, replace: bool) -> Self {
        let new_order = new.members.as_slice();
        let start = old.iter().zip(new_order).take_while(|(a, b)| !replace && a == b).count();
        let end = old[start..]
            .iter()
            .rev()
            .zip(new_order[start..].iter().rev())
            .take_while(|(a, b)| !replace && a == b)
            .count();
        Self::Composite {
            key,
            policy: new.policy,
            preferred: new.preferred,
            start,
            removed: old.len() - start - end,
            insert: new_order[start..new_order.len() - end].to_vec(),
        }
    }
}

fn width(bytes: usize) -> Result<u32, String> {
    u32::try_from(bytes).map_err(|_| "focus extension exceeds u32; split the screen".into())
}

pub(crate) fn encode(facts: &[Fact]) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    for fact in facts {
        if output.is_empty() {
            FocusEnvelope::new(TAG, 0).write(&mut output);
        }
        match fact {
            Fact::Rank(key, value) => {
                FocusRow::new(RANK, FocusRank::BYTES as u32, *key).write(&mut output);
                FocusRank::new(*value).write(&mut output);
            }
            Fact::Composite { key, policy, preferred, start, removed, insert } => {
                let bytes = FocusComposite::BYTES + insert.len() * FocusMember::BYTES;
                FocusRow::new(COMPOSITE | policy, width(bytes)?, *key).write(&mut output);
                FocusComposite::new(*preferred, width(*start)?, width(*removed)?)
                    .write(&mut output);
                for member in insert {
                    FocusMember::new(*member).write(&mut output);
                }
            }
            Fact::RemoveComposite((key, peer)) => {
                let kind = if *peer { REMOVE_COMPOSITE | policy::PEER } else { REMOVE_COMPOSITE };
                FocusRow::new(kind, 0, *key).write(&mut output);
            }
        }
    }
    if !output.is_empty() {
        let bytes = width(output.len() - FocusEnvelope::BYTES)?;
        let mut envelope = Vec::with_capacity(FocusEnvelope::BYTES);
        FocusEnvelope::new(TAG, bytes).write(&mut envelope);
        output[..FocusEnvelope::BYTES].copy_from_slice(&envelope);
    }
    Ok(output)
}

fn malformed(reason: &str) -> String {
    format!("focus extension {reason}; republish the revision with its focus facts")
}

pub(crate) fn decode(mut input: &[u8]) -> Result<Vec<Fact>, String> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let envelope = FocusEnvelope::read(&mut input).ok_or_else(|| malformed("has no header"))?;
    if envelope.tag != TAG || envelope.bytes as usize != input.len() || input.is_empty() {
        return Err(malformed("has an invalid tag or extent"));
    }
    let mut facts = Vec::new();
    while !input.is_empty() {
        let FocusRow { kind, bytes, owner } =
            FocusRow::read(&mut input).ok_or_else(|| malformed("has a truncated row"))?;
        let (mut body, next) = input
            .split_at_checked(bytes as usize)
            .ok_or_else(|| malformed("has a truncated payload"))?;
        input = next;
        let fact = match kind & KIND {
            RANK if kind == RANK && body.len() == FocusRank::BYTES => {
                let FocusRank { value } = FocusRank::read(&mut body).unwrap();
                if value < 0 {
                    return Err(malformed("has a negative positive rank"));
                }
                Fact::Rank(owner, value)
            }
            COMPOSITE
                if kind & !(KIND | POLICY) == 0
                    && kind & (policy::VERTICAL | policy::BOTH)
                        != (policy::VERTICAL | policy::BOTH)
                    && kind & (policy::PEER | policy::FALLBACK)
                        != (policy::PEER | policy::FALLBACK) =>
            {
                let FocusComposite { preferred, start, removed } = FocusComposite::read(&mut body)
                    .ok_or_else(|| malformed("has a truncated composite"))?;
                if !body.len().is_multiple_of(FocusMember::BYTES) {
                    return Err(malformed("has a truncated composite member"));
                }
                let mut insert = Vec::with_capacity(body.len() / FocusMember::BYTES);
                while let Some(member) = FocusMember::read(&mut body) {
                    insert.push(member.key);
                }
                Fact::Composite {
                    key: owner,
                    policy: kind & POLICY,
                    preferred,
                    start: start as usize,
                    removed: removed as usize,
                    insert,
                }
            }
            REMOVE_COMPOSITE if kind & !policy::PEER == REMOVE_COMPOSITE && body.is_empty() => {
                Fact::RemoveComposite(group_key(owner, kind))
            }
            _ => return Err(malformed("has an unknown or malformed row")),
        };
        facts.push(fact);
    }
    Ok(facts)
}
