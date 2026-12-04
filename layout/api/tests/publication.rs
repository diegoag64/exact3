//! A frame's children are written in the list its fragment will hold as they are placed
//! (LLP 1186 §3.3): the list is the list made in one call, a child's reference is taken
//! when it is placed and not when the fragment is made, a list written over a kept one
//! shares the chunks it keeps, and a list dropped before its fragment is made leaves no
//! reference behind and is released a chunk a step.
use exact_layout::*;
use std::hash::{Hash, Hasher};

fn leaf(arena: &FragmentArena, index: u32) -> PlacedChild {
    let node = NodeKey {
        index,
        generation: 1,
    };
    let fragment = arena.insert(Fragment {
        node,
        ..Default::default()
    });
    let offset = LayoutPoint {
        y: LayoutUnit::from_raw(index as i32),
        ..Default::default()
    };
    PlacedChild { fragment, offset }
}

fn leaves(arena: &FragmentArena, from: u32, count: usize) -> Vec<PlacedChild> {
    (from..from + count as u32)
        .map(|i| leaf(arena, i))
        .collect()
}

fn drained(arena: &FragmentArena) -> usize {
    while arena.release_queue().drain(usize::MAX) != 0 {}
    arena.fragment_count()
}

/// Releases the fragments and each child's own reference: the arena then holds nothing
/// where every reference a list took was given back once.
fn emptied(arena: &FragmentArena, fragments: &[FragmentId], children: &[PlacedChild]) -> usize {
    for &id in fragments {
        arena.release(id);
    }
    for child in children {
        arena.release(child.fragment);
    }
    drained(arena)
}

fn written(arena: &FragmentArena, children: &[PlacedChild]) -> ChildList {
    let mut list = ChildList::default();
    for (at, &child) in children.iter().enumerate() {
        list.extend([(arena, child)]);
        assert_eq!((list.len(), list.get(at)), (at + 1, Some(&child)));
    }
    list
}

fn hashed(list: &ChildList) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    list.hash(&mut hasher);
    hasher.finish()
}

fn parent(arena: &FragmentArena, children: ChildList) -> FragmentId {
    arena.insert(Fragment {
        children,
        ..Default::default()
    })
}

#[test]
fn a_frames_children_are_the_list_made_in_one_call_and_take_their_references_as_placed() {
    for count in [0, 1, 31, 32, 33, 256, 257, 1_000, 2_049] {
        let arena = FragmentArena::default();
        let children = leaves(&arena, 0, count);
        let mut list = written(&arena, &children);
        assert!((0..count).all(|at| list.get(at) == Some(&children[at])));
        assert_eq!(list.get(count), None);
        // A list being written is the list its copy is, which holds nothing.
        let copy = list.clone();
        assert!(list == copy, "a list of {count} is unequal to its copy");
        assert_eq!(hashed(&list), hashed(&copy), "{count} children");
        drop(copy);
        // Each child took its reference when it was placed: with its own given back,
        // the list holds it still.
        for child in &children {
            arena.release(child.fragment);
        }
        let held = drained(&arena);
        assert_eq!(held, count, "references held of {count} placed");
        // A child placed may be moved before its list is published.
        let mut moved = children.clone();
        for at in (0..count).step_by(40) {
            list[at].x = LayoutUnit::from_raw(7);
            moved[at].offset.x = LayoutUnit::from_raw(7);
        }
        let id = parent(&arena, std::mem::take(&mut list));
        let published = arena.get(id).children.clone();
        assert!(published == ChildList::from(moved), "{count} children");
        assert!(list.is_empty(), "a list published is one not begun");
        // What it published is the fragment's: a copy of it holds nothing.
        drop(published);
        assert_eq!(drained(&arena), count + 1);
        assert_eq!(emptied(&arena, &[id], &[]), 0, "{count} children");
    }
}

