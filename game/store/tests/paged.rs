#![forbid(unsafe_code)]
use exact_game_data::{decode, encode};
use exact_game_store::PagedVec;

#[test]
fn saved_values_survive_checkpoints_forks_growth_and_restore() {
    let mut values: PagedVec<u32> = (0..1024).collect();
    let before = values.clone();
    let digest = before.digest(true);
    *values.get_mut(17).unwrap() = 91;
    values.push(1024);
    assert_eq!(before.get(17), Some(&17));
    assert_eq!(values.get(17), Some(&91));
    assert_eq!(before.len(), 1024);
    assert_ne!(values.digest(true), digest);
    assert_eq!(values.digest(true), values.digest(false));
    let loaded: PagedVec<u32> = decode(&encode(&values)).unwrap();
    assert_eq!(loaded.digest(true), values.digest(true));
    assert_eq!(
        loaded.iter().copied().collect::<Vec<_>>(),
        values.iter().copied().collect::<Vec<_>>()
    );
    values = before.clone();
    assert_eq!(values.digest(true), digest);
}

#[cfg(debug_assertions)]
fn law(n: u32, fault: Option<exact_game_store::PagedFault>) {
    let mut values: PagedVec<u32> = (0..n).collect();
    values.digest(true);
    if let Some(fault) = fault {
        values.inject(fault);
    }
    let work = values.work();
    work.reset();
    let saved = values.clone();
    assert_eq!(work.counters().pages_copied(), 0);
    *values.get_mut(n / 2).unwrap() = 7;
    values.digest(true);
    let c = work.counters();
    eprintln!(
        "paged n={n} copies={} hashed={} spine={}",
        c.pages_copied(),
        c.paged_hashes(),
        c.paged_spine()
    );
    assert_eq!(c.pages_copied(), 1, "one write copies one page");
    assert_eq!(c.paged_hashes(), 1, "one write hashes one page");
    assert!(
        c.paged_spine() <= 128,
        "one write visits at most 128 spine entries"
    );
    work.reset();
    values.digest(true);
    assert_eq!(
        work.counters().paged_hashes(),
        0,
        "unchanged hashes nothing"
    );
    values = saved;
    assert!(
        work.counters().paged_retired() <= 3,
        "restore releases only the changed path"
    );
    assert_eq!(values.get(n / 2), Some(&(n / 2)));
    work.reset();
    let _saved = values.clone();
    values.push(n);
    assert_eq!(
        work.counters().pages_copied(),
        0,
        "page-aligned growth copies no existing page"
    );
}

