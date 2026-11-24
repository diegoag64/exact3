//! Member positions follow the order tree. A splice leaves its retained members in place.
use crate::Key;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Member {
    parent: Option<Key>,
    children: [Option<Key>; 2],
    height: i32,
    len: u32,
}

#[derive(Default)]
pub(crate) struct Members {
    root: Option<Key>,
    nodes: BTreeMap<Key, Member>,
}

impl Members {
    pub(crate) fn len(&self) -> u32 {
        self.count(self.root)
    }

    fn count(&self, key: Option<Key>) -> u32 {
        key.map_or(0, |key| self.nodes[&key].len)
    }

    fn height(&self, key: Option<Key>) -> i32 {
        key.map_or(0, |key| self.nodes[&key].height)
    }

    pub(crate) fn at(&self, mut slot: u32) -> Option<Key> {
        let mut next = self.root;
        while let Some(key) = next {
            let [left, right] = self.nodes[&key].children;
            let prefix = self.count(left);
            if slot == prefix {
                return Some(key);
            }
            next = if slot < prefix {
                left
            } else {
                slot -= prefix + 1;
                right
            };
        }
        None
    }

    pub(crate) fn position(&self, mut key: Key) -> Option<u32> {
        let node = self.nodes.get(&key)?;
        let mut slot = self.count(node.children[0]);
        while let Some(parent) = self.nodes[&key].parent {
            let [left, right] = self.nodes[&parent].children;
            if right == Some(key) {
                slot += self.count(left) + 1;
            }
            key = parent;
        }
        Some(slot)
    }

    pub(crate) fn insert(&mut self, mut slot: u32, key: Key) {
        debug_assert!(slot <= self.len() && !self.nodes.contains_key(&key));
        let mut next = self.root;
        let mut parent = None;
        let mut side = 0;
        while let Some(at) = next {
            let children = self.nodes[&at].children;
            let before = self.count(children[0]);
            side = usize::from(slot > before);
            if side == 1 {
                slot -= before + 1;
            }
            parent = Some(at);
            next = children[side];
        }
        self.nodes.insert(key, Member { parent, children: [None; 2], height: 1, len: 1 });
        self.link(parent, side, Some(key));
        self.balance(parent);
    }

    pub(crate) fn remove(&mut self, key: Key) {
        let member = self.nodes[&key];
        let repair = if let [Some(left), Some(right)] = member.children {
            let mut successor = right;
            while let Some(first) = self.nodes[&successor].children[0] {
                successor = first;
            }
            let parent = self.nodes[&successor].parent;
            if successor != right {
                self.replace(successor, self.nodes[&successor].children[1]);
                self.link(Some(successor), 1, Some(right));
            }
            self.replace(key, Some(successor));
            self.link(Some(successor), 0, Some(left));
            if successor == right {
                Some(successor)
            } else {
                parent
            }
        } else {
            self.replace(key, member.children[0].or(member.children[1]));
            member.parent
        };
        self.nodes.remove(&key);
        self.balance(repair);
    }

    pub(crate) fn keys(&self) -> Vec<Key> {
        let mut keys = Vec::with_capacity(self.len() as usize);
        let mut pending = vec![];
        let mut at = self.root;
        loop {
            while let Some(key) = at {
                pending.push(key);
                at = self.nodes[&key].children[0];
            }
            let Some(key) = pending.pop() else { return keys };
            keys.push(key);
            at = self.nodes[&key].children[1];
        }
    }

    fn link(&mut self, parent: Option<Key>, side: usize, child: Option<Key>) {
        if let Some(parent) = parent {
            self.nodes.get_mut(&parent).unwrap().children[side] = child;
        } else {
            self.root = child;
        }
        if let Some(child) = child {
            self.nodes.get_mut(&child).unwrap().parent = parent;
        }
    }

    fn replace(&mut self, old: Key, next: Option<Key>) {
        let parent = self.nodes[&old].parent;
        let right = parent.is_some_and(|parent| self.nodes[&parent].children[1] == Some(old));
        self.link(parent, usize::from(right), next);
    }

    fn recount(&mut self, key: Key) {
        let [left, right] = self.nodes[&key].children;
        let len = 1 + self.count(left) + self.count(right);
        let height = 1 + self.height(left).max(self.height(right));
        let node = self.nodes.get_mut(&key).unwrap();
        (node.len, node.height) = (len, height);
    }

    fn lean(&self, key: Key) -> i32 {
        let [left, right] = self.nodes[&key].children;
        self.height(left) - self.height(right)
    }

    fn rotate(&mut self, key: Key, side: usize) -> Key {
        let next = self.nodes[&key].children[side].unwrap();
        let inner = self.nodes[&next].children[1 - side];
        self.replace(key, Some(next));
        self.link(Some(key), side, inner);
        self.link(Some(next), 1 - side, Some(key));
        self.recount(key);
        self.recount(next);
        next
    }

    fn balance(&mut self, mut at: Option<Key>) {
        while let Some(mut key) = at {
            self.recount(key);
            let lean = self.lean(key);
            if lean.abs() > 1 {
                let side = usize::from(lean < 0);
                let child = self.nodes[&key].children[side].unwrap();
                if self.lean(child) * lean < 0 {
                    self.rotate(child, 1 - side);
                }
                key = self.rotate(key, side);
            }
            at = self.nodes[&key].parent;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Members;

    #[test]
    fn rank_and_position_agree_with_insertions_and_removals() {
        let mut expected = Vec::new();
        let mut members = Members::default();
        let mut random = 1u64;
        for key in 1..=2048 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            let remove = key % 3 == 0;
            let slot = ((random >> 32) as usize) % (expected.len() + usize::from(!remove));
            if remove {
                members.remove(expected.remove(slot));
            } else {
                expected.insert(slot, key);
                members.insert(slot as u32, key);
            }
            assert_eq!(members.len() as usize, expected.len());
            if key % 16 == 0 {
                assert_eq!(members.keys(), expected);
                for (slot, &key) in expected.iter().enumerate() {
                    assert_eq!(members.at(slot as u32), Some(key));
                    assert_eq!(members.position(key), Some(slot as u32));
                }
            }
        }
    }
}
