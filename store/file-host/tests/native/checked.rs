use super::*;
use exact_store_api::{Bound, Range};

fn host() -> NativeDirectory {
    NativeDirectory::new(
        7,
        exact_store_web::Options {
            freeze_bytes: 1,
            ..Default::default()
        },
    )
}

fn fill(host: &NativeDirectory, path: &Path, rows: u16) -> exact_store_file_host::Handle {
    let mut store = host.create(path, 11, 1).unwrap();
    let batch = Batch::new(
        (0..rows).map(|key| Operation::Put(key.to_be_bytes().into(), vec![key as u8; 1024])),
    )
    .unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    while store.maintain().unwrap() {}
    store
}

fn check_range(reverse: bool) {
    const ROWS: u16 = 320;
    const LIMIT: usize = 3;
    let root = tempfile::tempdir().unwrap();
    let store = fill(&host(), root.path(), ROWS);
    for n in (0..ROWS).rev() {
        assert_eq!(
            store.get(&n.to_be_bytes()).unwrap(),
            Some(vec![n as u8; 1024])
        );
    }
    for n in 0..ROWS {
        let key = n.to_be_bytes();
        for (bound, included) in [
            (Bound::Included(key.as_slice()), true),
            (Bound::Excluded(key.as_slice()), false),
        ] {
            let (lo, hi) = if reverse {
                (Bound::Unbounded, bound)
            } else {
                (bound, Bound::Unbounded)
            };
            let mut expected = i32::from(n)
                + if included {
                    0
                } else if reverse {
                    -1
                } else {
                    1
                };
            let mut count = 0;
            store
                .range(
                    Range {
                        lo,
                        hi,
                        reverse,
                        limit: LIMIT,
                    },
                    &mut |key, value| {
                        let k = u16::try_from(expected).unwrap();
                        assert_eq!(key, k.to_be_bytes());
                        assert!(value.len() == 1024 && value.iter().all(|&b| b == k as u8));
                        expected += if reverse { -1 } else { 1 };
                        count += 1;
                        true
                    },
                )
                .unwrap();
            let available = if reverse { n } else { ROWS - 1 - n };
            assert_eq!(
                count,
                LIMIT.min(usize::from(available) + usize::from(included))
            );
        }
    }
}

#[test]
fn a_forward_pointer_range_enters_each_block_at_included_and_excluded_keys() {
    check_range(false);
}

#[test]
fn a_reverse_pointer_range_enters_each_block_at_included_and_excluded_keys() {
    check_range(true);
}

#[test]
fn warmed_pointer_ranges_stop_at_the_opposite_bound_or_the_visitor() {
    let root = tempfile::tempdir().unwrap();
    let store = fill(&host(), root.path(), 320);
    for key in [20u16, 150, 300] {
        assert!(store.get(&key.to_be_bytes()).unwrap().is_some());
    }
    for reverse in [false, true] {
        for (lo, hi) in [(140u16, 151u16), (20, 33), (318, 321)] {
            for stop in [1, usize::MAX] {
                let mut expected = (lo + 1..hi.min(320)).collect::<Vec<_>>();
                if reverse {
                    expected.reverse();
                }
                expected.truncate(stop);
                let mut seen = Vec::new();
                store
                    .range(
                        Range {
                            lo: Bound::Excluded(&lo.to_be_bytes()),
                            hi: Bound::Excluded(&hi.to_be_bytes()),
                            reverse,
                            limit: 320,
                        },
                        &mut |key, value| {
                            let key = u16::from_be_bytes(key.try_into().unwrap());
                            assert_eq!(value, &[key as u8; 1024]);
                            seen.push(key);
                            seen.len() < stop
                        },
                    )
                    .unwrap();
                assert_eq!(seen, expected);
            }
        }
    }
}

#[cfg(feature = "observe")]
#[test]
fn a_warm_pointer_hit_checks_its_closed_part_file_before_delivering_rows() {
    for point in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let host = host().with_descriptors(1);
        let mut store = fill(&host, root.path(), 3);
        let part = store.layout_tables().unwrap()[0][0].file;
        host.close(store).unwrap();
        let store = host.open(root.path(), 1).unwrap();
        for n in 0..3u16 {
            assert!(store.get(&n.to_be_bytes()).unwrap().is_some());
        }
        let path = host.active(root.path()).unwrap().join(format!("r{part}"));
        let replacement = path.with_extension("replacement");
        fs::copy(&path, &replacement).unwrap();
        fs::rename(replacement, path).unwrap();
        let reply = if point {
            store.get(&0u16.to_be_bytes()).map(drop)
        } else {
            store.range(
                Range {
                    lo: Bound::Unbounded,
                    hi: Bound::Unbounded,
                    reverse: false,
                    limit: 1,
                },
                &mut |_, _| panic!("the part was replaced"),
            )
        };
        assert!(matches!(reply, Err(Refusal::CannotRecover(_))), "{reply:?}");
    }
}

#[test]
fn a_pointer_beside_an_inline_value_of_pointer_width_keeps_both_kinds_on_hits() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = host().create(dir.path(), 11, 1).unwrap();
    let values = [vec![13; 1024], vec![7; 20], vec![31; 1024]];
    let batch = Batch::new(
        values
            .iter()
            .enumerate()
            .map(|(i, value)| Operation::Put(vec![b'a' + i as u8], value.clone())),
    )
    .unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    while store.maintain().unwrap() {}
    for _ in 0..2 {
        assert_eq!(store.get(b"c").unwrap(), Some(values[2].clone()));
        assert_eq!(store.get(b"a").unwrap(), Some(values[0].clone()));
        assert_eq!(store.get(b"b").unwrap(), Some(values[1].clone()));
        let mut seen = Vec::new();
        store
            .range(
                Range {
                    lo: Bound::Unbounded,
                    hi: Bound::Unbounded,
                    reverse: false,
                    limit: 3,
                },
                &mut |_, value| {
                    seen.push(value.to_vec());
                    true
                },
            )
            .unwrap();
        assert_eq!(seen, values);
    }
}

#[test]
fn a_warm_pointer_range_keeps_a_short_final_inline_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = host().create(dir.path(), 11, 1).unwrap();
    let rows = [
        (b"a".to_vec(), vec![7; 1024]),
        (b"b".to_vec(), vec![8; 1024]),
        (b"c".to_vec(), vec![9; 15]),
    ];
    let batch = Batch::new(
        rows.iter()
            .map(|(key, value)| Operation::Put(key.clone(), value.clone())),
    )
    .unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    while store.maintain().unwrap() {}

    for pass in 0..2 {
        let mut seen = Vec::new();
        store
            .range(
                Range {
                    lo: Bound::Unbounded,
                    hi: Bound::Unbounded,
                    reverse: false,
                    limit: rows.len() + 1,
                },
                &mut |key, value| {
                    seen.push((key.to_vec(), value.to_vec()));
                    true
                },
            )
            .unwrap();
        assert_eq!(seen, rows, "range pass {pass}");
    }
}
