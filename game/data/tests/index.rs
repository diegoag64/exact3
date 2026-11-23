#[cfg(debug_assertions)]
use exact_game_data::IndexFault;
use exact_game_data::{
    shared_sort_by_key_with, shared_sort_by_with, KeyMap, KeySet, OrderedMap, OrderedSet, PackKey,
    SortFault, SortScratch, SortedMap,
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

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(align(32))]
struct Aligned32(u32, String);

struct Tracked {
    id: u32,
    live: std::rc::Rc<core::cell::Cell<usize>>,
}
impl Tracked {
    fn new(id: u32, live: &std::rc::Rc<core::cell::Cell<usize>>) -> Self {
        live.set(live.get() + 1);
        Self {
            id,
            live: live.clone(),
        }
    }
}
impl Drop for Tracked {
    fn drop(&mut self) {
        self.live.set(self.live.get() - 1);
    }
}

#[test]
fn byte_backed_collections_handle_zst_high_alignment_drops_and_unwind() {
    // ZST keys and values across both maps, sets, and shared sort.
    let mut z_ord = OrderedMap::<(), ()>::new();
    assert_eq!(z_ord.insert((), ()), None);
    assert_eq!(z_ord.insert((), ()), Some(()));
    assert_eq!(z_ord.remove(&()), Some(()));
    let mut z_sorted = SortedMap::<(), ()>::new();
    assert_eq!(z_sorted.insert((), ()), None);
    assert_eq!(z_sorted.insert((), ()), Some(()));
    z_sorted.retain(|_, _| false);
    assert!(z_sorted.is_empty());
    let mut z_slice = [(), (), ()];
    let mut scratch = SortScratch::new();
    shared_sort_by_with(&mut z_slice, &mut scratch, |a, b| a.cmp(b));

    // Over-aligned key/value pairs and non-Copy drop tracking across every operation.
    let live = std::rc::Rc::new(core::cell::Cell::new(0usize));
    {
        let mut ord = OrderedMap::<Aligned32, Tracked>::new();
        let mut sorted = SortedMap::<Aligned32, Tracked>::new();
        for i in 0..24u32 {
            let k = Aligned32((i * 7) % 16, format!("k{i}"));
            let _ = ord.insert(k.clone(), Tracked::new(i, &live));
            let _ = sorted.insert(k, Tracked::new(i, &live));
        }
        for i in (0..16u32).step_by(3) {
            let probe = Aligned32(i, format!("k{i}"));
            let _ = ord.remove(&probe);
            let _ = sorted.remove(&probe);
        }
        sorted.retain(|k, v| (k.0 + v.id) % 2 == 0);
        let drained = ord.drain().collect::<Vec<_>>();
        assert!(!drained.is_empty());
        drop(drained);
    }
    assert_eq!(live.get(), 0, "every tracked value must drop exactly once");

    // Panic unwind during SortedMap::retain must drop remaining entries without double-drop or leak.
    let mut sorted = SortedMap::<u32, Tracked>::new();
    for i in 0..10u32 {
        sorted.insert(i, Tracked::new(i, &live));
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sorted.retain(|k, _| {
            assert!(*k != 5, "seeded panic in retain");
            *k % 2 == 0
        });
    }));
    assert!(result.is_err());
    drop(sorted);
    assert_eq!(live.get(), 0, "unwind in retain must leave no leaks");

    // Small mixed differential under Miri speed budget.
    let mut state = 0x9e37_79b9_7f4a_7c15;
    differential::<String>(&mut state, 160);
    differential::<OwnerKey>(&mut state, 160);
}

fn assert_pack_order<K: PackKey + std::fmt::Debug>(sorted: &[K]) {
    for pair in sorted.windows(2) {
        assert!(pair[0] < pair[1], "test keys must be ascending: {pair:?}");
        assert!(
            pair[0].pack() < pair[1].pack(),
            "packed order broke for {pair:?}: {} vs {}",
            pair[0].pack(),
            pair[1].pack()
        );
    }
    for &key in sorted {
        assert_eq!(
            K::unpack(key.pack()),
            key,
            "pack roundtrip failed for {key:?}"
        );
    }
}

