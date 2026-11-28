#![forbid(unsafe_code)]
#![cfg(debug_assertions)]
use exact_game_core::{data::*, MapFault, PagedMap};
use std::{
    any::Any,
    cell::Cell,
    cmp::Ordering,
    panic::{catch_unwind, AssertUnwindSafe},
};
#[derive(Clone, Copy)]
struct Key(u32, &'static Cell<usize>);
impl PartialEq for Key {
    fn eq(&self, b: &Self) -> bool {
        self.0 == b.0
    }
}
impl Eq for Key {}
impl PartialOrd for Key {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}
impl Ord for Key {
    fn cmp(&self, b: &Self) -> Ordering {
        let n = self.1.get();
        if n != usize::MAX {
            self.1.set(n.saturating_sub(1));
            assert!(n > 0, "seeded comparison panic");
        }
        self.0.cmp(&b.0)
    }
}
impl Data for Key {
    fn encode(&self, w: &mut Writer) {
        self.0.encode(w);
    }
    fn decode(_: &mut Reader) -> Result<Self, DecodeError> {
        unreachable!()
    }
    fn shape() -> Shape {
        u32::shape()
    }
}
const READS: [&str; 7] = [
    "len",
    "get",
    "iter",
    "cached digest",
    "digest",
    "encode",
    "clone",
];
const POISON: &str = "the paged map is poisoned by an unwound mutation; open a checkpoint";

fn sentence(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .expect("a panic sentence")
}
/// Entry counts the sweeps build before their one edit. A directory node holds at most 32
/// entries and an appended key goes to the last leaf, so 35 consecutive counts hold the
/// insertion that splits the root and at least one that splits a child.
const COUNTS: std::ops::RangeInclusive<u32> = 31..=65;

fn built(calls: &'static Cell<usize>, count: u32) -> PagedMap<Key, u32> {
    calls.set(usize::MAX);
    let mut map = PagedMap::new();
    for i in 0..count {
        map.insert(Key(i, calls), i);
    }
    map.digest(true);
    map
}
/// Appends the next key, or removes the middle one, which moves the last row into its place.
fn edit(map: &mut PagedMap<Key, u32>, calls: &'static Cell<usize>, count: u32, remove: bool) {
    if remove {
        assert_eq!(map.remove(&Key(count / 2, calls)), Some(count / 2));
    } else {
        assert_eq!(map.insert(Key(count, calls), count), None);
    }
}
fn poisoned(
    map: &PagedMap<Key, u32>,
    calls: &'static Cell<usize>,
) -> Result<(), Vec<&'static str>> {
    refused(map, calls, &READS)
}
/// Which of `reads` the map answers; each refusal is the checkpoint's sentence.
fn refused(
    map: &PagedMap<Key, u32>,
    calls: &'static Cell<usize>,
    reads: &[&'static str],
) -> Result<(), Vec<&'static str>> {
    let mut accepted = Vec::new();
    for &read in reads {
        let result = catch_unwind(AssertUnwindSafe(|| match read {
            "len" => {
                map.len();
            }
            "get" => {
                map.get(&Key(0, calls));
            }
            "iter" => {
                map.iter().count();
            }
            "cached digest" => {
                map.digest(true);
            }
            "digest" => {
                map.digest(false);
            }
            "encode" => {
                encode(map);
            }
            "clone" => {
                let _ = map.clone();
            }
            _ => unreachable!(),
        }));
        match result {
            Ok(()) => accepted.push(read),
            Err(panic) => assert_eq!(sentence(&*panic), POISON, "{read}"),
        }
    }
    if accepted.is_empty() {
        Ok(())
    } else {
        Err(accepted)
    }
}

#[test]
fn every_comparison_unwind_poisons_only_the_mutated_map() {
    let calls = Box::leak(Box::new(Cell::new(usize::MAX)));
    let (mut root_splits, mut unwinds) = (0, 0);
    for count in COUNTS {
        for retained in [false, true] {
            for remove in [false, true] {
                let mut probe = built(calls, count);
                let depth = probe.depth();
                calls.set(usize::MAX - 1);
                edit(&mut probe, calls, count, remove);
                let comparisons = usize::MAX - 1 - calls.get();
                assert!(comparisons > 0);
                root_splits += usize::from(!retained && probe.depth() > depth);
                for cutoff in 0..=comparisons {
                    let mut map = built(calls, count);
                    let before = retained.then(|| map.clone());
                    let saved = before.as_ref().map(encode);
                    calls.set(cutoff);
                    let result =
                        catch_unwind(AssertUnwindSafe(|| edit(&mut map, calls, count, remove)));
                    calls.set(usize::MAX);
                    if cutoff < comparisons {
                        let panic = result.expect_err("every comparison cutoff must unwind");
                        assert_eq!(sentence(&*panic), "seeded comparison panic");
                        // One flag refuses every read: all seven are asked at an edit's first
                        // and last cutoff, and one between them.
                        let ends = cutoff == 0 || cutoff + 1 == comparisons;
                        let reads = if ends { &READS[..] } else { &READS[..1] };
                        assert_eq!(refused(&map, calls, reads), Ok(()));
                    } else {
                        result.expect("the cutoff after the last comparison must succeed");
                        assert_eq!(encode(&map), encode(&probe));
                    }
                    assert_eq!(before.as_ref().map(encode), saved);
                }
                unwinds += comparisons;
            }
        }
    }
    assert_eq!(root_splits, 1, "one insertion of the sweep splits the root");
    eprintln!(
        "{unwinds} comparison unwinds refused over {COUNTS:?} entries; each final cutoff succeeds"
    );
}
#[test]
fn seeded_poison_omission_is_refused_for_every_read() {
    let calls = Box::leak(Box::new(Cell::new(usize::MAX)));
    for retained in [false, true] {
        for remove in [false, true] {
            let mut map = built(calls, 65);
            let before = retained.then(|| map.clone());
            let saved = before.as_ref().map(encode);
            map.inject(MapFault::ForgetPoison);
            calls.set(0);
            let panic =
                catch_unwind(AssertUnwindSafe(|| edit(&mut map, calls, 65, remove))).unwrap_err();
            calls.set(usize::MAX);
            assert_eq!(sentence(&*panic), "seeded comparison panic");
            assert_eq!(poisoned(&map, calls), Err(READS.to_vec()));
            assert_eq!(before.as_ref().map(encode), saved);
        }
    }
}
#[test]
fn allocation_unwind_preserves_the_checkpoint_and_poisons_the_map() {
    let calls = Box::leak(Box::new(Cell::new(usize::MAX)));
    for count in COUNTS {
        for retained in [false, true] {
            for remove in [false, true] {
                let mut map = built(calls, count);
                let before = retained.then(|| map.clone());
                let saved = before.as_ref().map(encode);
                map.inject(MapFault::Allocation);
                let panic = catch_unwind(AssertUnwindSafe(|| edit(&mut map, calls, count, remove)))
                    .unwrap_err();
                assert_eq!(sentence(&*panic), "seeded allocation failure");
                assert_eq!(poisoned(&map, calls), Ok(()));
                assert_eq!(before.as_ref().map(encode), saved);
            }
        }
    }
}
