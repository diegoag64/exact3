//! Rows staged for entities a spawn will make (LLP 1183.004 K22): the handles the
//! allocator gives next, read without taking them; rows read from canonical bytes
//! apart from the store, each at its entity's ordinal in the batch, and refused
//! there with nothing written; then committed, the batch spawned and each row
//! moved once into its column. A staging of another store, or one the store has
//! moved past, is refused before anything is read or written. Run under Miri by
//! `scripts/miri`.

use exact_game_data::{fnv1a, Cap, Data, DecodeError, Reader, Shape, Writer};
use exact_game_store::*;
use std::rc::Rc;

const LIST: ListId = ListId(1);

macro_rules! component {
    ($ty:ident, $index:expr, $class:ident) => {
        impl Component for $ty {
            const ID: u64 = fnv1a(stringify!($ty).as_bytes());
            const LIST: ListId = LIST;
            const INDEX: u32 = $index;
            const CLASS: Class = Class::$class;
            const LISTED: Listed = Listed::by_the_list_macro();
        }
        impl Stored for $ty {}
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place(u32);

/// A row that owns an allocation, so a row moved twice or dropped twice is a
/// fault Miri reports.
#[derive(Clone, Debug, PartialEq)]
struct Name(String, Rc<()>);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cache(u32);

/// A row of no bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark;

/// A row with padding between its fields.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Padded(u8, u64);

/// A row that owns two allocations, whose decode can fail after the first.
#[derive(Clone, Debug, PartialEq)]
struct Pair(String, String);

component!(Place, 0, Saved);
component!(Name, 1, Saved);
component!(Cache, 2, Derived);
component!(Mark, 3, Saved);
component!(Padded, 4, Saved);
component!(Pair, 5, Saved);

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

impl Data for Name {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.0);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Name(r.str()?.to_owned(), Rc::new(())))
    }
    fn shape() -> Shape {
        Shape::Str(Cap::NONE)
    }
}

impl Data for Mark {
    fn encode(&self, _: &mut Writer) {}
    fn decode(_: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Mark)
    }
    fn shape() -> Shape {
        Shape::Array(Box::new(Shape::U8), 0)
    }
}

impl Data for Padded {
    fn encode(&self, w: &mut Writer) {
        w.u8(self.0);
        w.u64(self.1);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Padded(r.u8()?, r.u64()?))
    }
    fn shape() -> Shape {
        Shape::U64
    }
}

impl Data for Pair {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.0);
        w.str(&self.1);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Pair(r.str()?.to_owned(), r.str()?.to_owned()))
    }
    fn shape() -> Shape {
        Shape::Str(Cap::NONE)
    }
}

fn store(rows: usize) -> Store {
    let kinds = vec![
        Kind::saved::<Place>(Place::ID, "Place", rows),
        Kind::saved_owned::<Name>(Name::ID, "Name", rows),
        Kind::derived::<Cache>(Cache::ID, "Cache", rows),
        Kind::saved::<Mark>(Mark::ID, "Mark", rows),
        Kind::saved::<Padded>(Padded::ID, "Padded", rows),
        Kind::saved_owned::<Pair>(Pair::ID, "Pair", rows),
    ];
    Store::new(rows, vec![(LIST, kinds)])
}

/// Everything a refused stage must leave as it was: the allocator and each
/// saved column, encoded.
fn state(s: &Store) -> Vec<u8> {
    let (mut w, at) = (Writer::new(), std::panic::Location::caller());
    s.encode_allocator(&mut w, at);
    for c in [0, 1, 3, 4, 5] {
        s.columns()[c].encode(&mut w, at);
    }
    w.into_bytes()
}

fn bytes<T: Data>(value: &T) -> Vec<u8> {
    exact_game_data::encode(value)
}

/// A store with free indexes below its end: 0..10 made, 2, 3 and 7 despawned.
fn holed(rows: usize) -> (Store, Vec<Entity>) {
    let mut s = store(rows);
    let made: Vec<Entity> = (0..10).map(|i| s.spawn(Place(i))).collect();
    for i in [7, 2, 3] {
        assert!(s.despawn(made[i]));
    }
    (s, made)
}

/// What `upcoming` gives, against what `n` spawns take.
fn upcoming_is_what_spawns_take() -> Result<(), String> {
    for rows in [64, 512] {
        let (mut s, _) = holed(rows);
        let before = state(&s);
        let mut next = Vec::new();
        assert!(s.upcoming(5, &mut next));
        if state(&s) != before {
            return Err("reading the next handles took them".into());
        }
        let taken: Vec<Entity> = (0..5).map(|_| s.spawn(())).collect();
        if next != taken {
            return Err(format!("upcoming {next:?}, spawned {taken:?}"));
        }
    }
    Ok(())
}

