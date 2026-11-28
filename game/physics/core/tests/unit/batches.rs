use super::*;

/// Rows as dynamic endpoint pairs, in solve order.
fn coloured(bodies: usize, rows: &[[Option<usize>; 2]]) -> Batches {
    let mut b = Batches::default();
    b.colour(bodies, rows.iter().copied().enumerate());
    b
}

/// Each batch writes disjoint bodies, every row appears once, and two rows that
/// write a common body keep their solve order.
fn check(bodies: usize, rows: &[[Option<usize>; 2]], b: &Batches) {
    let mut position = vec![usize::MAX; rows.len()];
    for k in 0..b.len() {
        let mut seen = vec![false; bodies];
        for &r in b.batch(k) {
            for &e in rows[r].iter().flatten() {
                assert!(!seen[e], "batch {k} writes body {e} twice");
                seen[e] = true;
            }
            assert_eq!(position[r], usize::MAX, "row {r} appears twice");
            position[r] = k;
        }
    }
    for (r, a) in rows.iter().enumerate() {
        assert_ne!(position[r], usize::MAX, "row {r} is missing");
        for (q, z) in rows.iter().enumerate().take(r) {
            let shared = a
                .iter()
                .flatten()
                .any(|e| z.iter().flatten().any(|f| f == e));
            assert!(
                !shared || position[q] < position[r],
                "rows {q} and {r} write a common body out of solve order"
            );
        }
    }
}

#[test]
fn a_stack_on_a_floor_keeps_its_solve_order_and_columns_share_batches() {
    // Two columns of three boxes on a static floor (no dynamic endpoint).
    let rows = [
        [None, Some(0)],
        [None, Some(3)],
        [Some(0), Some(1)],
        [Some(3), Some(4)],
        [Some(1), Some(2)],
        [Some(4), Some(5)],
        [Some(2), Some(5)],
    ];
    let b = coloured(6, &rows);
    check(6, &rows, &b);
    assert_eq!(b.len(), 4);
    assert_eq!(b.batch(0), &[0, 1]);
    assert_eq!(b.batch(1), &[2, 3]);
    assert_eq!(b.batch(2), &[4, 5]);
    assert_eq!(b.batch(3), &[6]);
    assert_eq!(b.order(), &[0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(b.work(), 3 * 7 + 6 + 2 * 4);
}

#[test]
fn recolouring_the_same_rows_gives_the_same_batches() {
    let rows: Vec<_> = (0..97)
        .map(|i| {
            [
                Some((i * 7) % 31),
                (i % 3 != 0).then_some((i * 11 + 5) % 31),
            ]
        })
        .filter(|[a, z]| a != z)
        .collect();
    let mut b = coloured(31, &rows);
    check(31, &rows, &b);
    let first = b.order().to_vec();
    b.colour(31, rows.iter().copied().enumerate());
    assert_eq!(b.order(), &first[..]);
    assert_eq!(coloured(31, &rows).order(), &first[..]);
}

/// The colouring's work for `n` independent columns of eight rows, with the seeded
/// extra traversal inside the colouring or without it.
fn columns(n: usize, seed: bool) -> u64 {
    let rows: Vec<_> = (0..8 * n)
        .map(|i| {
            let column = i % n;
            let level = i / n;
            [
                (level > 0).then(|| column * 8 + level - 1),
                Some(column * 8 + level),
            ]
        })
        .collect();
    let mut b = Batches {
        seed_extra_traversal: seed,
        ..Batches::default()
    };
    b.colour(8 * n, rows.iter().copied().enumerate());
    check(8 * n, &rows, &b);
    assert_eq!(b.len(), 8);
    b.work()
}

/// Law: one colouring visits each body once, each row three times and each batch
/// twice, counted at its loops; a batch holds a row, so a step with `r` rows over
/// `n` bodies costs at most `3r + n + 2b <= 5r + n`.
fn law(n: usize, seed: bool) -> bool {
    let (rows, bodies, batches) = (8 * n as u64, 8 * n as u64, 8);
    let work = columns(n, seed);
    assert!(work <= 5 * rows + bodies);
    work <= 3 * rows + bodies + 2 * batches
}

#[test]
fn colouring_work_follows_rows_and_bodies_at_two_sizes() {
    // 32 and 256 rows, eightfold apart.
    assert!(law(4, false) && law(32, false));
    assert_eq!(columns(4, false), 3 * 32 + 32 + 16);
    assert_eq!(columns(32, false), 3 * 256 + 256 + 16);
}

#[test]
fn seeded_extra_traversal_inside_the_colouring_is_refused() {
    assert!(!law(4, true) && !law(32, true));
}
