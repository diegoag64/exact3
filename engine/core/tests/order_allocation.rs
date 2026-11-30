//! The allocator refuses one request on the thread executing the operation.
use exact_core::{order_tree::CountedOrderTree, CoreFault, CoreVerdict, RefusalCause, SlotId};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

#[path = "keyed/support.rs"]
mod common;

thread_local! {
    static REQUEST: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

struct Allocator;

fn denied(bytes: usize) -> bool {
    REQUEST.with(|request| match request.get() {
        Some((size, left)) if size == 0 || size == bytes => {
            request.set(left.checked_sub(1).map(|n| (size, n)));
            left == 0
        }
        _ => false,
    })
}

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if denied(layout.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if denied(size) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(ptr, layout, size) }
        }
    }
}
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

fn refuse<T>(size: usize, at: usize, f: impl FnOnce() -> T) -> (T, bool) {
    REQUEST.set(Some((size, at)));
    let result = f();
    (result, REQUEST.replace(None).is_none())
}

#[test]
fn a_refused_order_reservation_preserves_the_turn() {
    // A shared leaf's first growth doubles its copied buffer. A full block
    // splits 33 entries into 16 and 17. Each entry has a tagged u64 and two counts.
    // The receipt may reserve the same number of bytes before the order does.
    for (n, entries) in [(7, 14), (32, 17)] {
        for at in 0.. {
            let (mut s, p) = common::mount(false);
            common::apply(&mut s, p, (0..n).map(|i| common::insert(i, i)).collect());
            common::settle(&mut s);
            let before = s.collection(p).unwrap().base();
            let epoch = s.reader().epoch();
            let expected: Vec<_> = s.collection(p).unwrap().iter().collect();
            let receipt = || {
                let mut edits = Vec::new();
                if n == 32 {
                    // The final insertion splits a leaf the turn has already written.
                    edits.push(exact_core::keyed::KeyedEdit::Move {
                        id: expected[1],
                        dest_after_removal: 0,
                    });
                }
                edits.push(common::insert(n, n));
                exact_core::keyed::KeyedReceipt {
                    base: before,
                    edits,
                }
            };
            let edit = receipt();
            let bytes = entries * std::mem::size_of::<(Option<u64>, u32, u32)>();
            let (result, reached) = refuse(bytes, at, || {
                s.turn(|t| {
                    let result = t.apply_keyed(edit);
                    if result.is_err() {
                        assert!(t.collection(p).unwrap().iter().eq(expected.iter().copied()));
                    }
                    result
                })
            });
            if !reached {
                assert!(at > 0, "order allocation of {bytes} bytes");
                result.unwrap();
                break;
            }
            assert_eq!(
                result,
                Err(CoreVerdict::Refused(RefusalCause::Fault(
                    CoreFault::AllocationRefused
                )))
            );
            assert_eq!(s.collection(p).unwrap().base(), before);
            assert!(s.collection(p).unwrap().iter().eq(expected.iter().copied()));
            assert_eq!(s.reader().epoch(), epoch);
            assert!(s.take_revision().is_none());
            s.turn(|t| t.apply_keyed(receipt())).unwrap();
            let collection = s.collection(p).unwrap();
            assert_eq!(collection.order().len(), n + 1);
            let mut prefix = expected;
            if n == 32 {
                prefix.swap(0, 1);
            }
            assert!(collection.iter().take(n as usize).eq(prefix));
        }
    }
}

