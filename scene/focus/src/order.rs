//! A balanced ordered set with ordinal reads and positions.

type Link<K> = Option<Box<Branch<K>>>;

#[derive(Default)]
pub(crate) struct Order<K>(Link<K>);

struct Branch<K> {
    key: K,
    left: Link<K>,
    right: Link<K>,
    height: i32,
    len: u32,
}

fn len<K>(tree: &Link<K>) -> u32 {
    tree.as_ref().map_or(0, |branch| branch.len)
}

fn height<K>(tree: &Link<K>) -> i32 {
    tree.as_ref().map_or(0, |branch| branch.height)
}

impl<K: Ord> Order<K> {
    pub(crate) fn len(&self) -> u32 {
        len(&self.0)
    }

    pub(crate) fn insert(&mut self, key: K) {
        self.0 = Some(insert(self.0.take(), key));
    }

    pub(crate) fn remove(&mut self, key: &K) {
        self.0 = remove(self.0.take(), key);
    }

    pub(crate) fn at(&self, mut slot: u32) -> Option<&K> {
        let mut current = self.0.as_deref();
        while let Some(branch) = current {
            let before = len(&branch.left);
            match slot.cmp(&before) {
                std::cmp::Ordering::Less => current = branch.left.as_deref(),
                std::cmp::Ordering::Equal => return Some(&branch.key),
                std::cmp::Ordering::Greater => {
                    slot -= before + 1;
                    current = branch.right.as_deref();
                }
            }
        }
        None
    }

    pub(crate) fn position(&self, key: &K) -> Option<u32> {
        let mut current = self.0.as_deref();
        let mut slot = 0;
        while let Some(branch) = current {
            let before = len(&branch.left);
            match key.cmp(&branch.key) {
                std::cmp::Ordering::Less => current = branch.left.as_deref(),
                std::cmp::Ordering::Equal => return Some(slot + before),
                std::cmp::Ordering::Greater => {
                    slot += before + 1;
                    current = branch.right.as_deref();
                }
            }
        }
        None
    }
}

impl<K> Branch<K> {
    fn recount(&mut self) {
        self.height = 1 + height(&self.left).max(height(&self.right));
        self.len = 1 + len(&self.left) + len(&self.right);
    }

    fn lean(&self) -> i32 {
        height(&self.left) - height(&self.right)
    }
}

fn left<K>(mut root: Box<Branch<K>>) -> Box<Branch<K>> {
    let mut next = root.right.take().expect("left rotation has a right branch");
    root.right = next.left.take();
    root.recount();
    next.left = Some(root);
    next.recount();
    next
}

fn right<K>(mut root: Box<Branch<K>>) -> Box<Branch<K>> {
    let mut next = root.left.take().expect("right rotation has a left branch");
    root.left = next.right.take();
    root.recount();
    next.right = Some(root);
    next.recount();
    next
}

fn rebalance<K>(mut root: Box<Branch<K>>) -> Box<Branch<K>> {
    root.recount();
    match root.lean() {
        n if n > 1 => {
            if root.left.as_ref().is_some_and(|branch| branch.lean() < 0) {
                root.left = root.left.take().map(left);
            }
            right(root)
        }
        n if n < -1 => {
            if root.right.as_ref().is_some_and(|branch| branch.lean() > 0) {
                root.right = root.right.take().map(right);
            }
            left(root)
        }
        _ => root,
    }
}

fn insert<K: Ord>(tree: Link<K>, key: K) -> Box<Branch<K>> {
    let Some(mut branch) = tree else {
        return Box::new(Branch { key, left: None, right: None, height: 1, len: 1 });
    };
    match key.cmp(&branch.key) {
        std::cmp::Ordering::Less => branch.left = Some(insert(branch.left.take(), key)),
        std::cmp::Ordering::Equal => return branch,
        std::cmp::Ordering::Greater => branch.right = Some(insert(branch.right.take(), key)),
    }
    rebalance(branch)
}

fn take_first<K>(mut branch: Box<Branch<K>>) -> (K, Link<K>) {
    let Some(left) = branch.left.take() else { return (branch.key, branch.right) };
    let (first, remainder) = take_first(left);
    branch.left = remainder;
    (first, Some(rebalance(branch)))
}

fn remove<K: Ord>(tree: Link<K>, key: &K) -> Link<K> {
    let mut branch = tree?;
    match key.cmp(&branch.key) {
        std::cmp::Ordering::Less => branch.left = remove(branch.left.take(), key),
        std::cmp::Ordering::Greater => branch.right = remove(branch.right.take(), key),
        std::cmp::Ordering::Equal => {
            let Some(right) = branch.right.take() else { return branch.left };
            (branch.key, branch.right) = take_first(right);
        }
    }
    Some(rebalance(branch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn check(branch: &Link<u32>) {
        if let Some(branch) = branch {
            assert!(branch.lean().abs() <= 1);
            assert_eq!(branch.len, len(&branch.left) + len(&branch.right) + 1);
            assert_eq!(branch.height, height(&branch.left).max(height(&branch.right)) + 1);
            check(&branch.left);
            check(&branch.right);
        }
    }

    #[test]
    fn ordinal_reads_and_positions_agree_after_mixed_edits() {
        let mut tree = Order::default();
        let mut expected = BTreeSet::new();
        for seed in 0..8 {
            for step in 0..512 {
                let key = (step * 79 + seed * 17) % 257;
                if (step + seed) % 3 == 0 {
                    tree.remove(&key);
                    expected.remove(&key);
                } else {
                    tree.insert(key);
                    expected.insert(key);
                }
                check(&tree.0);
                assert_eq!(tree.len() as usize, expected.len());
                for (slot, key) in expected.iter().enumerate() {
                    assert_eq!(tree.at(slot as u32), Some(key));
                    assert_eq!(tree.position(key), Some(slot as u32));
                }
            }
        }
    }
}
