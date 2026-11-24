#![forbid(unsafe_code)]
use exact_game_data::{decode, encode};
use exact_game_store::PagedVec;
use std::collections::BTreeMap;

fn equal(a: &PagedVec<f32>, b: &PagedVec<f32>) -> bool {
    a == b
}
fn changes(a: &PagedVec<f32>, b: &PagedVec<f32>) -> Vec<u32> {
    let mut out = Vec::new();
    a.changes(b, |i| out.push(i));
    out
}
fn random(seed: &mut u64) -> u32 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    (*seed >> 32) as u32
}
fn history(seed: u64, mutate: impl FnOnce(&mut PagedVec<f32>)) {
    let mut rng = seed;
    let n = 65 + random(&mut rng) % 64;
    let target: Vec<f32> = (0..n)
        .map(|i| if i == 7 { f32::NAN } else { i as f32 })
        .collect();
    let mut a: PagedVec<f32> = target.iter().copied().collect();
    let mut b: PagedVec<f32> = (0..n).map(|_| 0.0).collect();
    let mut held = Vec::new();
    for _ in 0..n * 2 {
        let i = random(&mut rng) % n;
        if random(&mut rng).is_multiple_of(3) {
            held.push((a.clone(), b.clone()));
        }
        *a.get_mut(i).unwrap() = -1.0;
        *a.get_mut(i).unwrap() = target[i as usize];
        b.push(9.0);
        b.swap_remove(n);
        *b.get_mut(i).unwrap() = target[i as usize];
        if !held.is_empty() && random(&mut rng).is_multiple_of(2) {
            held.pop();
        }
    }
    for i in (0..n).rev() {
        *b.get_mut(i).unwrap() = target[i as usize];
    }
    let mut a: PagedVec<f32> = decode(&encode(&a)).unwrap();
    let b = b.clone();
    mutate(&mut a);
    assert!(
        equal(&a, &b) && equal(&b, &a),
        "history equality seed={seed}"
    );
    assert!(
        changes(&a, &b).is_empty() && changes(&b, &a).is_empty(),
        "history changes seed={seed}"
    );
}
#[test]
#[cfg(not(miri))]
fn histories_do_not_show_in_two_hundred_vectors() {
    for seed in 0..200 {
        history(seed, |_| {});
    }
}
#[test]
fn canonical_rows_include_nan_writeback_and_missing_tails() {
    let before: PagedVec<f32> = [f32::NAN, 1.0, 2.0].into_iter().collect();
    let mut after = before.clone();
    *after.get_mut(1).unwrap() = 9.0;
    *after.get_mut(1).unwrap() = 1.0;
    assert!(equal(&after, &before));
    assert!(changes(&after, &before).is_empty());
    after.push(3.0);
    assert_eq!(changes(&after, &before), [3]);
    assert_eq!(changes(&before, &after), [3]);
}
#[test]
#[cfg(not(miri))]
fn two_hundred_vector_pairs_match_the_plain_difference() {
    for seed in 0..200 {
        let mut rng = seed;
        let base: PagedVec<f32> = (0..600)
            .map(|i| if i == 7 { f32::NAN } else { i as f32 })
            .collect();
        let mut a = base.clone();
        let mut b = base.clone();
        for v in [&mut a, &mut b] {
            for _ in 0..40 {
                let i = random(&mut rng) % v.len();
                let old = *v.get(i).unwrap();
                *v.get_mut(i).unwrap() = random(&mut rng) as f32;
                if i.is_multiple_of(3) {
                    *v.get_mut(i).unwrap() = old;
                }
            }
            for _ in 0..random(&mut rng) % 8 {
                v.push(3.0);
            }
            for _ in 0..random(&mut rng) % 8 {
                v.swap_remove(v.len() - 1);
            }
        }
        let model = |v: &PagedVec<f32>| {
            v.iter()
                .enumerate()
                .map(|(i, x)| (i as u32, encode(x)))
                .collect::<BTreeMap<_, _>>()
        };
        let (ma, mb) = (model(&a), model(&b));
        let expected: Vec<_> = (0..a.len().max(b.len()))
            .filter(|i| ma.get(i) != mb.get(i))
            .collect();
        assert_eq!(changes(&a, &b), expected, "vector seed={seed}");
        assert_eq!(changes(&b, &a), expected, "reverse vector seed={seed}");
    }
}

#[cfg(all(debug_assertions, not(miri)))]
fn cost(n: u32, seed: bool) {
    let before: PagedVec<f32> = (0..n).map(|i| i as f32).collect();
    let mut after = before.clone();
    // Eight changed rows occupy at most eight pages; each level probes at most 32 children.
    let depth = if n <= 16384 { 1 } else { 2 };
    let page_bound = 1 + 8 * 32 * depth;
    let row_bound = 8 * 512;
    for k in 0..8 {
        *after.get_mut(k * (n / 8)).unwrap() = -1.0;
    }
    if seed {
        after.inject(exact_game_store::PagedFault::WalkAll);
    }
    let work = after.work();
    work.reset();
    assert_eq!(changes(&after, &before).len(), 8);
    let c = work.counters();
    eprintln!(
        "comparison n={n} k=8 pages={} rows={} bounds={page_bound}/{row_bound}",
        c.mark_pages_probed(),
        c.row_marks_probed()
    );
    assert!(c.mark_pages_probed() <= page_bound && c.row_marks_probed() <= row_bound);
    work.reset();
    assert!(!equal(&after, &before));
    assert!(
        work.counters().mark_pages_probed() <= page_bound
            && work.counters().row_marks_probed() <= row_bound
    );
    work.reset();
    assert!(equal(&after, &after.clone()));
    assert_eq!(work.counters().mark_pages_probed(), 1);
    assert_eq!(work.counters().row_marks_probed(), 0);
    let loaded = decode(&encode(&after)).unwrap();
    work.reset();
    assert!(equal(&after, &loaded));
    assert_eq!(work.counters().row_marks_probed(), u64::from(n));
}
#[test]
#[cfg(all(debug_assertions, not(miri)))]
fn sharing_bounds_comparison_work_at_eightfold_sizes() {
    for n in [4096, 32768] {
        cost(n, false);
    }
}
#[test]
#[cfg(all(debug_assertions, not(miri)))]
fn seeded_walk_ignoring_sharing_is_refused() {
    assert!(std::panic::catch_unwind(|| cost(32768, true)).is_err());
}

#[test]
#[cfg(all(debug_assertions, not(miri)))]
fn seeded_identity_and_marks_are_refused_by_history_laws() {
    for fault in [
        exact_game_store::PagedFault::IdentityEq,
        exact_game_store::PagedFault::MarkChanges,
    ] {
        assert!(std::panic::catch_unwind(|| history(0, |a| a.inject(fault))).is_err());
    }
}

#[test]
#[cfg(debug_assertions)]
fn equal_cached_hashes_do_not_hide_different_rows() {
    let before: PagedVec<f32> = [1.0, 2.0].into_iter().collect();
    before.digest(true);
    let mut after = before.clone();
    after.inject(exact_game_store::PagedFault::KeepHash);
    *after.get_mut(1).unwrap() = 3.0;
    assert_eq!(before.digest(true), after.digest(true));
    assert!(!equal(&after, &before));
    assert_eq!(changes(&after, &before), [1]);
}
