#[cfg(debug_assertions)]
use exact_game_data::IndexFault;
use exact_game_data::{
    shared_sort_by_with, OrderedMap, OrderedSet, SortFault, SortScratch, SortedMap,
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn sorted_map_keeps_bounded_entries_in_key_order() {
    let mut map = SortedMap::new();
    assert_eq!(map.insert(7, "seven"), None);
    assert_eq!(map.insert(2, "two"), None);
    assert_eq!(map.insert(5, "five"), None);
    assert_eq!(map.insert(5, "FIVE"), Some("five"));
    assert_eq!(map.get(&5), Some(&"FIVE"));
    assert_eq!(map.remove(&2), Some("two"));
    assert_eq!(map.iter().map(|(key, _)| *key).collect::<Vec<_>>(), [5, 7]);
}

#[cfg(debug_assertions)]
fn ordered_law(fault: IndexFault) -> Result<Vec<(u32, u64)>, String> {
    let mut readings = Vec::new();
    for n in [1_000u32, 64_000] {
        let mut map = OrderedMap::new();
        map.set_fault(fault);
        for key in (0..n).map(|key| key.wrapping_mul(37) % n) {
            map.insert(key, key + 1);
        }
        map.reset_comparisons();
        for key in [0, n / 2, n - 1] {
            if map.get(&key) != Some(&(key + 1)) {
                return Err(format!("N = {n}: lookup lost {key}"));
            }
        }
        let comparisons = map.comparisons();
        let bound = 3 * (u32::BITS - n.leading_zeros()) as u64;
        if comparisons > bound {
            return Err(format!("N = {n}: {comparisons} comparisons exceed {bound}"));
        }
        readings.push((n, comparisons));
    }
    Ok(readings)
}

#[cfg(debug_assertions)]
#[test]
fn ordered_map_lookups_are_logarithmic_at_one_thousand_and_sixty_four_thousand() {
    ordered_law(IndexFault::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_linear_index_is_refused_by_the_same_acceptance() {
    let error = ordered_law(IndexFault::Linear).unwrap_err();
    assert!(error.contains("comparisons exceed"), "{error}");
}

#[cfg(debug_assertions)]
#[test]
fn range_lower_bound_and_predecessor_each_descend_once() {
    for n in [1_000u32, 64_000] {
        let mut map = OrderedMap::new();
        for key in 0..n {
            for part in 0..7 {
                map.insert((key, part), key);
            }
        }
        map.reset_comparisons();
        assert_eq!(
            map.lower_bound(&(n / 2, 0)).map(|(k, _)| *k),
            Some((n / 2, 0))
        );
        assert_eq!(
            map.predecessor(&(n / 2, 0)).map(|(k, _)| *k),
            Some((n / 2 - 1, 6))
        );
        let ranged = map
            .range(&(n / 2, 0)..&(n / 2 + 1, 0))
            .map(|(key, _)| *key)
            .collect::<Vec<_>>();
        assert_eq!(ranged, (0..7).map(|part| (n / 2, part)).collect::<Vec<_>>());
        let entries = n * 7;
        let bound = 3 * (u32::BITS - entries.leading_zeros()) as u64 + 7;
        assert!(
            map.comparisons() <= bound,
            "N = {n}: {} comparisons exceed {bound}",
            map.comparisons()
        );
    }
}

fn sort_law(fault: SortFault) -> Result<(), String> {
    let mut scratch = SortScratch::new();
    scratch.set_fault(fault);
    let mut values = [(2, 'a'), (1, 'b'), (2, 'c'), (1, 'd')];
    shared_sort_by_with(&mut values, &mut scratch, |a, b| a.0.cmp(&b.0));
    let expected = [(1, 'b'), (1, 'd'), (2, 'a'), (2, 'c')];
    (values == expected)
        .then_some(())
        .ok_or_else(|| format!("shared sort produced {values:?}, expected {expected:?}"))
}

#[test]
fn shared_sort_keeps_equal_values_in_their_original_order() {
    sort_law(SortFault::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unstable_shared_sort_is_refused_by_the_same_acceptance() {
    assert!(sort_law(SortFault::ReverseEqual).is_err());
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum OwnerKey {
    World,
    Entity(u32),
    View(u32),
}

trait MixedKey: Clone + Ord + std::fmt::Debug {
    fn from_word(word: u64) -> Self;
}
impl MixedKey for u32 {
    fn from_word(word: u64) -> Self {
        word as u32
    }
}
impl MixedKey for i32 {
    fn from_word(word: u64) -> Self {
        word as i32 - 128
    }
}
impl MixedKey for u64 {
    fn from_word(word: u64) -> Self {
        word
    }
}
impl MixedKey for String {
    fn from_word(word: u64) -> Self {
        format!("action-{word:03}")
    }
}
impl MixedKey for (u64, u32) {
    fn from_word(word: u64) -> Self {
        (word / 11, word as u32 % 11)
    }
}
impl MixedKey for OwnerKey {
    fn from_word(word: u64) -> Self {
        match word % 3 {
            0 => Self::World,
            1 => Self::Entity(word as u32 / 3),
            _ => Self::View(word as u32 / 3),
        }
    }
}

fn differential<K: MixedKey>(state: &mut u64, operations: usize) {
    let mut actual = OrderedMap::<K, u64>::new();
    let mut expected = BTreeMap::<K, u64>::new();
    let mut actual_set = OrderedSet::<K>::new();
    let mut expected_set = BTreeSet::<K>::new();
    for step in 0..operations {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let word = (*state >> 24) & 255;
        let key = K::from_word(word);
        match *state as u8 % 10 {
            0 | 1 => {
                assert_eq!(
                    actual.insert(key.clone(), *state),
                    expected.insert(key.clone(), *state)
                );
                assert_eq!(actual_set.insert(key.clone()), expected_set.insert(key));
            }
            2 => {
                assert_eq!(actual.remove(&key), expected.remove(&key));
                assert_eq!(actual_set.remove(&key), expected_set.remove(&key));
            }
            3 => {
                assert_eq!(actual.get(&key), expected.get(&key));
                assert_eq!(actual_set.contains(&key), expected_set.contains(&key));
            }
            4 => {
                assert_eq!(actual.iter().next(), expected.iter().next());
                assert_eq!(actual_set.iter().next(), expected_set.iter().next());
            }
            5 => {
                assert_eq!(
                    actual.lower_bound(&key),
                    expected.range(key.clone()..).next()
                );
                assert_eq!(
                    actual_set.range_from(&key).next(),
                    expected_set.range(key..).next()
                );
            }
            6 => {
                assert_eq!(
                    actual.predecessor(&key),
                    expected.range(..key.clone()).next_back()
                );
                assert_eq!(
                    actual_set.predecessor(&key),
                    expected_set.range(..key).next_back()
                );
            }
            7 => {
                let high = K::from_word((word + 17).min(255));
                let (low, high) = if key <= high {
                    (key, high)
                } else {
                    (high, key)
                };
                assert_eq!(
                    actual.range(&low..&high).collect::<Vec<_>>(),
                    expected
                        .range(low.clone()..high.clone())
                        .collect::<Vec<_>>()
                );
                assert_eq!(
                    actual_set.range(&low..&high).collect::<Vec<_>>(),
                    expected_set
                        .range(low.clone()..high.clone())
                        .collect::<Vec<_>>()
                );
            }
            8 if step % 97 == 0 => {
                let drained_actual = actual.drain().collect::<Vec<_>>();
                let drained_expected = std::mem::take(&mut expected)
                    .into_iter()
                    .collect::<Vec<_>>();
                assert_eq!(drained_actual, drained_expected);
                for (key, value) in drained_actual {
                    actual.insert(key.clone(), value);
                    expected.insert(key, value);
                }
                let drained_actual = actual_set.drain().collect::<Vec<_>>();
                let drained_expected = std::mem::take(&mut expected_set)
                    .into_iter()
                    .collect::<Vec<_>>();
                assert_eq!(drained_actual, drained_expected);
                for key in drained_actual {
                    actual_set.insert(key.clone());
                    expected_set.insert(key);
                }
            }
            _ => assert_eq!(
                actual_set.iter().collect::<Vec<_>>(),
                expected_set.iter().collect::<Vec<_>>()
            ),
        }
        assert_eq!(
            actual.iter().collect::<Vec<_>>(),
            expected.iter().collect::<Vec<_>>()
        );
        assert_eq!(
            actual_set.iter().collect::<Vec<_>>(),
            expected_set.iter().collect::<Vec<_>>()
        );
    }
}

#[test]
fn one_hundred_thousand_mixed_operations_match_standard_ordered_collections() {
    let mut state = 0x243f_6a88_85a3_08d3;
    differential::<u32>(&mut state, 16_667);
    differential::<i32>(&mut state, 16_667);
    differential::<u64>(&mut state, 16_667);
    differential::<String>(&mut state, 16_667);
    differential::<(u64, u32)>(&mut state, 16_666);
    differential::<OwnerKey>(&mut state, 16_666);
}