#[test]
fn the_next_handles_are_read_without_taking_them() {
    upcoming_is_what_spawns_take().unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_next_handles_that_skip_the_free_indexes_are_refused() {
    let (s, _) = holed(64);
    s.work().inject(Fault::UpcomingSkipsFree);
    let mut next = Vec::new();
    assert!(s.upcoming(5, &mut next));
    let (mut plain, _) = holed(64);
    let taken: Vec<Entity> = (0..5).map(|_| plain.spawn(())).collect();
    assert_ne!(next, taken, "the seed must give other handles");
}

#[test]
fn an_entity_space_with_no_room_refuses_and_gives_nothing() {
    let (s, _) = holed(64);
    let mut next = Vec::new();
    assert!(!s.upcoming(u32::MAX, &mut next));
    assert!(next.is_empty());
    // Three free indexes and every fresh one below the end of the space.
    assert!(!s.upcoming(u32::MAX - 10 + 3 + 1, &mut next));
    assert!(next.is_empty());
}

/// Stages `rows` through `through` for the batch's ordinals, each a value's
/// bytes.
fn stage<T: Data + Component>(through: &Store, staged: &mut Staged, rows: &[(u32, T)]) {
    for (k, value) in rows {
        let slot = through.slot::<T>();
        through.stage(staged, slot, *k, &bytes(value)).unwrap();
    }
}

#[test]
fn staged_rows_are_committed_each_once_in_their_columns() {
    for rows in [64, 512] {
        let (mut s, made) = holed(rows);
        let mut staged = s.staging(4).unwrap();
        let next: Vec<Entity> = (0..4).map(|k| staged.entity(k)).collect();
        for k in 0..4u32 {
            let named = Name("x".repeat(k as usize + 1), Rc::new(()));
            stage(&s, &mut staged, &[(k, named)]);
            stage(&s, &mut staged, &[(k, Place(100 + k))]);
            stage(&s, &mut staged, &[(k, Mark)]);
            stage(
                &s,
                &mut staged,
                &[(k, Padded(k as u8, u64::MAX - k as u64))],
            );
        }
        let before = s.revision();
        assert_eq!(s.commit(staged), next);
        for (k, e) in next.iter().enumerate() {
            assert_eq!(*s.require::<Place>(*e), Place(100 + k as u32));
            assert_eq!(s.require::<Name>(*e).0, "x".repeat(k + 1));
            assert_eq!(*s.require::<Mark>(*e), Mark);
            assert_eq!(
                *s.require::<Padded>(*e),
                Padded(k as u8, u64::MAX - k as u64)
            );
        }
        let marked: Vec<Entity> = s.changed::<Name>(before).collect();
        assert_eq!(marked, next, "each installed row is marked");
        assert_eq!(*s.require::<Place>(made[9]), Place(9));
        // Taken out and dropped once each, and the store's own drop drops the rest.
        for e in &next {
            assert!(s.despawn(*e));
        }
    }
}

#[test]
fn a_refused_stage_writes_nothing_and_staged_rows_never_committed_are_dropped() {
    let (s, _) = holed(64);
    let before = state(&s);
    let mut staged = s.staging(2).unwrap();
    let name = s.slot::<Name>();
    let ok = bytes(&Name("kept".into(), Rc::new(())));
    s.stage(&mut staged, name, 0, &ok).unwrap();
    let cut = &ok[..ok.len() - 1];
    let long = [&ok[..], &[0]].concat();
    let pair = bytes(&Pair("first".into(), "second".into()));
    let refused = [
        // Bytes the reader refuses.
        s.stage(&mut staged, name, 1, cut),
        // Bytes past the value.
        s.stage(&mut staged, name, 1, &long),
        // A row staged twice.
        s.stage(&mut staged, name, 0, &ok),
        // A derived column.
        s.stage(&mut staged, s.slot::<Cache>(), 1, &ok),
        // An owned field read, and the next refused.
        s.stage(&mut staged, s.slot::<Pair>(), 1, &pair[..pair.len() - 1]),
    ];
    for (i, r) in refused.iter().enumerate() {
        assert!(r.is_err(), "case {i} was staged");
    }
    assert_eq!(state(&s), before);
    drop(staged);
    assert_eq!(state(&s), before);
}

/// Store A's column holds bytes and B's words, at the same slot: rows staged
/// through B into A's staging would be written past A's page.
#[test]
fn a_staging_of_another_store_is_refused_before_any_row_is_read() {
    let a = Store::new(64, vec![(LIST, vec![Kind::saved::<u8>(1, "small", 64)])]);
    let mut b = Store::new(64, vec![(LIST, vec![Kind::saved::<u64>(1, "wide", 64)])]);
    let mut staged = a.staging(64).unwrap();
    a.stage(&mut staged, 0, 0, &[1]).unwrap();
    let wide = 7u64.to_le_bytes();
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        b.stage(&mut staged, 0, 63, &wide)
    }));
    let message = *refused.unwrap_err().downcast::<&str>().unwrap();
    assert!(message.contains("another store"), "{message}");
    let committed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| b.commit(staged)));
    assert!(committed.is_err());
    assert_eq!(b.len(), 0, "nothing spawned in the other store");
}