/// A list written over a kept one is that list with the rows placed in their places, and
/// shares with it each chunk in which nothing changed. The kept list stands.
#[test]
fn a_list_written_over_a_kept_one_shares_the_chunks_it_keeps() {
    let arena = FragmentArena::default();
    let kept_children = leaves(&arena, 0, 4_102);
    let kept = parent(&arena, kept_children.clone().into());
    let kept_list = arena.get(kept).children.clone();
    let placed = leaves(&arena, 100_000, 700);
    // The rows placed and their first place.
    let mut one = kept_children[1_000..1_003].to_vec();
    one[1] = placed[0];
    let cases = [
        (vec![placed[0]], 1_000),
        (kept_children[40..300].to_vec(), 40),
        (one, 1_000),
        (placed.clone(), 2_000),
        (placed[..6].to_vec(), 4_096),
        (vec![], 0),
    ];
    let mut made = vec![kept];
    for (rows, first) in cases {
        let mut whole = kept_children.clone();
        whole[first..first + rows.len()].copy_from_slice(&rows);
        let mut list = kept_list.clone();
        for (at, &row) in (first..).zip(&rows) {
            list.replace(&arena, at, row);
        }
        // A list that is being written may be published, or written again first.
        let moved = whole[first].offset;
        list.replace(&arena, first, placed[699]);
        list.replace(&arena, first, whole[first]);
        assert_eq!(list[first], moved);
        made.push(parent(&arena, list));
        let children = arena.get(*made.last().unwrap()).children.clone();
        assert!(children.iter().eq(&whole), "{} rows at {first}", rows.len());
        for chunk in 0..children.len().div_ceil(CHUNK_SIZE) {
            let from = chunk * CHUNK_SIZE;
            let to = (from + CHUNK_SIZE).min(whole.len());
            // The place written twice is in a chunk of its own by then.
            let same = whole[from..to] == kept_children[from..to] && first / CHUNK_SIZE != chunk;
            assert_eq!(
                children.chunk_ptr_eq(&kept_list, chunk),
                same,
                "chunk {chunk} of {} rows at {first}",
                rows.len()
            );
        }
        assert!(arena.get(kept).children.iter().eq(&kept_children));
    }
    drop(kept_list);
    let all: Vec<_> = kept_children.into_iter().chain(placed).collect();
    assert_eq!(emptied(&arena, &made, &all), 0);
}

#[test]
fn a_list_dropped_before_its_fragment_is_made_gives_back_what_it_took_a_chunk_a_step() {
    let arena = FragmentArena::default();
    let children = leaves(&arena, 0, 1_000);
    let list = written(&arena, &children);
    let mut queue = arena.release_queue();
    // A copy of it holds nothing.
    drop(list.clone());
    assert!(queue.is_empty());
    drop(list);
    // The drop queues the list whole; the steps take its 32 chunks and their children.
    let mut steps = 0;
    while queue.drain(1) != 0 {
        steps += 1;
    }
    assert!((1_000..1_100).contains(&steps), "released in {steps} steps");
    // Over a kept list: the chunks shared are the kept fragment's still.
    let kept = parent(&arena, children.clone().into());
    let placed = leaves(&arena, 5_000, 600);
    let mut list = arena.get(kept).children.clone();
    for (at, &row) in (300..).zip(&placed) {
        list.replace(&arena, at, row);
    }
    drop(list);
    assert_eq!(drained(&arena), 1_601);
    assert!(arena.get(kept).children.iter().eq(&children));
    let all: Vec<_> = children.into_iter().chain(placed).collect();
    let held = emptied(&arena, &[kept], &all);
    assert_eq!(held, 0, "a dropped list kept {held} fragments");
}

/// A list dropped after its arena has nothing to give back.
#[test]
fn a_list_outlives_its_arena() {
    let arena = FragmentArena::default();
    let list = written(&arena, &leaves(&arena, 0, 100));
    drop(arena);
    drop(list);
}

/// What a development build refuses of a list's writer.
#[cfg(debug_assertions)]
mod misuse {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    fn refused(words: &str, call: impl FnOnce()) {
        let refusal = catch_unwind(AssertUnwindSafe(call)).expect_err("nothing refused the call");
        let said = refusal.downcast_ref::<String>().map(String::as_str);
        assert_eq!(said.or(refusal.downcast_ref().copied()), Some(words));
    }

    #[test]
    fn a_child_placed_in_a_list_that_is_not_being_written() {
        let arena = FragmentArena::default();
        let children = leaves(&arena, 0, 40);
        let words = "a child placed in a list that is not being written";
        let mut made: ChildList = children[..39].to_vec().into();
        refused(words, || made.extend([(&arena, children[39])]));
        let id = parent(&arena, written(&arena, &children[..39]));
        let mut kept = arena.get(id).children.clone();
        refused(words, || kept.extend([(&arena, children[39])]));
    }

    #[test]
    fn a_child_placed_in_an_arena_that_does_not_hold_its_list() {
        let (arena, other) = (FragmentArena::default(), FragmentArena::default());
        let children = leaves(&arena, 0, 40);
        let strange = leaves(&other, 0, 1);
        let mut list = written(&arena, &children);
        let words = "a child placed in an arena that does not hold its list";
        refused(words, || list.extend([(&other, strange[0])]));
        refused(words, || list.replace(&other, 3, strange[0]));
        refused(words, || {
            other.insert(Fragment {
                children: std::mem::take(&mut list),
                ..Default::default()
            });
        });
    }
}