#[test]
fn pack_key_preserves_order_and_roundtrips() {
    assert_pack_order(&[0u32, 1, 7, u32::MAX / 2, u32::MAX]);
    assert_pack_order(&[i32::MIN, i32::MIN + 1, -1, 0, 1, i32::MAX - 1, i32::MAX]);
    assert_pack_order(&[0u64, 1, 1 << 32, u64::MAX - 1, u64::MAX]);
    assert_pack_order(&[i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX]);
    assert_pack_order(&[
        [0u8, 0, 0, 0],
        [0, 0, 0, 1],
        [0, 1, 0, 0],
        [255, 255, 255, 255],
    ]);
    assert_pack_order(&[(0u32, 0u32), (0, u32::MAX), (1, 0), (u32::MAX, u32::MAX)]);
    assert_pack_order(&[[0u32, 0], [0, 1], [1, 0], [u32::MAX, u32::MAX]]);
    assert_pack_order(&[None, Some(0u32), Some(1), Some(u32::MAX)]);
}

fn differential_packed<K: PackKey + MixedKey>(state: &mut u64, operations: usize) {
    let mut actual = KeyMap::<K, u64>::new();
    let mut expected = BTreeMap::<K, u64>::new();
    let mut actual_set = KeySet::<K>::new();
    let mut expected_set = BTreeSet::<K>::new();
    for step in 0..operations {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let key = K::from_word((*state >> 24) & 255);
        match *state as u8 % 10 {
            0 => {
                assert_eq!(actual.insert(key, *state), expected.insert(key, *state));
                assert_eq!(actual_set.insert(key), expected_set.insert(key));
            }
            1 => {
                actual.set(key, *state);
                expected.insert(key, *state);
                assert_eq!(actual_set.insert(key), expected_set.insert(key));
            }
            2 => {
                assert_eq!(actual.remove(key), expected.remove(&key));
                assert_eq!(actual_set.remove(key), expected_set.remove(&key));
            }
            3 => {
                actual.erase(key);
                expected.remove(&key);
                assert_eq!(actual_set.contains(key), expected_set.contains(&key));
            }
            4 => {
                assert_eq!(actual.get(key), expected.get(&key));
                if let Some(v) = actual.get_mut(key) {
                    *v = v.wrapping_add(1);
                }
                if let Some(v) = expected.get_mut(&key) {
                    *v = v.wrapping_add(1);
                }
            }
            5 => {
                assert_eq!(
                    actual.lower_bound(key).map(|(k, v)| (k, *v)),
                    expected.range(key..).next().map(|(k, v)| (*k, *v))
                );
                assert_eq!(actual_set.pop_first(), expected_set.pop_first());
            }
            6 => {
                assert_eq!(
                    actual.predecessor(key).map(|(k, v)| (k, *v)),
                    expected.range(..key).next_back().map(|(k, v)| (*k, *v))
                );
                assert_eq!(
                    actual.first_key_value().map(|(k, v)| (k, *v)),
                    expected.first_key_value().map(|(k, v)| (*k, *v))
                );
            }
            7 if step % 31 == 0 => {
                let mask = *state & 3;
                actual.retain(|_, v| (*v & 3) != mask);
                expected.retain(|_, v| (*v & 3) != mask);
                actual_set.retain(|k| (k.pack() & 3) != mask);
                expected_set.retain(|k| (k.pack() & 3) != mask);
            }
            8 if step % 67 == 0 => {
                actual.for_each_mut(|_, v| *v = v.wrapping_add(3));
                for v in expected.values_mut() {
                    *v = v.wrapping_add(3);
                }
            }
            9 if step % 199 == 0 => {
                actual.clear();
                expected.clear();
                actual_set.clear();
                expected_set.clear();
            }
            _ => {
                assert_eq!(actual.len(), expected.len());
                assert_eq!(actual_set.len(), expected_set.len());
            }
        }
        assert_eq!(
            actual.iter().map(|(k, v)| (k, *v)).collect::<Vec<_>>(),
            expected.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>()
        );
        assert_eq!(
            actual_set.iter().collect::<Vec<_>>(),
            expected_set.iter().copied().collect::<Vec<_>>()
        );
    }
}

