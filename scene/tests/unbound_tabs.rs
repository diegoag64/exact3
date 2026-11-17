//! An unbound visit belongs to no presented outlet; a pending entry names its outlet.
#![cfg(exact_native)]
use exact_scene::*;
fn scene(unbound: bool) -> Snapshot {
    let mut t = Tables::default();
    t.roots = vec![9];
    t.items = vec![
        Item {
            node: Node { node: 9, generation: 1, kind: Kind::Box as u32, ..Default::default() },
            children: vec![1],
        },
        Item {
            node: Node { node: 1, generation: 1, kind: Kind::Box as u32, ..Default::default() },
            children: vec![],
        },
    ];
    for (visit, node, outlet) in [(1, 1, 9), (2, 0, if unbound { 0 } else { 9 })] {
        t.sides.entries.insert(
            visit,
            (
                Entry { visit, node, outlet, order: visit as u32, ..Default::default() },
                String::new(),
            ),
        );
    }
    let mut s = Snapshot::default();
    s.apply(&Producer::new(1, 1).unwrap().next(t).unwrap().unwrap()).unwrap();
    s
}
#[test]
fn unvisited_tab_does_not_cover_the_selected_outlet() {
    assert!(!scene(true).inert(1));
}
#[test]
fn seeded_pending_entry_in_the_selected_outlet_covers_it() {
    assert!(scene(false).inert(1));
}