/// A staging the store has moved past (an entity spawned and despawned since)
/// is refused with nothing spawned.
/// A staging keeps the addressing it was made with. With the seed read at each
/// use, a fault injected after a row was staged sent the commit to a page the
/// staging never made.
#[test]
#[cfg(debug_assertions)]
fn a_fault_injected_after_a_row_is_staged_does_not_move_the_row() {
    let mut s = store(64);
    for i in 0..64 {
        s.spawn((Place(i),));
    }
    let mut staged = s.staging(1).unwrap();
    let next = staged.entity(0);
    stage(&s, &mut staged, &[(0, Place(7))]);
    stage(&s, &mut staged, &[(0, Name("kept".into(), Rc::new(())))]);
    s.work().inject(Fault::StagedByIndex);
    assert_eq!(s.commit(staged), [next]);
    assert_eq!(*s.require::<Place>(next), Place(7));
    assert_eq!(s.require::<Name>(next).0, "kept");
}

#[test]
fn a_staging_the_store_moved_past_is_refused_with_nothing_written() {
    let (mut s, _) = holed(64);
    let staged = s.staging(1).unwrap();
    let e = s.spawn(());
    assert!(s.despawn(e));
    let before = state(&s);
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.commit(staged)));
    let message = *refused.unwrap_err().downcast::<&str>().unwrap();
    assert!(
        message.contains("changed after its staging began"),
        "{message}"
    );
    assert_eq!(state(&s), before);
}

/// Rows committed into a page a capture shares: the capture reads its rows as
/// they were.
#[test]
fn a_commit_into_a_page_a_capture_shares_leaves_the_capture_as_it_was() {
    let (mut s, made) = holed(64);
    let named: Vec<Entity> = made[..2].to_vec();
    for (i, e) in named.iter().enumerate() {
        s.insert(*e, Name(format!("old{i}"), Rc::new(())));
    }
    let capture = s.capture();
    let mut staged = s.staging(3).unwrap();
    for k in 0..3u32 {
        stage(
            &s,
            &mut staged,
            &[(k, Name(format!("new{k}"), Rc::new(())))],
        );
    }
    let next = s.commit(staged);
    let then = Store::open(&capture);
    for e in &next {
        assert!(then.get::<Name>(*e).is_none());
        assert_eq!(s.require::<Name>(*e).0[..3], *"new");
    }
    for (i, e) in named.iter().enumerate() {
        assert_eq!(then.require::<Name>(*e).0, format!("old{i}"));
    }
}

/// A commit that panics after its first row: that row is the store's, every
/// other row is dropped once by the staging, and the store is usable after.
#[cfg(debug_assertions)]
#[test]
fn seeded_a_commit_that_panics_drops_each_row_once_and_leaves_the_store_usable() {
    let (mut s, _) = holed(64);
    let mut staged = s.staging(3).unwrap();
    for k in 0..3u32 {
        stage(
            &s,
            &mut staged,
            &[(k, Name(format!("row{k}"), Rc::new(())))],
        );
    }
    let next: Vec<Entity> = (0..3).map(|k| staged.entity(k)).collect();
    s.work().inject(Fault::CommitPanics);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.commit(staged)));
    assert!(r.is_err(), "the seed panics");
    assert!(s.poisoned().is_none());
    assert_eq!(s.require::<Name>(next[0]).0, "row0");
    assert!(s.get::<Name>(next[1]).is_none() && s.get::<Name>(next[2]).is_none());
    for e in &next {
        assert!(s.despawn(*e));
    }
    let e = s.spawn(Name("after".into(), Rc::new(())));
    assert_eq!(s.require::<Name>(e).0, "after");
}