#[test]
#[cfg(all(debug_assertions, not(miri)))]
fn counted_laws_at_two_sizes() {
    for n in [4096, 262144] {
        law(n, None);
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_whole_copy_and_full_hash_are_refused() {
    use exact_game_store::PagedFault;
    for fault in [PagedFault::CopyAll, PagedFault::HashAll] {
        assert!(std::panic::catch_unwind(|| law(4096, Some(fault))).is_err());
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_stale_hash_is_refused() {
    let check = || {
        let mut values: PagedVec<u32> = (0..1024).collect();
        let old = values.digest(true);
        values.inject(exact_game_store::PagedFault::KeepHash);
        *values.get_mut(1).unwrap() = 900;
        assert_ne!(
            values.digest(true),
            old,
            "writes invalidate cached page and spine hashes"
        );
    };
    assert!(std::panic::catch_unwind(check).is_err());
}
#[test]
fn a_shared_reader_survives_fork_writes_and_pooled_pages() {
    let before: PagedVec<u64> = (0..513).collect();
    let held = before.get(1).unwrap();
    for i in 0..8 {
        let mut fork = before.clone();
        *fork.get_mut(1).unwrap() = i;
        fork.push(900);
        assert_eq!(*held, 1);
        assert_eq!(fork.get(513), Some(&900));
    }
    let mut zeroes: PagedVec<()> = (0..513).map(|_| ()).collect();
    let saved = zeroes.clone();
    *zeroes.get_mut(512).unwrap() = ();
    assert_eq!(zeroes.digest(true), saved.digest(true));
}

#[test]
fn paged_vec_refuses_unjustified_counts_and_zero_width_items() {
    use exact_game_data::{Data, Reader};
    let huge = u32::MAX.to_le_bytes();
    assert!(decode::<PagedVec<()>>(&huge).is_err());
    assert!(PagedVec::<()>::decode(&mut Reader::new(&[1, 0, 0, 0, 0])).is_err());
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "at least one byte")]
fn paged_vec_of_zero_width_items_is_refused_in_shape() {
    use exact_game_data::Data;
    let _ = PagedVec::<()>::shape();
}

#[test]
#[cfg(debug_assertions)]
fn growing_directories_keep_unchanged_marks_and_refuse_a_full_scan() {
    let check = |seed| {
        let mut values: PagedVec<u32> = (0..512).collect();
        let before = values.clone();
        if seed {
            values.inject(exact_game_store::PagedFault::ScanGrowth);
        }
        values.push(512);
        let mut changed = Vec::new();
        values.changes(&before, |i| changed.push(i));
        assert_eq!(
            changed,
            vec![512],
            "directory growth visits only the new row"
        );
        changed.clear();
        before.changes(&values, |i| changed.push(i));
        assert_eq!(changed, vec![512]);
    };
    check(false);
    assert!(std::panic::catch_unwind(|| check(true)).is_err());
}

#[test]
#[cfg(all(debug_assertions, not(miri)))]
fn partial_shared_tail_and_change_walk_are_counted() {
    for n in [4096, 262144] {
        let mut values: PagedVec<u32> = (0..n - 1).collect();
        let before = values.clone();
        let work = values.work();
        work.reset();
        values.push(n);
        assert_eq!(work.counters().pages_copied(), 1);
        work.reset();
        let mut indexes = Vec::new();
        values.changes(&before, |i| indexes.push(i));
        assert_eq!(indexes, [n - 1]);
        let c = work.counters();
        assert!(c.mark_pages_probed() > 0 && c.mark_pages_probed() <= 65);
        assert_eq!(c.row_marks_probed(), 512);
    }
}

#[test]
#[cfg(debug_assertions)]
fn full_mark_walk_is_refused_even_with_correct_indexes() {
    let mut values: PagedVec<u32> = (0..4096).collect();
    let before = values.clone();
    *values.get_mut(100).unwrap() = 9;
    values.inject(exact_game_store::PagedFault::WalkAll);
    let work = values.work();
    work.reset();
    let mut changed = Vec::new();
    values.changes(&before, |i| changed.push(i));
    assert_eq!(changed, [100]);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| assert!(
            work.counters().row_marks_probed() <= 512
        )))
        .is_err()
    );
}

#[cfg(debug_assertions)]
#[test]
fn push_and_swap_removal_use_the_prepared_leaves() {
    for n in [1024, 8192] {
        let mut v: PagedVec<u32> = (0..n).collect();
        let work = v.work();
        for extra in [false, true] {
            work.reset();
            if extra {
                std::hint::black_box(v.get(n - 1));
            }
            v.push(n);
            let push = work.counters().mark_pages_probed();
            work.reset();
            if extra {
                std::hint::black_box(v.get(1));
            }
            assert!(v.swap_remove(1).is_some());
            let remove = work.counters().mark_pages_probed();
            eprintln!("rows={n} extra={extra} push={push} remove={remove}");
            assert_eq!([push, remove].map(|n| n == 0), [!extra; 2]);
        }
    }
}

#[test]
fn erased_rows_never_supply_the_tail_of_a_dense_removal() {
    for (size, dst) in [(4, 1), (513, 1)] {
        let mut v: PagedVec<u32> = (0..size).collect();
        v.erase(size - 1);
        assert_eq!(v.swap_remove(size - 1), None);
        let before = v.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| v.swap_remove(dst)));
        assert!(result.is_err());
        assert_eq!(v.len(), size);
        assert_eq!(v.get(dst), before.get(dst));
    }
}
