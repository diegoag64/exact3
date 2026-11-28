#![forbid(unsafe_code)]
#![cfg(debug_assertions)]

use exact_game_core::{data::encode, PagedMap};
type Map = PagedMap<u32, u32>;
/// Two depths of two and two of three or more: a bound that a depth of two meets by copying
/// the root and its touched leaves is not met there by copying a level.
const SIZES: [u32; 4] = [64, 512, 1024, 8192];

#[derive(Debug, PartialEq)]
struct Contents {
    entries: Vec<(u32, u32)>,
    bytes: Vec<u8>,
    digest: u64,
}
fn contents(map: &Map) -> Contents {
    let digest = map.digest(true);
    assert_eq!(digest, map.digest(false), "cached and recomputed digests");
    Contents {
        entries: map.iter().map(|(&k, &v)| (k, v)).collect(),
        bytes: encode(map),
        digest,
    }
}

#[derive(Debug, PartialEq)]
struct CopyLimit {
    operation: &'static str,
    copied: u64,
    limit: u64,
}
fn bound(operation: &'static str, copied: u64, limit: u64) -> Result<(), CopyLimit> {
    if copied <= limit {
        Ok(())
    } else {
        Err(CopyLimit {
            operation,
            copied,
            limit,
        })
    }
}

fn edits(size: u32, retained: bool, copy_all: bool) -> [(u64, u64); 2] {
    let mut map = Map::new();
    for key in 0..size {
        map.insert(key, key);
    }
    let work = map.directory_work();
    let mut readings = [(0, 0); 2];
    for (i, operation) in ["insert", "remove"].into_iter().enumerate() {
        let before = retained.then(|| map.clone());
        let saved = before.as_ref().map(contents);
        let depth = map.depth() as u64;
        work.reset();
        if operation == "insert" {
            assert_eq!(map.insert(size, size), None);
        } else {
            assert_eq!(map.remove(&(size / 2)), Some(size / 2));
        }
        if copy_all {
            let mut extra = before.as_ref().unwrap().clone();
            for key in 0..size {
                extra.remove(&key);
            }
        }
        let copied = work.counters().pages_copied();
        assert_eq!(before.as_ref().map(contents), saved);
        let expected: Vec<_> = (0..=size)
            .filter(|&k| operation == "insert" || k != size / 2)
            .map(|k| (k, k))
            .collect();
        assert_eq!(contents(&map).entries, expected);
        readings[i] = (copied, depth);
        eprintln!(
            "{size} entries, retained={retained}, {operation}: depth {depth}, copies {copied}"
        );
    }
    readings
}

#[test]
fn unshared_structural_edits_copy_no_directory_pages() {
    for size in SIZES {
        for (operation, (copied, _)) in ["insert", "remove"]
            .into_iter()
            .zip(edits(size, false, false))
        {
            assert_eq!(bound(operation, copied, 0), Ok(()));
        }
    }
}
#[test]
fn shared_structural_edits_copy_only_their_paths() {
    for size in SIZES {
        let [(inserted, depth), (removed, removal_depth)] = edits(size, true, false);
        assert!(
            size < 1024 || depth >= 3,
            "{size} entries have depth {depth}"
        );
        assert_eq!(bound("insert", inserted, depth), Ok(()));
        assert_eq!(bound("remove", removed, 2 * removal_depth - 1), Ok(()));
        assert!(inserted > 0 && removed > 0);
    }
}
#[test]
fn seeded_retained_directory_is_refused_by_the_copy_count() {
    for size in SIZES {
        for (operation, (copied, depth)) in ["insert", "remove"]
            .into_iter()
            .zip(edits(size, true, false))
        {
            assert!(copied > 0 && copied < 2 * depth);
            assert_eq!(
                bound(operation, copied, 0),
                Err(CopyLimit {
                    operation,
                    copied,
                    limit: 0
                })
            );
        }
    }
}
#[test]
fn seeded_copying_the_whole_directory_exceeds_the_path_bound() {
    for size in SIZES {
        let [(inserted, depth), (removed, removal_depth)] = edits(size, true, true);
        for (operation, copied, limit) in [
            ("insert", inserted, depth),
            ("remove", removed, 2 * removal_depth - 1),
        ] {
            assert!(copied > limit);
            assert_eq!(
                bound(operation, copied, limit),
                Err(CopyLimit {
                    operation,
                    copied,
                    limit
                })
            );
        }
    }
}
