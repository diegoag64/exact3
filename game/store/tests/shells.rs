//! Typed rows through shared query and page shells, including padding and drop.

use exact_game_store::*;
use std::cell::Cell;
use std::rc::Rc;

#[repr(C, align(32))]
#[derive(Clone, Copy)]
struct Padded {
    byte: u8,
    wide: u64,
}

#[derive(Clone)]
struct Owned {
    value: String,
    drops: Rc<Cell<usize>>,
}

impl Drop for Owned {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

macro_rules! component {
    ($ty:ident, $index:expr) => {
        impl Component for $ty {
            const ID: u64 = $index + 1;
            const LIST: ListId = ListId(1);
            const INDEX: u32 = $index;
            const CLASS: Class = Class::Derived;
            const LISTED: Listed = Listed::by_the_list_macro();
        }
        impl Stored for $ty {}
    };
}

component!(Padded, 0);
component!(Owned, 1);

/// Which seeded failure a run carries.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(not(debug_assertions), allow(dead_code))]
enum Seed {
    None,
    ShortRun,
    DroppedMatch,
}

fn typed_pages(seed: Seed) -> Result<(), &'static str> {
    let drops = Rc::new(Cell::new(0));
    let kinds = vec![
        Kind::derived::<Padded>(Padded::ID, "Padded", 64),
        Kind::derived_owned::<Owned>(Owned::ID, "Owned", 64),
    ];
    let mut store = Store::new(64, vec![(ListId(1), kinds)]);
    let mut handles = Vec::new();
    for i in 0..130 {
        handles.push(store.spawn((
            Padded { byte: 7, wide: i },
            Owned {
                value: i.to_string(),
                drops: drops.clone(),
            },
        )));
    }
    let capture = store.capture();
    #[cfg(debug_assertions)]
    match seed {
        Seed::None => {}
        Seed::ShortRun => store.work().inject(Fault::DenseShortRun),
        Seed::DroppedMatch => store.work().inject(Fault::MatchDropsRow),
    }
    let _ = seed;
    store
        .query::<(&mut Padded, &mut Owned)>()
        .for_each_run(|_, (padded, owned)| {
            for (padded, owned) in padded.iter_mut().zip(owned) {
                padded.wide += 1;
                owned.value.push('!');
            }
        });
    // Each row is read by its entity, not through the matcher under test, and each
    // query must visit exactly the spawned entities, once each.
    let mut valid = true;
    let mut visited = Vec::new();
    store
        .query::<(&Padded, &Owned)>()
        .for_each_entity(|e, _| visited.push(e));
    valid &= visited == handles;
    for &e in &handles {
        let (p, o) = (store.get::<Padded>(e), store.get::<Owned>(e));
        valid &= p.is_some_and(|p| p.byte == 7 && p.wide == e.index as u64 + 1);
        valid &= o.is_some_and(|o| o.value == format!("{}!", e.index));
    }
    let before = Store::open(&capture);
    visited.clear();
    before
        .query::<(&Padded, &Owned)>()
        .for_each_entity(|e, _| visited.push(e));
    valid &= visited == handles;
    for &e in &handles {
        let (p, o) = (before.get::<Padded>(e), before.get::<Owned>(e));
        valid &= p.is_some_and(|p| p.byte == 7 && p.wide == e.index as u64);
        valid &= o.is_some_and(|o| o.value == e.index.to_string());
    }
    drop(before);
    drop(capture);
    drop(store);
    assert_eq!(drops.get(), 260, "each original and cloned row drops once");
    valid.then_some(()).ok_or("a typed row was not written")
}

#[test]
fn shared_shells_keep_padded_and_owned_rows_typed() {
    typed_pages(Seed::None).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn seeded_short_runs_are_refused_for_padded_and_owned_rows() {
    let refused = Err("a typed row was not written");
    assert_eq!(typed_pages(Seed::ShortRun), refused);
}

#[test]
#[cfg(debug_assertions)]
fn a_seeded_matcher_that_drops_a_row_is_refused() {
    let refused = Err("a typed row was not written");
    assert_eq!(typed_pages(Seed::DroppedMatch), refused);
}