#[test]
fn packed_key_collections_and_values_mut_match_standard_ordered_collections() {
    let mut state = 0x517c_c1b7_2722_0a95;
    differential_packed::<u32>(&mut state, 2_000);
    differential_packed::<i32>(&mut state, 2_000);
    differential_packed::<u64>(&mut state, 2_000);

    // values_mut must visit in ascending key order and leave tree slots valid for subsequent ops.
    let mut map = OrderedMap::<u32, u32>::new();
    for k in [30, 10, 40, 20, 50] {
        map.insert(k, k);
    }
    let mut visited = Vec::new();
    for v in map.values_mut() {
        visited.push(*v);
        *v += 1;
    }
    assert_eq!(visited, [10, 20, 30, 40, 50]);
    assert_eq!(map.remove(&20), Some(21));
    assert_eq!(map.insert(25, 26), None);
    assert_eq!(
        map.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(),
        [(10, 11), (25, 26), (30, 31), (40, 41), (50, 51)]
    );
}

#[test]
fn key_map_handles_drops_and_retain_unwind() {
    let live = std::rc::Rc::new(core::cell::Cell::new(0usize));
    {
        let mut map = KeyMap::<i32, Tracked>::new();
        for i in -12..12i32 {
            map.set(i, Tracked::new(i as u32, &live));
        }
        for i in (-12..12i32).step_by(3) {
            map.erase(i);
        }
        map.clear();
        assert_eq!(live.get(), 0);
        for i in 0..10i32 {
            map.insert(i, Tracked::new(i as u32, &live));
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            map.retain(|k, _| {
                assert!(k != 5, "seeded panic in key_map retain");
                k % 2 == 0
            });
        }));
        assert!(result.is_err());
    }
    assert_eq!(live.get(), 0, "every tracked value must drop exactly once");
}