#[test]
fn order_edits_survive_each_allocation_refusal() {
    for (n, removal) in [
        (0, false),
        (4, false),
        (32, false),
        (48, false),
        (528, false),
        (33, true),
        (48, true),
    ] {
        for at in 0.. {
            let mut tree = CountedOrderTree::default();
            for i in 0..n {
                tree.insert_at(i, SlotId::initial(i), 1).unwrap();
            }
            let original = tree.clone();
            let expected: Vec<_> = (0..n).map(SlotId::initial).collect();
            let edit = |tree: &mut CountedOrderTree| {
                if removal {
                    tree.move_to_post_removal(SlotId::initial(0), n - 1)
                        .map(|_| ())
                } else {
                    tree.insert_at(n, SlotId::initial(n), 2).map(|_| ())
                }
            };
            let (result, reached) = refuse(0, at, || edit(&mut tree));
            if !reached {
                assert_eq!(result, Ok(()));
                assert!(at != 0, "each family exercised a refusal");
                break;
            }
            assert_eq!(
                result,
                Err(CoreFault::AllocationRefused),
                "length {n}, request {at}"
            );
            assert_eq!(tree.iter().collect::<Vec<_>>(), expected);
            assert_eq!(original.iter().collect::<Vec<_>>(), expected);
            assert_eq!(tree.rendered_len(), n);
            for i in 0..n {
                assert_eq!(tree.rank_rendered(SlotId::initial(i)), Ok(i));
            }
            edit(&mut tree).unwrap();
        }
    }
}

#[test]
fn a_position_label_reservation_can_refuse_after_an_insertion() {
    use exact_core::keyed::RowBinding;
    const BYTES: usize = 4109;
    let (mut s, p) = common::mount_with_binding(RowBinding::positioned(1, |text, _, rank| {
        let mut label = String::new();
        label.try_reserve_exact(if rank == 1 { BYTES } else { text.len() })?;
        label.push_str(text);
        Ok(label)
    }));
    common::apply(&mut s, p, vec![common::insert(0, 0)]);
    common::settle(&mut s);
    let base = s.collection(p).unwrap().base();
    let first = s.collection(p).unwrap().order().select_logical(0).unwrap();
    let before = s.reader();
    let insert = || exact_core::keyed::KeyedReceipt {
        base,
        edits: vec![common::insert(0, 1)],
    };
    let receipt = insert();
    let (result, reached) = refuse(BYTES, 0, || s.turn(|t| t.apply_keyed(receipt)));
    assert!(reached);
    assert_eq!(
        result,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::AllocationRefused
        )))
    );
    assert_eq!(s.collection(p).unwrap().base(), base);
    assert_eq!(s.reader().epoch(), before.epoch());
    assert_eq!(s.reader().get(first), before.get(first));
    assert!(s.take_revision().is_none());
    s.turn(|t| t.apply_keyed(insert())).unwrap();
    assert_eq!(
        s.collection(p).unwrap().order().select_logical(1),
        Ok(first)
    );
}

#[cfg(debug_assertions)]
#[test]
fn a_turn_copies_each_shared_order_path_only_on_its_first_write() {
    use exact_core::keyed::KeyedEdit;
    let mut first_write = None;
    for k in [1, 16, 256] {
        let (mut s, p) = common::mount(false);
        common::apply(&mut s, p, (0..80).map(|i| common::insert(i, i)).collect());
        common::settle(&mut s);
        let id = s.collection(p).unwrap().order().select_logical(79).unwrap();
        let before = s.order_counters(p);
        let edits = (0..k)
            .map(|i| KeyedEdit::Move {
                id,
                dest_after_removal: 78 + i % 2,
            })
            .collect();
        common::apply(&mut s, p, edits);
        let work = s.order_counters(p);
        let copies = work.node_copies - before.node_copies;
        let bytes = work.copy_bytes - before.copy_bytes;
        let steps = work.tree_steps - before.tree_steps;
        println!("{k} moves: {copies} copied nodes, {bytes} copied bytes, {steps} steps");
        assert!(copies > 0 && bytes > 0 && steps > 0);
        assert_eq!(
            (copies, bytes),
            *first_write.get_or_insert((copies, bytes)),
            "a repeated write copied a private path"
        );
        assert!(steps <= u64::from(k) * 128);
        assert_eq!(
            s.collection(p).unwrap().order().rank_logical(id),
            Ok(78 + (k - 1) % 2)
        );
    }
}
