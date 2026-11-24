#[cfg(debug_assertions)]
use exact_game_store::{PagedFault, PagedVec};
#[test]
#[cfg(debug_assertions)]
fn seeded_shared_page_write_is_refused() {
    let check = |seed| {
        let before: PagedVec<u32> = (0..8).collect();
        let mut fork = before.clone();
        if seed {
            // SAFETY: no reference into a page remains across the write in this check.
            unsafe {
                fork.inject_unsound(PagedFault::SkipCopy);
            }
        }
        *fork.get_mut(1).unwrap() = 9;
        assert_eq!(before.get(1), Some(&1));
    };
    check(false);
    assert!(std::panic::catch_unwind(|| check(true)).is_err());
}
#[test]
#[cfg(all(miri, debug_assertions))]
#[ignore = "intentional undefined behavior; run separately and require Miri to refuse"]
fn seeded_write_invalidates_a_shared_reader() {
    let before: PagedVec<u32> = (0..8).collect();
    let mut fork = before.clone();
    let held = before.get(1).unwrap();
    // SAFETY: deliberately violated only in this ignored Miri counterexample.
    unsafe {
        fork.inject_unsound(PagedFault::SkipCopy);
    }
    *fork.get_mut(1).unwrap() = 9;
    std::hint::black_box(*held);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_cursor_shared_page_write_is_refused() {
    let check = |seed| {
        let before: PagedVec<Padded> = [Padded(1, 7), Padded(2, 9)].into_iter().collect();
        let mut fork = before.clone();
        if seed {
            // SAFETY: no borrowed row remains across the deliberately shared write.
            unsafe {
                fork.inject_unsound(PagedFault::SkipCopy);
            }
        }
        fork.write_page(0).unwrap()[0].1 = 42;
        assert_eq!(before.get(0), Some(&Padded(1, 7)));
    };
    check(false);
    assert!(std::panic::catch_unwind(|| check(true)).is_err());
}

#[test]
#[cfg(all(miri, debug_assertions))]
#[ignore = "expected undefined behavior; scripts/miri requires this refusal"]
fn seeded_cursor_invalidates_a_shared_reader() {
    let before: PagedVec<Padded> = [Padded(1, 7), Padded(2, 9)].into_iter().collect();
    let mut fork = before.clone();
    let held = before.read_page(0).unwrap();
    // SAFETY: deliberately violated only in this expected-failure Miri counterexample.
    unsafe {
        fork.inject_unsound(PagedFault::SkipCopy);
    }
    fork.write_page(0).unwrap()[0].1 = 42;
    std::hint::black_box(held[0]);
}

#[cfg(debug_assertions)]
#[path = "common/padded.rs"]
mod padded;
#[cfg(debug_assertions)]
use padded::Padded;
