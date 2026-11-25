#![forbid(unsafe_code)]
use exact_game_core::*;
#[derive(Clone, Data)]
struct Values {
    values: PagedVec<u32>,
}
#[derive(Clone, Data)]
struct Map {
    values: PagedMap<i32, u32>,
}
components! { resources: [Values, Map], }
impl PagedResource for Values {
    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        PagedDifference::vector(&self.values, &other.values, vec![0])
    }
    fn paged_hash(&self, cached: bool) -> u64 {
        self.values.digest(cached)
    }
}
impl PagedResource for Map {
    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        self.values.first_difference(&other.values, vec![0])
    }
    fn paged_hash(&self, cached: bool) -> u64 {
        self.values.digest(cached)
    }
}
struct Game;
impl exact_game_core::Game for Game {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .paged::<Values>()
            .paged::<Map>()
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Values {
            values: (0..20000).collect(),
        });
        let mut values = PagedMap::new();
        for key in [-700, 3, 90] {
            values.insert(key, 1);
        }
        w.insert_resource(Map { values });
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        *w.resource_mut::<Values>().values.get_mut(19000).unwrap() += 1;
    }
}
#[test]
fn paged_resources_save_hash_restore_diff_and_do_not_warn() {
    let mut sim = Sim::new::<Game>((), 0, Identity::default()).unwrap();
    sim.hold_confirmation();
    let checkpoint = sim.checkpoint();
    let before = sim.save();
    sim.edit(|w| *w.resource_mut::<Values>().values.get_mut(19000).unwrap() = 9);
    let changed = sim.save();
    let diff = first_difference(&before, &changed).unwrap().unwrap();
    assert!(diff.field.contains(&19000));
    let loaded = Sim::load::<Game>(&changed).unwrap();
    assert_eq!(sim.hash(), loaded.hash());
    assert_eq!(sim.hash(), sim.hash_uncached());
    sim.restore(&checkpoint).unwrap();
    assert_eq!(sim.save(), before);
    sim.edit(|w| {
        w.resource_mut::<Map>().values.insert(-700, 2);
    });
    let difference = first_difference(&before, &sim.save()).unwrap().unwrap();
    assert!(difference.a.contains("-700"), "{:?}", difference);
    sim.step(3);
    #[cfg(debug_assertions)]
    assert!(sim
        .warnings()
        .iter()
        .all(|w| w.kind != WarningKind::ResourceWhole));
}
#[test]
fn map_order_hash_and_save_ignore_insertion_order() {
    let mut a = PagedMap::new();
    let mut b = PagedMap::new();
    for i in 0..100i32 {
        a.insert(i, i * 3);
    }
    for i in (0..100i32).rev() {
        b.insert(i, i * 3);
    }
    assert_eq!(data::encode(&a), data::encode(&b));
    assert_eq!(a.digest(true), b.digest(true));
    let old = a.clone();
    a.remove(&9);
    b.remove(&9);
    assert_eq!(a.digest(true), b.digest(true));
    assert_eq!(old.get(&9), Some(&27));
    assert_eq!(a.iter().count(), 99);
}

