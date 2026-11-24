#![forbid(unsafe_code)]
#![cfg(debug_assertions)]
use exact_game_core::{data::*, PagedMap};
use std::{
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
fn comparisons(seed: bool) {
    let calls = Box::leak(Box::new(Cell::new(usize::MAX)));
    let mut original = PagedMap::new();
    for i in 0..65 {
        original.insert(Key(i, calls), i);
    }
    let saved = encode(&original);
    for remove in [false, true] {
        for n in 0..10000 {
            calls.set(usize::MAX);
            let mut map = original.clone();
            if seed {
                map.inject(exact_game_core::MapFault::ForgetPoison);
            }
            calls.set(n);
            let failed = catch_unwind(AssertUnwindSafe(|| {
                if remove {
                    map.remove(&Key(32, calls));
                } else {
                    map.insert(Key(65, calls), 65);
                }
            }))
            .is_err();
            calls.set(usize::MAX);
            if !failed {
                break;
            }
            assert_eq!(encode(&original), saved);
            for read in 0..5 {
                let panic = catch_unwind(AssertUnwindSafe(|| match read {
                    0 => {
                        map.len();
                    }
                    1 => {
                        map.get(&Key(0, calls));
                    }
                    2 => {
                        map.iter().count();
                    }
                    3 => {
                        map.digest(true);
                    }
                    _ => {
                        let _ = map.clone();
                    }
                }))
                .expect_err("an unwound mutation must poison every read");
                let sentence = panic
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| panic.downcast_ref::<&str>().copied())
                    .unwrap();
                assert!(sentence.contains("checkpoint"));
            }
        }
    }
}

#[test]
fn every_comparison_unwind_poisons_only_the_mutated_map() {
    comparisons(false);
}
#[test]
fn seeded_poison_omission_is_refused() {
    assert!(catch_unwind(|| comparisons(true)).is_err());
}
#[test]
fn allocation_unwind_preserves_the_checkpoint_and_poisons_the_map() {
    for remove in [false, true] {
        let mut map = PagedMap::<u32, u32>::new();
        map.insert(1, 7);
        let before = map.clone();
        map.inject(exact_game_core::MapFault::Allocation);
        assert!(catch_unwind(AssertUnwindSafe(|| {
            if remove {
                map.remove(&1);
            } else {
                map.insert(2, 9);
            }
        }))
        .is_err());
        assert_eq!(before.get(&1), Some(&7));
        assert_eq!(before.len(), 1);
        assert!(catch_unwind(AssertUnwindSafe(|| map.digest(true))).is_err());
    }
}
