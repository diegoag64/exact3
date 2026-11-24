#![forbid(unsafe_code)]
use exact_game_store::PagedVec;
#[test]
fn page_guards_copy_once_and_preserve_the_snapshot() {
    let mut values: PagedVec<u32> = (0..1025).collect();
    let old = values.clone();
    for start in [0, 512, 1024] {
        let mut page = values.write_page(start).unwrap();
        for value in &mut *page {
            *value += 7;
        }
    }
    assert_eq!(old.read_page(512).unwrap()[0], 512);
    assert_eq!(values.get(1024), Some(&1031));
    {
        let mut span = values.write_page(0).unwrap();
        span[0] = 20;
        assert_eq!(span[0], 20);
        span[1] = 21;
    }
    assert_eq!(values.digest(true), values.digest(false));
}

#[test]
#[cfg(debug_assertions)]
fn seeded_cursor_stale_hash_is_refused() {
    let check = |seed| {
        let mut values: PagedVec<u32> = (0..513).collect();
        let hash = values.digest(true);
        let before = values.clone();
        if seed {
            values.inject(exact_game_store::PagedFault::KeepHash);
        }
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            values.write_page(0).unwrap()[0] = 7;
            panic!("unwind after the marked write");
        }))
        .is_err());
        assert_ne!(values.digest(true), hash);
        assert_eq!(before.get(0), Some(&0));
    };
    check(false);
    assert!(std::panic::catch_unwind(|| check(true)).is_err());
}

#[cfg(all(debug_assertions, not(miri)))]
fn directory_law(n: u32, seed: bool) {
    let mut values: PagedVec<u32> = (0..n).collect();
    let work = values.work();
    work.reset();
    if seed {
        for i in 0..512 {
            *values.get_mut(i).unwrap() = 7;
        }
    } else {
        values.write_page(0).unwrap().fill(7);
    }
    assert_eq!(values.get(511), Some(&7));
    let bound = if n == 4096 { 1 } else { 2 };
    assert!(
        work.counters().paged_spine() <= bound,
        "one directory path per written page"
    );
}
#[test]
#[cfg(all(debug_assertions, not(miri)))]
fn a_cursor_resolves_one_write_path_and_refuses_row_by_row_work() {
    for n in [4096, 262144] {
        directory_law(n, false);
    }
    assert!(std::panic::catch_unwind(|| directory_law(4096, true)).is_err());
}

#[test]
fn padded_and_zero_sized_cursor_rows_survive_sharing_and_unwind() {
    let before: PagedVec<Padded> = [Padded(1, 7), Padded(2, 9)].into_iter().collect();
    let mut fork = before.clone();
    let held = before.read_page(0).unwrap();
    let hash = before.digest(true);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut cursor = fork.write_page(0).unwrap();
        cursor[0].1 = 42;
        panic!("unwind after the first cursor write");
    }))
    .is_err());
    assert_eq!(held, &[Padded(1, 7), Padded(2, 9)]);
    assert_eq!(fork.get(0), Some(&Padded(1, 42)));
    assert_ne!(fork.digest(true), hash);
    assert_eq!(fork.digest(true), fork.digest(false));
    let mut changes = Vec::new();
    fork.changes(&before, |i| changes.push(i));
    assert_eq!(changes, [0]);
    let before: PagedVec<()> = [(); 3].into_iter().collect();
    let mut fork = before.clone();
    let held = before.read_page(0).unwrap();
    fork.write_page(0).unwrap().fill(());
    assert_eq!(held.len(), 3);
    assert_eq!(fork.digest(true), before.digest(true));
}

#[path = "common/padded.rs"]
mod padded;
use padded::Padded;