#[test]
fn map_key_structure_survives_splits_removal_and_forks() {
    let mut map = PagedMap::<i32, u32>::new();
    for key in (0..4096).rev() {
        map.insert(key, key as u32);
    }
    let before = map.clone();
    for key in (0..4096).step_by(3) {
        map.remove(&key);
    }
    for key in -100..0 {
        map.insert(key, 17);
    }
    assert_eq!(before.iter().count(), 4096);
    let keys: Vec<_> = map.iter().map(|(key, _)| *key).collect();
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(keys.len(), 4096 - 1366 + 100);
    let loaded: PagedMap<i32, u32> = data::decode(&data::encode(&map)).unwrap();
    assert_eq!(map.digest(true), loaded.digest(true));
    let mut sim = Sim::new::<Game>((), 0, Identity::default()).unwrap();
    let before = sim.save();
    sim.edit(|w| {
        w.resource_mut::<Map>().values.remove(&90);
    });
    let diff = first_difference(&before, &sim.save()).unwrap().unwrap();
    assert!(diff.a.contains("90"), "{diff:?}");
}
fn independent_changes(omit_removed: bool) {
    let mut before = PagedMap::<i32, u32>::new();
    before.insert(-7, 1);
    before.insert(4, 2);
    let mut after = PagedMap::new();
    after.insert(9, 3);
    after.insert(4, 2);
    let after: PagedMap<i32, u32> = data::decode(&data::encode(&after)).unwrap();
    let mut keys = Vec::new();
    after.changes(&before, |key| {
        if !omit_removed || after.get(&key).is_some() {
            keys.push(key);
        }
    });
    keys.sort();
    keys.dedup();
    assert_eq!(keys, [-7, 9], "independent snapshots report removed keys");
}
#[test]
fn independently_loaded_maps_report_old_and_new_keys() {
    independent_changes(false);
}
#[test]
#[cfg(debug_assertions)]
fn seeded_omitted_removed_key_is_refused() {
    assert!(std::panic::catch_unwind(|| independent_changes(true)).is_err());
}
/// A key as a difference holds it: decimal text, or in a delivery the hex of its
/// little-endian bytes.
#[allow(unexpected_cfgs)]
#[cfg(debug_assertions)]
fn held(key: u32) -> String {
    if cfg!(any(
        exact_delivery_refusals,
        all(target_arch = "wasm32", not(debug_assertions))
    )) {
        key.to_le_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    } else {
        key.to_string()
    }
}
#[test]
#[cfg(debug_assertions)]
fn map_existing_value_laws_at_two_sizes() {
    for n in [4096, 262144] {
        let mut map = PagedMap::<u32, u32>::new();
        for i in 0..n {
            map.insert(i, i);
        }
        map.digest(true);
        let work = map.work();
        let before = map.clone();
        work.reset();
        map.insert(n / 2, 7);
        map.digest(true);
        let c = work.counters();
        eprintln!(
            "paged map n={n} copies={} hashed={} spine={}",
            c.pages_copied(),
            c.paged_hashes(),
            c.paged_spine()
        );
        assert_eq!(c.pages_copied(), 1);
        assert_eq!(c.paged_hashes(), 1);
        assert!(c.paged_spine() <= 128);
        work.reset();
        let difference = map.first_difference(&before, vec![0]).unwrap();
        assert!(difference.a.contains(&held(n / 2)));
        let c = work.counters();
        assert!(c.mark_pages_probed() <= 96 && c.row_marks_probed() <= 513);
        eprintln!(
            "map difference n={n} entries={} rows={}",
            c.mark_pages_probed(),
            c.row_marks_probed()
        );
        map = before;
        assert_eq!(map.get(&(n / 2)), Some(&(n / 2)));
    }
}

#[test]
fn retained_differences_name_the_first_index_in_a_common_prefix() {
    let a: PagedVec<u32> = [7].into_iter().collect();
    let b: PagedVec<u32> = [7, 8].into_iter().collect();
    assert_eq!(a.first_difference(&b), Some(1));
    let c: PagedVec<u32> = [6, 8].into_iter().collect();
    assert_eq!(a.first_difference(&c), Some(0));
}

#[test]
#[cfg(debug_assertions)]
fn churn_storage_is_bounded_by_live_rows_and_retained_pages() {
    fn law(window: u32, iterations: u32, seed: bool) {
        let mut map = PagedMap::<u32, u32>::new();
        if seed {
            map.inject(MapFault::KeepVacancies);
        }
        let mut snapshots = Vec::new();
        for i in 0..iterations {
            map.insert(i, i);
            if i >= window {
                map.remove(&(i - window));
            }
            if i % 100_000 == 0 {
                if snapshots.len() == 4 {
                    snapshots.remove(0);
                }
                snapshots.push(map.clone());
            }
            assert!(
                map.storage_rows() <= window + 1,
                "physical rows follow live entries"
            );
        }
        assert!(
            map.work().counters().pages_allocated() <= 16,
            "only live and retained snapshot pages are allocated"
        );
        for saved in snapshots {
            assert_eq!(saved.digest(true), saved.digest(false));
        }
        eprintln!(
            "churn window={window} pairs={iterations} slots={} allocated={}",
            map.storage_rows(),
            map.work().counters().pages_allocated()
        );
    }
    for window in [0, 64] {
        law(window, 1_000_000, false);
    }
    assert!(std::panic::catch_unwind(|| law(0, 8, true)).is_err());
}