#[cfg(debug_assertions)]
fn key_map_law(fault: IndexFault) -> Result<Vec<(u32, u64)>, String> {
    let mut readings = Vec::new();
    for n in [1_000u32, 64_000] {
        let mut map = KeyMap::<i32, u32>::new();
        map.set_fault(fault);
        for raw in (0..n).map(|key| key.wrapping_mul(37) % n) {
            let key = raw as i32 - (n as i32 / 2);
            map.set(key, raw + 1);
        }
        map.reset_comparisons();
        for raw in [0, n / 2, n - 1] {
            let key = raw as i32 - (n as i32 / 2);
            if map.get(key) != Some(&(raw + 1)) {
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
fn key_map_lookups_are_logarithmic_and_refuse_seeded_linear() {
    key_map_law(IndexFault::None).unwrap();
    let error = key_map_law(IndexFault::Linear).unwrap_err();
    assert!(error.contains("comparisons exceed"), "{error}");
}

fn sort_key_law(fault: SortFault) -> Result<(), String> {
    let mut scratch = SortScratch::new();
    scratch.set_fault(fault);
    let mut values = [(2i32, 'a'), (-1, 'b'), (2, 'c'), (-1, 'd')];
    shared_sort_by_key_with(&mut values, &mut scratch, |v| v.0.pack());
    let expected = [(-1, 'b'), (-1, 'd'), (2, 'a'), (2, 'c')];
    (values == expected)
        .then_some(())
        .ok_or_else(|| format!("shared key sort produced {values:?}, expected {expected:?}"))
}

#[test]
fn shared_sort_by_key_keeps_equal_values_and_refuses_seeded_unstable() {
    sort_key_law(SortFault::None).unwrap();
    #[cfg(debug_assertions)]
    assert!(sort_key_law(SortFault::ReverseEqual).is_err());
}

#[cfg(debug_assertions)]
fn sorted_map_descending_law(fault: IndexFault) -> Result<Vec<(u32, u64, u64)>, String> {
    let mut readings = Vec::new();
    for n in [1_024u32, 8_192] {
        let mut map = SortedMap::<u32, u32>::new();
        map.set_fault(fault);
        for k in (0..n).rev() {
            map.insert(k, k);
        }
        let (comparisons, moves) = (map.comparisons(), map.moves());
        let work = comparisons + moves;
        let n_log_n = n as u64 * n.ilog2() as u64;
        let max_comparisons = 3 * n_log_n;
        let max_moves = 2 * n_log_n;
        let max_work = 5 * n_log_n;
        if comparisons > max_comparisons {
            return Err(format!(
                "N = {n}: {comparisons} comparisons exceed {max_comparisons}"
            ));
        }
        if moves > max_moves {
            return Err(format!("N = {n}: {moves} moves exceed {max_moves}"));
        }
        if work > max_work {
            return Err(format!("N = {n}: work {work} exceeds {max_work}"));
        }
        readings.push((n, comparisons, moves));
    }
    Ok(readings)
}

#[cfg(debug_assertions)]
#[test]
fn sorted_map_descending_inserts_stay_within_n_log_n_and_refuse_sorted_vector() {
    let readings = sorted_map_descending_law(IndexFault::None).unwrap();
    for (n, cmp, moves) in &readings {
        println!(
            "SortedMap N={n}: comparisons={cmp} moves={moves} work={}",
            cmp + moves
        );
    }
    let error = sorted_map_descending_law(IndexFault::SortedVec).unwrap_err();
    println!("SortedMap seed refusal: {error}");
    assert!(error.contains("moves exceed"), "{error}");
}

/// One collection driven beside a reference set at a lowered limit.
#[cfg(debug_assertions)]
trait Bounded {
    fn put(&mut self, key: u32) -> bool;
    fn take(&mut self, key: u32) -> bool;
    fn walk(&self) -> Vec<u32>;
    fn moves(&self) -> u64;
}
#[cfg(debug_assertions)]
impl Bounded for KeyMap<u32, u64> {
    fn put(&mut self, key: u32) -> bool {
        self.insert(key, key as u64 + 1).is_none()
    }
    fn take(&mut self, key: u32) -> bool {
        self.remove(key).is_some()
    }
    fn walk(&self) -> Vec<u32> {
        self.iter()
            .map(|(k, &v)| if v == k as u64 + 1 { k } else { u32::MAX })
            .collect()
    }
    fn moves(&self) -> u64 {
        KeyMap::moves(self)
    }
}
#[cfg(debug_assertions)]
impl Bounded for OrderedMap<u32, u64> {
    fn put(&mut self, key: u32) -> bool {
        self.insert(key, key as u64 + 1).is_none()
    }
    fn take(&mut self, key: u32) -> bool {
        self.remove(&key).is_some()
    }
    fn walk(&self) -> Vec<u32> {
        self.iter()
            .map(|(&k, &v)| if v == k as u64 + 1 { k } else { u32::MAX })
            .collect()
    }
    fn moves(&self) -> u64 {
        OrderedMap::moves(self)
    }
}
#[cfg(debug_assertions)]
impl Bounded for KeySet<u32> {
    fn put(&mut self, key: u32) -> bool {
        self.insert(key)
    }
    fn take(&mut self, key: u32) -> bool {
        self.remove(key)
    }
    fn walk(&self) -> Vec<u32> {
        self.iter().collect()
    }
    fn moves(&self) -> u64 {
        KeySet::moves(self)
    }
}

/// Fills an index to a limit of 8, then requires that an insert past it is refused
/// with the remedy, changes nothing, and that the index keeps agreeing with the
/// reference through inserts, removes and walks after the refusal is caught.
#[cfg(debug_assertions)]
fn exhaustion_law(index: &mut dyn Bounded) -> Result<(), String> {
    let mut reference = BTreeSet::new();
    let agree = |index: &dyn Bounded, reference: &BTreeSet<u32>, at: &str| {
        let (walk, want) = (index.walk(), reference.iter().copied().collect::<Vec<_>>());
        (walk == want)
            .then_some(())
            .ok_or(format!("{at}: walked {walk:?}, reference {want:?}"))
    };
    let put = |index: &mut dyn Bounded, reference: &mut BTreeSet<u32>, key: u32| {
        let inserted = index.put(key);
        if inserted != reference.insert(key) {
            return Err(format!("insert {key} returned {inserted}"));
        }
        agree(index, reference, &format!("after insert {key}"))
    };
    let refused = |index: &mut dyn Bounded, reference: &BTreeSet<u32>, key: u32| {
        let moves = index.moves();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| index.put(key)));
        let message = match caught {
            Ok(inserted) => {
                return Err(format!(
                    "insert {key} past the limit was not refused ({inserted})"
                ))
            }
            Err(payload) => payload
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_default(),
        };
        if !(message.contains("at most 8 entries") && message.contains("paged resource")) {
            return Err(format!(
                "insert {key}: refusal names no remedy: {message:?}"
            ));
        }
        if index.moves() != moves {
            return Err(format!(
                "insert {key}: refusal changed the index ({} moves)",
                index.moves() - moves
            ));
        }
        agree(index, reference, &format!("after refused {key}"))
    };
    for key in [40, 20, 60, 10, 30, 50, 70, 80] {
        put(index, &mut reference, key)?;
    }
    refused(index, &reference, 45)?;
    refused(index, &reference, 5)?;
    put(index, &mut reference, 30)?;
    for key in [20, 70] {
        if !index.take(key) || !reference.remove(&key) {
            return Err(format!("remove {key} after the refusal failed"));
        }
        agree(index, &reference, &format!("after remove {key}"))?;
    }
    put(index, &mut reference, 45)?;
    put(index, &mut reference, 5)?;
    refused(index, &reference, 99)?;
    if !index.take(40) || !reference.remove(&40) {
        return Err("remove 40 failed".into());
    }
    put(index, &mut reference, 99)?;
    refused(index, &reference, 1)
}

#[cfg(debug_assertions)]
fn bounded(fault: IndexFault) -> [Box<dyn Bounded>; 3] {
    let mut packed = KeyMap::<u32, u64>::new();
    let mut general = OrderedMap::<u32, u64>::new();
    let mut set = KeySet::<u32>::new();
    packed.set_limit(8);
    general.set_limit(8);
    set.set_limit(8);
    packed.set_fault(fault);
    general.set_fault(fault);
    set.set_fault(fault);
    [Box::new(packed), Box::new(general), Box::new(set)]
}

#[cfg(debug_assertions)]
#[test]
fn an_index_at_its_limit_refuses_before_it_changes_anything() {
    for (name, mut index) in ["packed map", "general map", "set"]
        .into_iter()
        .zip(bounded(IndexFault::None))
    {
        exhaustion_law(index.as_mut()).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_cast_after_push_is_refused_by_the_same_acceptance() {
    for (name, mut index) in ["packed map", "general map", "set"]
        .into_iter()
        .zip(bounded(IndexFault::CastAfterPush))
    {
        let error = exhaustion_law(index.as_mut()).expect_err(name);
        assert!(error.contains("names no remedy"), "{name}: {error}");
    }
}
