//! Former positions use the old reading order and the new tree's membership.

use super::{Kernel, ViewId};
use std::collections::{BTreeMap, BTreeSet};

/// A cut before a surviving child, or after all the parent's children.
#[derive(Clone, Copy, Debug)]
pub struct FocusGap<K> {
    /// The surviving structural parent.
    pub parent: K,
    /// The current anchor in that parent, if one survived.
    pub successor: Option<K>,
}

/// A structural fact reader for the tree prior to publication.
pub trait FormerFocusTree {
    /// The caller's generation-checked identity.
    type Key: Copy + Ord;
    /// Parent and child ordinal in the former tree.
    fn position(&self, key: Self::Key) -> Option<(Self::Key, usize)>;
    /// The former child ids in reading order.
    fn children(&self, parent: Self::Key) -> &[ViewId];
}

/// Resolve former positions against the settled revision. A same-id
/// replacement can anchor a gap within the same parent.
pub fn resolve_focus_gaps<T: FormerFocusTree>(
    old: &T,
    held: &BTreeMap<T::Key, FocusGap<T::Key>>,
    gone: impl IntoIterator<Item = T::Key>,
    exists: impl Fn(T::Key) -> bool,
    successor: impl Fn(ViewId, T::Key) -> Option<T::Key>,
    mut read: impl FnMut(bool),
) -> BTreeMap<T::Key, FocusGap<T::Key>> {
    let mut highest = BTreeMap::new();
    for key in gone {
        let mut visited = Vec::new();
        let mut current = key;
        let position = loop {
            if let Some(&found) = highest.get(&current) {
                break found;
            }
            read(true);
            visited.push(current);
            let Some(position) = old.position(current) else {
                break None;
            };
            if exists(position.0) {
                break Some(position);
            }
            current = position.0;
        };
        highest.extend(visited.into_iter().map(|key| (key, position)));
    }
    let mut old_slots = BTreeMap::<T::Key, BTreeMap<usize, Vec<T::Key>>>::new();
    for (&key, &position) in &highest {
        if let Some((parent, slot)) = position {
            old_slots
                .entry(parent)
                .or_default()
                .entry(slot)
                .or_default()
                .push(key);
        }
    }

    let mut gaps = BTreeMap::new();
    // Index by the removed key so this work stays in the focus link unit.
    let mut lifted = BTreeMap::new();
    for (&key, &gap) in held {
        if exists(key) || highest.contains_key(&key) {
            continue;
        }
        if !exists(gap.parent) {
            lifted.insert(key, gap.parent);
        } else if let Some((parent, slot)) = gap.successor.and_then(|anchor| old.position(anchor)) {
            old_slots
                .entry(parent)
                .or_default()
                .entry(slot)
                .or_default()
                .push(key);
        } else {
            gaps.insert(
                key,
                FocusGap {
                    parent: gap.parent,
                    successor: None,
                },
            );
        }
    }
    for (parent, slots) in old_slots {
        let children = old.children(parent);
        let (mut cursor, mut anchor) = (0, None);
        for (slot, keys) in slots {
            if anchor.is_none_or(|(prior, _)| prior < slot) {
                cursor = cursor.max(slot);
                anchor = children[cursor..].iter().find_map(|&id| {
                    let old = cursor;
                    cursor += 1;
                    read(false);
                    successor(id, parent).map(|next| (old, next))
                });
            }
            let successor = anchor.map(|(_, key)| key);
            gaps.extend(
                keys.into_iter()
                    .map(|key| (key, FocusGap { parent, successor })),
            );
        }
    }

    for (key, parent) in lifted {
        if let Some(gap) = gaps.get(&parent).copied() {
            gaps.insert(key, gap);
        }
    }
    gaps
}

/// A view and its allocation generation.
pub type FocusIdentity = (ViewId, u32);

/// The live kernel's former positions across publications.
#[derive(Default)]
pub struct FocusHistory {
    root: Option<FocusIdentity>,
    nodes: BTreeMap<FocusIdentity, Past>,
    gaps: BTreeMap<FocusIdentity, FocusGap<FocusIdentity>>,
}

struct Past {
    id: ViewId,
    position: Option<(FocusIdentity, usize)>,
    children: Vec<ViewId>,
}

impl FormerFocusTree for FocusHistory {
    type Key = FocusIdentity;

    fn position(&self, key: FocusIdentity) -> Option<(FocusIdentity, usize)> {
        self.nodes.get(&key)?.position
    }

    fn children(&self, parent: FocusIdentity) -> &[ViewId] {
        &self.nodes[&parent].children
    }
}

impl FocusHistory {
    /// Read the settled topology at one publication. Changing active scope
    /// retires its former positions.
    pub fn publish(&mut self, kernel: &Kernel, root: ViewId) {
        let selected = kernel.node(root).map(|node| (node.id, node.key.generation));
        let mut nodes = BTreeMap::new();
        for id in kernel.preorder_where(&kernel.roots(), |_, _| true) {
            let node = kernel.node(id).expect("preorder names a mounted node");
            if node.is_inline_run() {
                continue;
            }
            let position = node.parent.and_then(|p| kernel.node(p)).map(|parent| {
                let slot = if parent.node_type == crate::NodeType::Text {
                    parent
                        .child_nodes()
                        .take_while(|child| child.id != id)
                        .filter(|child| !child.is_inline_run())
                        .count()
                } else {
                    kernel.arena().child_index(node.slot)
                };
                ((parent.id, parent.key.generation), slot)
            });
            nodes.insert(
                (id, node.key.generation),
                Past {
                    id,
                    position,
                    children: node
                        .child_nodes()
                        .filter(|child| !child.is_inline_run())
                        .map(|child| child.id)
                        .collect(),
                },
            );
        }
        if selected == self.root {
            let gone: BTreeSet<_> = self
                .nodes
                .keys()
                .copied()
                .filter(|key| !nodes.contains_key(key))
                .collect();
            self.gaps = resolve_focus_gaps(
                self,
                &self.gaps,
                gone,
                |key| nodes.contains_key(&key),
                |id, parent| {
                    let node = kernel.node(id)?;
                    let key = (node.id, node.key.generation);
                    let entry = nodes.get(&key)?;
                    (entry.position?.0 == parent).then_some(key)
                },
                |_| {},
            );
        } else {
            self.gaps.clear();
        }
        self.nodes = nodes;
        self.root = selected;
    }

    /// The current locations of the retained former positions.
    pub fn gaps(
        &self,
    ) -> impl Iterator<Item = (FocusIdentity, ViewId, Option<ViewId>, usize)> + '_ {
        self.gaps.iter().map(|(&key, gap)| {
            let parent = &self.nodes[&gap.parent];
            let next = gap.successor.map(|anchor| &self.nodes[&anchor]);
            let slot = next
                .and_then(|anchor| anchor.position)
                .map_or(parent.children.len(), |(_, slot)| slot);
            (key, parent.id, next.map(|node| node.id), slot)
        })
    }

    /// Retire the former positions after an accepted keyboard landing.
    pub fn accepted_focus(&mut self) {
        self.gaps.clear();
    }
}