#[cfg(debug_assertions)]
struct Large;
#[cfg(debug_assertions)]
impl exact_game_core::Game for Large {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .paged::<Values>()
            .paged::<Map>()
    }
    fn setup(w: &mut World, n: &u32) {
        w.insert_resource(Values {
            values: (0..*n).collect(),
        });
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
#[cfg(debug_assertions)]
fn difference_law(n: u32, serialized: bool, full_walk: bool) {
    let mut a = Sim::new::<Large>(n, 0, Identity::default()).unwrap();
    let before = a.checkpoint().open();
    a.edit(|w| {
        let mut resource = w.resource_mut::<Values>();
        *resource.values.get_mut(n - 1).unwrap() = 7;
        if full_walk {
            resource
                .values
                .inject(exact_game_store::PagedFault::WalkAll);
        }
    });
    let work = a.world().resource::<Values>().values.work();
    work.reset();
    let diff = if serialized {
        first_difference(&before.save(), &a.save())
    } else {
        a.first_difference(&before)
    }
    .unwrap()
    .unwrap();
    assert_eq!(diff.field.last(), Some(&(n - 1)));
    let c = work.counters();
    eprintln!(
        "retained n={n} entries={} rows={} encoded={}",
        c.mark_pages_probed(),
        c.row_marks_probed(),
        c.rows_encoded()
    );
    assert_eq!(
        c.rows_encoded(),
        0,
        "retained comparisons do not encode whole paged resources"
    );
    assert!(c.mark_pages_probed() <= 65 && c.row_marks_probed() <= 512);
}
#[test]
#[cfg(debug_assertions)]
fn retained_world_differences_follow_directory_depth() {
    for n in [4096, 262144] {
        difference_law(n, false, false);
    }
}
#[test]
#[cfg(debug_assertions)]
fn seeded_serialization_and_full_directory_walk_are_refused() {
    assert!(std::panic::catch_unwind(|| difference_law(4096, true, false)).is_err());
    assert!(std::panic::catch_unwind(|| difference_law(4096, false, true)).is_err());
}

#[test]
fn external_saves_compare_common_prefix_before_length() {
    let mut sim = Sim::new::<Game>((), 0, Identity::default()).unwrap();
    sim.edit(|w| w.resource_mut::<Values>().values = [7].into_iter().collect());
    let before = sim.save();
    sim.edit(|w| w.resource_mut::<Values>().values.push(8));
    assert_eq!(
        first_difference(&before, &sim.save())
            .unwrap()
            .unwrap()
            .field
            .last(),
        Some(&1)
    );
    sim.edit(|w| *w.resource_mut::<Values>().values.get_mut(0).unwrap() = 6);
    assert_eq!(
        first_difference(&before, &sim.save())
            .unwrap()
            .unwrap()
            .field
            .last(),
        Some(&0)
    );
}

#[test]
#[cfg(debug_assertions)]
fn structural_writes_copy_only_checkpoint_pages() {
    for n in [4096, 32768] {
        for shared in [false, true] {
            let mut map = PagedMap::<u32, u32>::new();
            for key in 0..n - 1 {
                map.insert(key, key);
            }
            let before = shared.then(|| map.clone());
            let work = map.work();
            work.reset();
            map.insert(n, n);
            assert_eq!(work.counters().pages_copied(), u64::from(shared));
            assert!(before.as_ref().is_none_or(|b| b.get(&n).is_none()));
            drop(before);
            let before = shared.then(|| map.clone());
            work.reset();
            assert_eq!(map.remove(&(n - 2)), Some(n - 2));
            assert_eq!(work.counters().pages_copied(), u64::from(shared));
            assert!(before
                .as_ref()
                .is_none_or(|b| b.get(&(n - 2)) == Some(&(n - 2))));
            assert_eq!(map.digest(true), map.digest(false));
            eprintln!(
                "structural n={n} shared={shared} pages={}",
                work.counters().pages_copied()
            );
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_structural_sharing_is_refused() {
    for remove in [false, true] {
        let check = || {
            let mut map = PagedMap::<u32, u32>::new();
            for key in 0..513 {
                map.insert(key, key);
            }
            map.inject(MapFault::ShareRows);
            let work = map.work();
            work.reset();
            if remove {
                map.remove(&512);
            } else {
                map.insert(513, 7);
            }
            assert_eq!(work.counters().pages_copied(), 0);
        };
        assert!(std::panic::catch_unwind(check).is_err());
    }
}
