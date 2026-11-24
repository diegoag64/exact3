//! The store's last invariant: a panic in a component's `Clone` or `Drop`, or a
//! call from one back into the store, poisons the store. Each sequence here ends
//! with the store refusing every call by naming what poisoned it, with none of a
//! component's code run when it is dropped, and with a capture taken beforehand
//! opening to the state it had. These run under Miri (`scripts/miri`), which is
//! told to allow what a poisoned store leaks.

use exact_game_data::{fnv1a, Data, DecodeError, Reader, Shape, Writer};
use exact_game_store::*;
use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe, Location};
use std::rc::Rc;

const LIST: ListId = ListId(9);

macro_rules! component {
    ($ty:ident, $index:expr) => {
        impl Component for $ty {
            const ID: u64 = fnv1a(stringify!($ty).as_bytes());
            const LIST: ListId = LIST;
            const INDEX: u32 = $index;
            const CLASS: Class = Class::Saved;
            const LISTED: Listed = Listed::by_the_list_macro();
        }
        impl Stored for $ty {}
    };
}

/// A saved row of one string.
macro_rules! text {
    ($ty:ident) => {
        impl Data for $ty {
            fn encode(&self, w: &mut Writer) {
                w.str(&self.0);
            }
            fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
                Ok($ty(r.str()?.to_owned()))
            }
            fn shape() -> Shape {
                Shape::Str(exact_game_data::Cap::NONE)
            }
        }
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place(u32);

impl Data for Place {
    fn encode(&self, w: &mut Writer) {
        w.u32(self.0);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        r.u32().map(Place)
    }
    fn shape() -> Shape {
        Shape::U32
    }
}

thread_local! {
    /// How many times a component's `Clone` has run, and its `Drop`.
    static CLONES: Cell<u32> = const { Cell::new(0) };
    static DROPS: Cell<u32> = const { Cell::new(0) };
    /// The next drop of a `Fragile` panics.
    static PANIC_ON_DROP: Cell<bool> = const { Cell::new(false) };
    /// The clone of a `Fragile` after this many more panics.
    static PANIC_ON_CLONE: Cell<Option<u32>> = const { Cell::new(None) };
    /// What the next clone or drop of a `Fragile` calls first, once.
    static HOOK: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

fn calls() -> (u32, u32) {
    (CLONES.get(), DROPS.get())
}

fn count(calls: &'static std::thread::LocalKey<Cell<u32>>) {
    calls.set(calls.get() + 1);
}

/// A row that owns an allocation, and whose `Clone` and `Drop` panic or call
/// back when told to.
struct Fragile(String);

impl Clone for Fragile {
    fn clone(&self) -> Fragile {
        count(&CLONES);
        HOOK.take().into_iter().for_each(|hook| hook());
        let armed = PANIC_ON_CLONE.get();
        PANIC_ON_CLONE.set(armed.and_then(|left| left.checked_sub(1)));
        assert!(armed != Some(0), "a clone panics");
        Fragile(self.0.clone())
    }
}

impl Drop for Fragile {
    fn drop(&mut self) {
        count(&DROPS);
        HOOK.take().into_iter().for_each(|hook| hook());
        assert!(!PANIC_ON_DROP.replace(false), "a drop panics");
    }
}

/// A row in the column before `Fragile`'s, and one in the column after it.
macro_rules! counted {
    ($ty:ident) => {
        struct $ty(String);

        impl Clone for $ty {
            fn clone(&self) -> $ty {
                count(&CLONES);
                $ty(self.0.clone())
            }
        }

        impl Drop for $ty {
            fn drop(&mut self) {
                count(&DROPS);
            }
        }
    };
}

counted!(Before);
counted!(After);
text!(Before);
text!(Fragile);
text!(After);
component!(Place, 0);
component!(Before, 1);
component!(Fragile, 2);
component!(After, 3);

fn store() -> Store {
    let kinds = vec![
        Kind::saved::<Place>(Place::ID, "Place", 64),
        Kind::saved_owned::<Before>(Before::ID, "Before", 64),
        Kind::saved_owned::<Fragile>(Fragile::ID, "Fragile", 64),
        Kind::saved_owned::<After>(After::ID, "After", 64),
    ];
    Store::new(64, vec![(LIST, kinds)])
}

fn fragile(text: &str) -> Fragile {
    Fragile(text.to_string())
}

/// What a store holds, as a hash sees it: how many entities are alive, the
/// allocator's root and each column's, with nothing cached.
#[track_caller]
fn state(s: &Store) -> Vec<u64> {
    let (scratch, at) = (&mut Writer::new(), Location::caller());
    let mut state = vec![s.len() as u64, s.allocator_root(scratch, false, at)];
    state.extend(s.columns().iter().map(|c| c.root(scratch, false, at)));
    state
}

fn said(panic: Box<dyn std::any::Any + Send>) -> String {
    let text = panic.downcast_ref::<String>().cloned();
    text.or(panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// What a call that must panic said.
fn panics(call: impl FnOnce()) -> Result<String, String> {
    let panicked = catch_unwind(AssertUnwindSafe(call));
    panicked.err().map(said).ok_or("nothing panicked".into())
}

const FIRST: Entity = Entity {
    index: 0,
    generation: 0,
};

/// A call by its name.
type Named<F> = (&'static str, F);

/// Every call a store takes through `&self`.
const SHARED: &[Named<fn(&Store)>] = &[
    ("len", |s| {
        let _ = s.is_empty();
    }),
    ("at", |s| {
        let _ = s.at(0);
    }),
    ("alive", |s| {
        let _ = s.alive(FIRST);
    }),
    ("has", |s| {
        let _ = s.has::<Place>(FIRST);
    }),
    ("get", |s| {
        let _ = s.get::<Place>(FIRST);
    }),
    ("get_mut", |s| {
        let _ = s.get_mut::<Fragile>(FIRST);
    }),
    ("query", |s| {
        let _ = s.query::<&Place>().iter().count();
    }),
    ("pages", |s| {
        let _ = s.pages::<Place>();
    }),
    ("changed", |s| {
        let _ = s.changed::<Place>(Revision(0)).count();
    }),
    ("marked", |s| {
        let _ = s.marked::<Place>(Revision(0)).count();
    }),
    ("changed_pages", |s| {
        let _ = s.changed_pages::<Place>(Revision(0)).count();
    }),
    ("revision", |s| {
        let _ = s.revision();
    }),
    ("mark", |s| {
        let _ = s.mark();
    }),
    ("read_only", |s| {
        let _ = s.read_only();
    }),
    ("frozen", |s| {
        let _ = s.frozen();
    }),
    ("columns", |s| {
        let _ = s.columns();
    }),
    ("allocator_root", |s| {
        let _ = s.allocator_root(&mut Writer::new(), false, Location::caller());
    }),
    ("encode_allocator", |s| {
        s.encode_allocator(&mut Writer::new(), Location::caller())
    }),
    ("decode_allocator", |s| {
        let _ = s.decode_allocator(&mut Reader::new(&[0; 12]));
    }),
];

/// A call on a store held whole, given a capture of it.
type Exclusive = fn(&mut Store, &Capture);

/// Every call a store takes through `&mut self`.
const EXCLUSIVE: &[Named<Exclusive>] = &[
    ("spawn", |s, _| {
        let _ = s.spawn(Place(0));
    }),
    ("despawn", |s, _| {
        let _ = s.despawn(FIRST);
    }),
    ("insert", |s, _| s.insert(FIRST, Place(0))),
    ("remove", |s, _| {
        let _ = s.remove::<Place>(FIRST);
    }),
    ("clear", |s, _| s.clear(0)),
    ("capture", |s, _| {
        let _ = s.capture();
    }),
    ("restore", |s, capture| {
        let _ = s.restore(capture);
    }),
];

/// Requires `call` to be refused by a poisoned store that names `what` it was
/// doing, and to which component, when it was poisoned.
fn refused(what: &str, name: &str, call: impl FnOnce()) -> Result<(), String> {
    let why = panics(call).map_err(|_| format!("`{name}` was not refused"))?;
    match why.contains("the store is poisoned") && why.contains(what) {
        true => Ok(()),
        false => Err(format!("`{name}` was refused without naming {what}: {why}")),
    }
}

/// A poisoned store refuses every call through `&self`.
fn refuses(s: &Store, what: &str) -> Result<(), String> {
    let mut calls = SHARED.iter();
    calls.try_for_each(|(name, call)| refused(what, name, || call(s)))
}

/// Dropping a poisoned store runs no `Clone` and no `Drop` of a component.
fn drops_nothing(s: Store) -> Result<(), String> {
    let before = calls();
    drop(s);
    match calls() == before {
        true => Ok(()),
        false => Err("dropping the poisoned store ran a component's `Clone` or `Drop`".into()),
    }
}

/// A capture taken before the store was poisoned opens to the state it had, in
/// a store that is written, grown and dropped like any other.
fn opens(capture: Capture, before: &[u64]) -> Result<(), String> {
    let mut opened = Store::open(&capture);
    drop(capture);
    if state(&opened) != before {
        return Err("the capture taken before does not open to the state it had".into());
    }
    let entity = opened.spawn((Place(7), fragile("new"), After("new".into())));
    opened
        .query::<&mut Fragile>()
        .for_each(|mut row| row.0.push('!'));
    match opened.despawn(entity) && state(&opened) != before {
        true => Ok(()),
        false => Err("the store opened over the capture does not go on".into()),
    }
}

/// What every sequence ends with.
fn ends(mut s: Store, capture: Capture, before: &[u64], what: &str) -> Result<(), String> {
    refuses(&s, what)?;
    let mut calls = EXCLUSIVE.iter();
    calls.try_for_each(|(name, call)| refused(what, name, || call(&mut s, &capture)))?;
    drops_nothing(s)?;
    opens(capture, before)
}

// A `Drop` that panics.

/// A store whose despawn of an entity was interrupted by the drop of its
/// `Fragile`, with a capture taken before and the state it had. `seeded`: the
/// store forgets that it is poisoned.
fn despawned_through_a_panic(seeded: bool) -> (Store, Capture, Vec<u64>) {
    let mut s = store();
    let entity = s.spawn((Place(1), fragile("panics"), After("after".into())));
    let (capture, before) = (s.capture(), state(&s));
    // A row the capture does not hold, which only this store could drop.
    s.spawn(fragile("later"));
    #[cfg(debug_assertions)]
    if seeded {
        // SAFETY: the store is whole here but for the rows of the entity being
        // despawned, which are read by nothing below: the row whose drop panicked
        // left its column first, and the row after it is the capture's too.
        unsafe { s.work().inject_unsound(Fault::ForgetPoison) };
    }
    let _ = seeded;
    let (clones, drops) = calls();
    PANIC_ON_DROP.set(true);
    panics(|| {
        let _ = s.despawn(entity);
    })
    .expect("the drop panics");
    // One row was dropped. The row in the column after it was not: nothing of a
    // component's runs once one has panicked.
    assert_eq!(calls(), (clones, drops + 1));
    (s, capture, before)
}

#[test]
fn a_drop_that_panics_in_a_despawn_poisons_the_store() {
    let (s, capture, before) = despawned_through_a_panic(false);
    ends(s, capture, &before, "removing a row of `Fragile`").unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_store_that_forgets_it_is_poisoned_is_refused() {
    let (s, _capture, _) = despawned_through_a_panic(true);
    let refused = refuses(&s, "removing a row of `Fragile`").unwrap_err();
    assert!(refused.contains("`len` was not refused"), "{refused}");
    let refused = drops_nothing(s).unwrap_err();
    assert!(refused.contains("ran a component's"), "{refused}");
}

#[test]
fn a_drop_that_panics_in_an_insert_over_a_row_or_a_clear_poisons_the_store() {
    type Change = fn(&mut Store, Entity);
    let changes: [(&str, Change); 2] = [
        ("replacing a row of `Fragile`", |s, entity| {
            s.insert(entity, fragile("new"))
        }),
        ("clearing `Fragile`", |s, _| s.clear(2)),
    ];
    for (what, change) in changes {
        let mut s = store();
        let entity = s.spawn((fragile("old"), After("after".into())));
        let (capture, before) = (s.capture(), state(&s));
        // The write makes the page this store's alone, so its rows are dropped here.
        s.require_mut::<Fragile>(entity).0.push('!');
        let (clones, drops) = calls();
        PANIC_ON_DROP.set(true);
        panics(|| change(&mut s, entity)).expect("the drop panics");
        assert_eq!(calls(), (clones, drops + 1), "{what}");
        ends(s, capture, &before, what).unwrap();
    }
}

#[test]
fn a_drop_that_panics_in_a_restore_poisons_the_store() {
    let mut s = store();
    let first = s.spawn((fragile("first"), After("after".into())));
    let (small, before_small) = (s.capture(), state(&s));
    s.spawn(Place(2));
    let (large, before_large) = (s.capture(), state(&s));
    s.restore(&small);
    // The writes make a page of each column this store's alone.
    s.require_mut::<Fragile>(first).0.push('!');
    s.require_mut::<After>(first).0.push('!');
    let (clones, drops) = calls();
    PANIC_ON_DROP.set(true);
    panics(|| {
        let _ = s.restore(&large);
    })
    .expect("the drop panics");
    // The page of the column after is not released.
    assert_eq!(calls(), (clones, drops + 1));
    ends(s, large, &before_large, "restoring over `Fragile`").unwrap();
    opens(small, &before_small).unwrap();
}

/// Releases two pages of `Fragile` that writes replaced and that nothing else
/// holds, with `arm` called just before. A query over `Fragile` that matches
/// none of the rows written keeps both pages until it is dropped, so they are
/// released as its holds are.
fn two_replaced_pages_are_released(arm: impl FnOnce(&Rc<Store>)) {
    let mut s = store();
    let rows: Vec<Entity> = (0..70)
        .map(|i| s.spawn((Place(i), fragile(&format!("row {i}")))))
        .collect();
    let (capture, before) = (s.capture(), state(&s));
    let write = |s: &Store| {
        for row in [rows[0], rows[69]] {
            s.require_mut::<Fragile>(row).0.push('!');
        }
    };
    // The store's own two pages, shared with a capture that is dropped below.
    write(&s);
    let passing = s.capture();
    let s = Rc::new(s);
    let mut query = s.query::<&Fragile>().without::<Place>();
    assert_eq!(query.iter().count(), 0);
    write(&s);
    drop(passing);
    arm(&s);
    let drops = DROPS.get();
    let why = panics(|| drop(query)).expect("the release panics");
    // The row whose drop panicked is the last a component's code is run for: the
    // rows after it, and the other page, are not dropped.
    assert_eq!(DROPS.get(), drops + 1, "{why}");
    let s = Rc::try_unwrap(s)
        .ok()
        .expect("nothing else holds the store");
    ends(
        s,
        capture,
        &before,
        "releasing a replaced page of `Fragile`",
    )
    .unwrap();
}

#[test]
fn a_drop_that_panics_as_replaced_pages_are_released_poisons_the_store() {
    two_replaced_pages_are_released(|_| PANIC_ON_DROP.set(true));
}

// A `Clone` that panics.

#[test]
fn a_clone_that_panics_in_a_page_copy_poisons_the_store() {
    // Each change, with the rows it drops before the copy panics: an insert drops
    // the value it was given, and a despawn its row of the column before.
    type Change = fn(&mut Store, Entity);
    let changes: [(&str, u32, Change); 5] = [
        ("a write through a guard", 0, |s, entity| {
            s.require_mut::<Fragile>(entity).0.push('!')
        }),
        ("a write through a query", 0, |s, _| {
            s.query::<&mut Fragile>()
                .for_each(|mut row| row.0.push('!'))
        }),
        ("an insert", 1, |s, entity| s.insert(entity, fragile("new"))),
        ("a remove", 0, |s, entity| {
            let _ = s.remove::<Fragile>(entity);
        }),
        ("a despawn", 1, |s, entity| {
            let _ = s.despawn(entity);
        }),
    ];
    for (change, dropped, write) in changes {
        let mut s = store();
        let rows: Vec<Entity> = (0..5)
            .map(|i| s.spawn((Before(format!("before {i}")), fragile(&format!("row {i}")))))
            .collect();
        let (capture, before) = (s.capture(), state(&s));
        // The third clone of the copy panics: two rows of the new page exist
        // then, and they are not dropped.
        PANIC_ON_CLONE.set(Some(2));
        let drops = DROPS.get();
        panics(|| write(&mut s, rows[4])).expect("the clone panics");
        assert_eq!(DROPS.get(), drops + dropped, "{change}");
        ends(s, capture, &before, "copying a page of `Fragile`").unwrap();
    }
}

// A `Clone` or a `Drop` that calls back into the store.

/// Writes a row of a page that a capture shares, with a `Clone` that asks the
/// store for another row of the page, to write it. `seeded`: the store forgets
/// that it is poisoned, and the `Clone` does not write the row it is given.
fn a_clone_that_reaches_back_is_refused(seeded: bool) -> Result<(), String> {
    let mut s = store();
    let (first, second) = (s.spawn(fragile("first")), s.spawn(fragile("second")));
    let (capture, before) = (s.capture(), state(&s));
    #[cfg(debug_assertions)]
    if seeded {
        // SAFETY: the `Clone` below takes its guard and does not write through it,
        // so the page being copied is not copied again.
        unsafe { s.work().inject_unsound(Fault::ForgetPoison) };
    }
    let s = Rc::new(s);
    let (store, reached) = (Rc::downgrade(&s), Rc::new(Cell::new(false)));
    let seen = reached.clone();
    HOOK.set(Some(Box::new(move || {
        let store = store.upgrade().expect("the store is alive");
        let mut row = store.get_mut::<Fragile>(second).expect("the row is there");
        seen.set(true);
        if !seeded {
            row.0.push('!');
        }
    })));
    // A query made before, and a column reached before, are refused as well.
    let (mut query, column) = (s.query::<&Place>(), &s.columns()[2]);
    let written = panics(|| s.require_mut::<Fragile>(first).0.push('!'));
    if reached.get() {
        return Err("a `Clone` that called back into its store was given a row".into());
    }
    let what = "copying a page of `Fragile`";
    let why = written?;
    if !(why.contains("the store is poisoned") && why.contains(what)) {
        return Err(format!("the call was not refused by name: {why}"));
    }
    refused(what, "Query::iter", || {
        let _ = query.iter().count();
    })?;
    refused(what, "Column::root", || {
        let _ = column.root(&mut Writer::new(), false, Location::caller());
    })?;
    refused(what, "Column::marked", || {
        let _ = column.marked(0).count();
    })?;
    drop(query);
    let s = Rc::try_unwrap(s)
        .ok()
        .expect("nothing else holds the store");
    ends(s, capture, &before, what)
}

#[test]
fn a_clone_that_calls_back_into_its_store_is_refused_and_poisons_it() {
    a_clone_that_reaches_back_is_refused(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_clone_that_is_given_a_row_of_the_page_being_copied_is_refused() {
    let refused = a_clone_that_reaches_back_is_refused(true).unwrap_err();
    assert!(refused.contains("was given a row"), "{refused}");
}

/// Writes a row of a page that a capture shares, with a `Clone` that asks its
/// store how many entities it holds, catches the refusal and returns. The write
/// does not go on: the refusal poisoned the store, caught or not.
fn a_clone_that_catches_its_refusal_poisons_the_store(fault: Option<Fault>) -> Result<(), String> {
    let mut s = store();
    let first = s.spawn(fragile("first"));
    let (capture, before) = (s.capture(), state(&s));
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| s.work().inject(fault));
    let _ = fault;
    let s = Rc::new(s);
    let (store, caught) = (Rc::downgrade(&s), Rc::new(Cell::new(false)));
    let seen = caught.clone();
    HOOK.set(Some(Box::new(move || {
        let store = store.upgrade().expect("the store is alive");
        let refused = panics(|| {
            store.len();
        });
        seen.set(refused.is_ok());
    })));
    let written = panics(|| s.require_mut::<Fragile>(first).0.push('!'));
    if !caught.get() {
        return Err("a `Clone` that called back into its store was not refused".into());
    }
    let what = "copying a page of `Fragile`";
    let why = written.map_err(|_| "the write went on after its `Clone` caught a refusal")?;
    if !(why.contains("the store is poisoned") && why.contains(what)) {
        return Err(format!("the write was not refused by name: {why}"));
    }
    let s = Rc::try_unwrap(s)
        .ok()
        .expect("nothing else holds the store");
    ends(s, capture, &before, what)
}

#[test]
fn a_clone_that_catches_the_refusal_of_its_call_back_still_poisons_the_store() {
    a_clone_that_catches_its_refusal_poisons_the_store(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_store_that_a_caught_refusal_leaves_whole_is_refused() {
    let seeded =
        a_clone_that_catches_its_refusal_poisons_the_store(Some(Fault::ReturnClearsPoison));
    let refused = seeded.unwrap_err();
    assert!(refused.contains("the write went on"), "{refused}");
}

#[test]
fn a_clone_that_writes_through_a_guard_taken_before_is_refused_and_poisons_the_store() {
    // The store is leaked, so that a guard on it can be kept where a `Clone`
    // finds it.
    let s: &'static mut Store = Box::leak(Box::new(store()));
    let (first, second) = (s.spawn(fragile("first")), s.spawn(fragile("second")));
    let (capture, before) = (s.capture(), state(s));
    let s: &'static Store = s;
    let mut held = s.get_mut::<Fragile>(second).expect("the row is there");
    HOOK.set(Some(Box::new(move || held.0.push('!'))));
    let what = "copying a page of `Fragile`";
    refused(what, "a write through the guard", || {
        s.require_mut::<Fragile>(first).0.push('!')
    })
    .unwrap();
    refuses(s, what).unwrap();
    opens(capture, &before).unwrap();
}

#[test]
fn a_drop_that_calls_back_into_its_store_is_refused_and_poisons_it() {
    two_replaced_pages_are_released(|s| {
        let store = Rc::downgrade(s);
        HOOK.set(Some(Box::new(move || {
            let store = store.upgrade().expect("the store is alive");
            store.len();
        })));
    });
}
