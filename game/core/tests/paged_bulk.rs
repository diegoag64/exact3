//! Leaf visits for an insert and the due prefix of a paged map.
use exact_game_core::PagedMap;

#[cfg(debug_assertions)]
fn visits(n: u32, extra: bool) -> [u64; 3] {
    let mut map = PagedMap::<u32, u32>::new();
    for key in 0..n {
        map.insert(key, key);
    }
    let work = map.directory_work();
    let batch = n / 4;
    work.reset();
    for key in n..n + batch {
        if extra {
            std::hint::black_box(map.get(&key));
        }
        assert_eq!(map.insert(key, key), None);
    }
    let insert = work.counters().paged_spine();
    work.reset();
    for key in n..n + batch {
        if extra {
            std::hint::black_box(map.get(&key));
        }
        assert_eq!(map.insert(key, key + 1), Some(key));
    }
    let replace = work.counters().paged_spine();
    work.reset();
    for key in 0..batch {
        if extra {
            std::hint::black_box(map.get(&key));
        }
        assert_eq!(map.pop_first_if(|k| *k < batch), Some((key, key)));
    }
    assert_eq!(map.pop_first_if(|k| *k < batch), None);
    [insert, replace, work.counters().paged_spine()]
}

#[cfg(debug_assertions)]
#[test]
fn inserts_and_due_pops_visit_only_their_leaves() {
    for n in [1024, 8192] {
        let k = u64::from(n / 4);
        let limit = [k, k, 2 * k];
        for extra in [false, true] {
            let counts = visits(n, extra);
            eprintln!("keys={n} extra={extra} visits={counts:?} limits={limit:?}");
            for (visits, limit) in counts.into_iter().zip(limit) {
                assert_eq!(visits <= limit, !extra);
            }
        }
    }
}

#[test]
fn due_prefix_matches_the_ordered_entries_and_keeps_the_snapshot() {
    let mut map = PagedMap::new();
    for i in (0..1199_u32).rev() {
        let key = i * 73 % 1199;
        map.insert(key, i);
    }
    let before = map.clone();
    let expected: Vec<_> = before.iter().map(|(&k, &v)| (k, v)).collect();
    for &(key, value) in &expected {
        assert_eq!(map.first_key(), Some(&key));
        assert_eq!(map.pop_first_if(|k| *k < key), None);
        assert_eq!(map.pop_first_if(|k| *k == key), Some((key, value)));
        assert_eq!(before.get(&key), Some(&value));
    }
    assert!(map.is_empty());
    assert_eq!(
        map.pop_first_if(|_| panic!("empty map called predicate")),
        None
    );
}

#[cfg(debug_assertions)]
#[test]
fn map_row_updates_use_the_values_returned_by_the_page_edit() {
    for n in [1024_u32, 8192] {
        let mut map = PagedMap::new();
        for key in 0..n {
            map.insert(key, key);
        }
        let work = map.work();
        for extra in [false, true] {
            for pop in [false, true] {
                work.reset();
                if extra {
                    std::hint::black_box(map.get(map.first_key().unwrap()));
                }
                if pop {
                    assert!(map.pop_first_if(|_| true).is_some());
                } else {
                    map.insert(n + u32::from(extra), n);
                }
                assert_eq!(work.counters().mark_pages_probed() == 0, !extra);
            }
        }
    }
}
