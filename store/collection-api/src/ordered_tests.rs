use super::Map;
use std::cell::Cell;
use std::cmp::Ordering;
use std::ops::Bound::{Excluded, Included, Unbounded};

#[test]
fn ordered_edits_and_ranges_agree_with_a_tree() {
    let mut map = Map::new();
    let mut tree = std::collections::BTreeMap::new();
    for n in 0..1024 {
        let key = [(n * 89 % 257) as u16, (n * 37 % 17) as u16];
        assert_eq!(map.insert(key, n), tree.insert(key, n));
        if n % 3 == 0 {
            let other = [key[0], key[1] + 1];
            assert_eq!(map.remove(&other), tree.remove(&other));
        }
    }
    map.retain(|key, _| key[0] % 2 == 0);
    tree.retain(|key, _| key[0] % 2 == 0);
    for lo in [0, 30, 257] {
        for hi in [lo + 1, 258] {
            let start = [lo, 0];
            let end = [hi, 16];
            for bounds in [
                (Unbounded, Included(&end)),
                (Included(&start), Excluded(&end)),
                (Excluded(&start), Unbounded),
            ] {
                assert!(map.range(bounds).eq(tree.range::<[u16; 2], _>(bounds)));
                assert!(map
                    .range(bounds)
                    .rev()
                    .eq(tree.range::<[u16; 2], _>(bounds).rev()));
            }
        }
    }
    assert!(map.into_iter().eq(tree));
}

#[derive(Eq)]
struct Key<'a> {
    value: usize,
    compares: &'a Cell<usize>,
}

impl PartialEq for Key<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Ord for Key<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.compares.set(self.compares.get() + 1);
        self.value.cmp(&other.value)
    }
}

impl PartialOrd for Key<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn search_cost(size: usize, seed: bool) -> Result<(), usize> {
    let compares = Cell::new(0);
    let key = |value| Key {
        value,
        compares: &compares,
    };
    let map: Map<Key<'_>, usize> = (0..size).map(|n| (key(n * 2), n)).collect();
    let start = std::time::Instant::now();
    compares.set(0);
    let get = |needle| {
        if seed {
            map.iter().find_map(|(candidate, value)| {
                (candidate.cmp(&needle) == Ordering::Equal).then_some(value)
            })
        } else {
            map.get(&needle)
        }
    };
    for n in [1, size / 2, size - 2] {
        assert_eq!(get(key(n * 2)), Some(&n));
        assert_eq!(get(key(n * 2 + 1)), None);
        let low = key(n * 2);
        let high = key(n * 2 + 4);
        assert_eq!(map.range((Included(&low), Excluded(&high))).count(), 2);
    }
    let count = compares.get();
    println!(
        "ordered lookup and range {size}/{seed}: {count} comparisons, {:?}",
        start.elapsed()
    );
    let bound = 12 * (size.ilog2() as usize + 3);
    if count > bound {
        Err(count)
    } else {
        Ok(())
    }
}

#[test]
fn search_cost_is_logarithmic() {
    for size in [64, 512, 4096] {
        assert_eq!(search_cost(size, false), Ok(()));
    }
}

#[test]
fn seeded_search_refuses_retained_work() {
    for size in [64, 512, 4096] {
        assert!(search_cost(size, true).is_err());
    }
}

fn edit_cost(size: usize, seed: bool) -> Result<(), usize> {
    use super::LEAF_CAP;

    let mut map: Map<_, _> = (0..size).map(|n| (n * 2, n)).collect();
    if seed {
        map.first
            .extend(std::mem::take(&mut map.rest).into_iter().flatten());
    }
    let start = std::time::Instant::now();
    map.moved = 0;
    map.leaf_moves = 0;
    let leaves = map.rest.len() + 1;
    // Insert between existing keys, then remove the same entries to restore the set.
    let patch = [1, size / 3, size / 2, size - 2].map(|n| n * 2 + 1);
    for key in patch {
        assert_eq!(map.insert(key, key), None);
    }
    for key in patch {
        assert_eq!(map.remove(&key), Some(key));
    }
    assert_eq!(map.len(), size);
    let moved = map.moved;
    println!(
        "ordered middle edits {size}/{seed}: {moved} entry moves, {} leaf moves, {:?}",
        map.leaf_moves,
        start.elapsed()
    );
    assert!(map.leaf_moves <= patch.len() * 3 * (leaves + patch.len()));
    let bound = patch.len() * (2 * LEAF_CAP + LEAF_CAP - 1);
    if moved > bound {
        Err(moved)
    } else {
        Ok(())
    }
}

#[test]
fn middle_edits_move_at_most_one_leaf_per_shift() {
    for size in [64, 512, 4096] {
        assert_eq!(edit_cost(size, false), Ok(()));
    }
}

#[test]
fn seeded_unsplit_leaf_exceeds_the_move_bound() {
    for size in [512, 4096] {
        let count = edit_cost(size, true).unwrap_err();
        assert!(count >= size);
    }
}
