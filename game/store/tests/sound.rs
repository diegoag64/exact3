//! What makes the store sound, each invariant by a sequence of safe calls that
//! would break it. These run under Miri (`scripts/miri`). The last invariant, what
//! a panic in a component's `Clone` or `Drop` leaves, is in `tests/poison.rs`.

use exact_game_data::{fnv1a, Data, DecodeError, Reader, Shape, Writer};
use exact_game_store::*;
use std::mem::ManuallyDrop;
use std::panic::{catch_unwind, AssertUnwindSafe, Location};

const LIST: ListId = ListId(7);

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

/// A row with no drop glue that still owns an allocation.
#[derive(Clone)]
struct Loose(ManuallyDrop<String>);

component!(Place, 0);
component!(Loose, 1);

fn store() -> Store {
    let kinds = vec![
        Kind::saved::<Place>(Place::ID, "Place", 64),
        Kind::derived_owned::<Loose>(Loose::ID, "Loose", 64),
    ];
    Store::new(64, vec![(LIST, kinds)])
}

fn said(panic: Box<dyn std::any::Any + Send>) -> String {
    let text = panic.downcast_ref::<String>().cloned();
    text.or(panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

// No hash, save or page read while a row is held for writing.

/// Hashes, saves and reads by pages the column of `Place` while one of its rows is
/// held for writing, and requires each to be refused by name and by both lines.
fn a_held_row_refuses_readers_of_its_column(unchecked: bool) -> Result<(), String> {
    let mut s = store();
    let entity = s.spawn(Place(1));
    #[cfg(debug_assertions)]
    if unchecked {
        // SAFETY: the guard below is not dereferenced while the check is off.
        unsafe { s.work().inject_unsound(Fault::NoHoldCheck) };
    }
    let mut guard = s.get_mut::<Place>(entity).ok_or("no row")?;
    if !unchecked {
        guard.0 = 5;
    }
    let column = &s.columns()[0];
    type Reader<'a> = (&'a str, &'a dyn Fn());
    let readers: [Reader; 3] = [
        ("hashed", &|| {
            column.root(&mut Writer::new(), true, Location::caller());
        }),
        ("saved", &|| {
            column.encode(&mut Writer::new(), Location::caller())
        }),
        ("read by pages", &|| drop(s.pages::<Place>())),
    ];
    for (what, read) in readers {
        let refused = catch_unwind(AssertUnwindSafe(read));
        let why = refused
            .err()
            .map(said)
            .ok_or(format!("a held row's column was {what}"))?;
        let named = why.contains("`Place` is written by the borrow") && why.contains(what);
        if !named || why.matches("tests/sound.rs:").count() != 2 {
            return Err(format!("the refusal does not name both lines: {why}"));
        }
    }
    // The guard wrote before the refused hash and writes after it: the page's
    // cached hash is cleared all the same.
    guard.0 = 6;
    drop(guard);
    let root = |cached| column.root(&mut Writer::new(), cached, Location::caller());
    match root(true) == root(false) {
        true => Ok(()),
        false => Err("a write through a guard left a cached page hash".into()),
    }
}

#[test]
fn a_row_held_for_writing_refuses_a_hash_a_save_and_a_page_read() {
    a_held_row_refuses_readers_of_its_column(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_hash_that_takes_no_hold_is_refused() {
    let refused = a_held_row_refuses_readers_of_its_column(true).unwrap_err();
    assert!(
        refused.contains("a held row's column was hashed"),
        "{refused}"
    );
}

/// Writes a row of one page, hashes, and writes another row of that page: the
/// second write is the first since the hash, and must clear what the hash cached.
fn a_write_after_a_hash_clears_it(fault: Option<Fault>) -> Result<(), String> {
    let mut s = store();
    let entities: Vec<Entity> = (0..3u32).map(|i| s.spawn(Place(i))).collect();
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| s.work().inject(fault));
    let _ = fault;
    let root = |cached| s.columns()[0].root(&mut Writer::new(), cached, Location::caller());
    let mut seen = vec![root(true)];
    for entity in entities {
        s.require_mut::<Place>(entity).0 += 10;
        if root(true) != root(false) || seen.contains(&root(true)) {
            return Err("a write after a hash left the page's cached hash".into());
        }
        seen.push(root(true));
    }
    Ok(())
}

#[test]
fn a_page_is_hashed_again_after_each_write_that_follows_a_hash() {
    a_write_after_a_hash_clears_it(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_hash_that_leaves_its_page_prepared_is_refused() {
    let refused = a_write_after_a_hash_clears_it(Some(Fault::HashKeepsPrepared)).unwrap_err();
    assert!(refused.contains("left the page's cached hash"), "{refused}");
}

// A query that failed to take its holds takes them again or not at all.

/// A query whose two terms conflict is refused, and refused again when the first
/// refusal was caught: it never yields a row.
// The seeded fault parameter exists only while debug assertions are enabled.
fn a_refused_query_never_iterates(#[cfg(debug_assertions)] seeded: bool) -> Result<(), String> {
    let mut s = store();
    let entity = s.spawn(Place(1));
    #[cfg(debug_assertions)]
    if seeded {
        // SAFETY: the guards the query yields below are counted and never
        // dereferenced.
        unsafe { s.work().inject_unsound(Fault::KeepPartialHolds) };
    }
    let mut both = s.query::<(&mut Place, &mut Place)>();
    for attempt in 1..=2 {
        // Each row would come with two exclusive guards on it.
        let refused = catch_unwind(AssertUnwindSafe(|| both.iter().count()));
        let why = match refused {
            Ok(rows) => return Err(format!("attempt {attempt} iterated {rows} rows")),
            Err(panic) => said(panic),
        };
        if !why.contains("`Place` is written by the query") {
            return Err(format!("refused, but not by name: {why}"));
        }
    }
    drop(both);
    // The refused query holds nothing: its column can be written again.
    s.require_mut::<Place>(entity).0 = 2;
    let written = *s.require::<Place>(entity);
    match written == Place(2) {
        true => Ok(()),
        false => Err("the row was not written".into()),
    }
}

#[test]
fn a_query_refused_once_is_refused_again_and_never_yields() {
    #[cfg(debug_assertions)]
    a_refused_query_never_iterates(false).unwrap();
    #[cfg(not(debug_assertions))]
    a_refused_query_never_iterates().unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_refused_query_that_keeps_its_first_holds_is_refused() {
    let refused = a_refused_query_never_iterates(true).unwrap_err();
    assert!(refused.contains("attempt 2 iterated 1 rows"), "{refused}");
}

// A page is copied as bytes only for a `Copy` component.

#[test]
fn a_row_with_no_drop_glue_that_is_not_copy_is_cloned_by_a_page_copy() {
    let mut s = store();
    let first = s.spawn(Loose(ManuallyDrop::new("owned once".to_string())));
    let second = s.spawn(Loose(ManuallyDrop::new("another".to_string())));
    let capture = s.capture();
    let mut child = Store::open(&capture);
    drop(capture);
    // The child's write copies the page both stores share.
    child.require_mut::<Loose>(second).0.push('!');
    let (ours, theirs) = (s.remove::<Loose>(first), child.remove::<Loose>(first));
    let (ours, theirs) = (ours.unwrap().0, theirs.unwrap().0);
    assert_ne!(
        ours.as_ptr(),
        theirs.as_ptr(),
        "a page copy duplicated the bytes of a row that owns an allocation"
    );
    // Each store owns its row: both are freed, each once.
    drop((
        ManuallyDrop::into_inner(ours),
        ManuallyDrop::into_inner(theirs),
    ));
    for store in [&mut s, &mut child] {
        drop(ManuallyDrop::into_inner(
            store.remove::<Loose>(second).unwrap().0,
        ));
    }
}

// A query within the stated limit iterates.

/// Ten components of one shape, told apart by a number.
#[derive(Clone, Copy)]
struct Nth<const N: u32>(u32);

impl<const N: u32> Component for Nth<N> {
    const ID: u64 = 1_000 + N as u64;
    const LIST: ListId = ListId(8);
    const INDEX: u32 = N;
    const CLASS: Class = Class::Derived;
    const LISTED: Listed = Listed::by_the_list_macro();
}
impl<const N: u32> Stored for Nth<N> {}

type SixTerms<'a> = (
    &'a Nth<0>,
    &'a Nth<1>,
    &'a Nth<2>,
    &'a mut Nth<3>,
    Option<&'a Nth<4>>,
    &'a Nth<5>,
);

fn ten() -> (Store, Entity) {
    macro_rules! kinds {
        ($($n:literal)*) => { vec![$(Kind::derived::<Nth<$n>>(Nth::<$n>::ID, "Nth", 64)),*] };
    }
    let mut s = Store::new(64, vec![(ListId(8), kinds!(0 1 2 3 4 5 6 7 8 9))]);
    let first = (Nth::<0>(0), Nth::<1>(1), Nth::<2>(2), Nth::<3>(3));
    let rest = (Nth::<4>(4), Nth::<5>(5), Nth::<6>(6), Nth::<7>(7));
    let matching = s.spawn(first);
    let excluded = s.spawn(first);
    for entity in [matching, excluded] {
        let (e, f, g, h) = rest;
        s.insert(entity, e);
        s.insert(entity, f);
        s.insert(entity, g);
        s.insert(entity, h);
    }
    s.insert(excluded, Nth::<8>(8));
    (s, matching)
}

#[test]
fn a_query_of_six_terms_and_four_filters_iterates() {
    let (s, matching) = ten();
    let mut query = s
        .query::<SixTerms>()
        .with::<Nth<6>>()
        .with::<Nth<7>>()
        .without::<Nth<8>>()
        .without::<Nth<9>>();
    let found: Vec<(Entity, u32)> = query
        .iter()
        .map(|(entity, (a, b, c, mut d, e, f))| {
            d.0 += 10;
            (entity, a.0 + b.0 + c.0 + d.0 + e.map_or(0, |e| e.0) + f.0)
        })
        .collect();
    assert_eq!(found, [(matching, 1 + 2 + 13 + 4 + 5)]);
}

#[test]
fn a_fifth_filter_is_refused_where_it_is_added_naming_the_limit_and_the_fix() {
    let (s, _) = ten();
    let four = || {
        s.query::<&Nth<0>>()
            .with::<Nth<6>>()
            .with::<Nth<7>>()
            .without::<Nth<8>>()
            .without::<Nth<9>>()
    };
    let refused = catch_unwind(AssertUnwindSafe(|| drop(four().with::<Nth<1>>())));
    let why = said(refused.expect_err("a fifth filter was taken"));
    assert!(
        why.contains("at most four") && why.contains("test the fifth in the loop"),
        "{why}"
    );
}

// A page of a query's filter is kept while the query reads its presence words.

/// A query over `Nth<0>` with `Nth<1>` is part-way through a page when a write to
/// `Nth<1>`, on an entity the query does not match, replaces that page, and the
/// capture that shared it is dropped with the pool full, so a page that nothing
/// holds goes back to the allocator. The query then reads the page's next
/// presence word. `refined`: the query is iterated before it is given its filter.
fn a_filter_column_is_held_like_a_term(fault: Option<Fault>, refined: bool) -> Result<(), String> {
    let kinds = vec![
        Kind::derived::<Nth<0>>(Nth::<0>::ID, "Nth", 512),
        Kind::derived::<Nth<1>>(Nth::<1>::ID, "Nth", 512),
    ];
    let mut s = Store::new(512, vec![(ListId(8), kinds)]);
    // Two entities the query matches, in two presence words of one page, and one
    // between them that it does not.
    let first = s.spawn((Nth::<0>(0), Nth::<1>(1)));
    let other = s.spawn(Nth::<1>(1));
    (2..64).for_each(|_| {
        s.spawn(());
    });
    let last = s.spawn((Nth::<0>(64), Nth::<1>(65)));
    // Each capture is left holding a page of `Nth<1>` alone by the write after
    // it: dropping all but one fills the pool. The seeded query stops before a
    // page is released, and needs none.
    let mut passing: Vec<Capture> = (0..if fault.is_some() { 1 } else { 1025 })
        .map(|_| {
            let capture = s.capture();
            s.require_mut::<Nth<1>>(other).0 += 1;
            capture
        })
        .collect();
    let spare = passing.pop();
    drop(passing);
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        // SAFETY: no page is released below while the query is iterated.
        unsafe { s.work().inject_unsound(fault) };
    }
    let capture = s.capture();
    let mut query = s.query::<&Nth<0>>();
    if refined {
        // The query takes its term's hold here, before it has a filter.
        let _ = query.iter().count();
    }
    let mut query = query.with::<Nth<1>>();
    let mut rows = query.iter();
    let found = rows.next().map(|(entity, row)| (entity, row.0));
    // The filter's column is held for reading over the rows the query matches.
    let written = catch_unwind(AssertUnwindSafe(|| drop(s.get_mut::<Nth<1>>(first))));
    let why = match written {
        Ok(()) => return Err("a row of a filter's column was held for writing".into()),
        Err(panic) => said(panic),
    };
    if !why.contains("`Nth` of entity 0v0 is read by the query") {
        return Err(format!("refused, but not by the query's hold: {why}"));
    }
    // A row the query does not match is written: the write copies the page.
    s.require_mut::<Nth<1>>(other).0 += 1;
    drop((spare, capture));
    let found = [found, rows.next().map(|(entity, row)| (entity, row.0))];
    match found == [Some((first, 0)), Some((last, 64))] && rows.next().is_none() {
        true => Ok(()),
        false => Err(format!("the query found {found:?}")),
    }
}

#[test]
fn a_page_of_a_filter_is_kept_while_its_query_reads_it() {
    a_filter_column_is_held_like_a_term(None, false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_query_that_takes_no_hold_on_its_filters_is_refused() {
    let refused = a_filter_column_is_held_like_a_term(Some(Fault::NoFilterHold), false);
    let refused = refused.unwrap_err();
    assert!(refused.contains("was held for writing"), "{refused}");
}

#[test]
fn a_page_of_a_filter_added_after_its_query_was_iterated_is_kept_as_well() {
    a_filter_column_is_held_like_a_term(None, true).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_query_that_keeps_the_holds_it_had_when_it_is_given_a_filter_is_refused() {
    let refused = a_filter_column_is_held_like_a_term(Some(Fault::RefineKeepsHolds), true);
    let refused = refused.unwrap_err();
    assert!(refused.contains("was held for writing"), "{refused}");
}

// Nothing public separates a type from its layout or a plan from its store.

#[test]
fn a_capture_of_another_store_is_refused_by_restore() {
    let (mut ours, mut theirs) = (store(), Store::new(512, vec![]));
    ours.spawn(Place(1));
    theirs.spawn(());
    let capture = theirs.capture();
    let refused = catch_unwind(AssertUnwindSafe(|| ours.restore(&capture)));
    let why = said(refused.expect_err("a store took another store's pages"));
    assert!(why.contains("the capture is of another store"), "{why}");
    // A store opened over a capture has its layout, and restores to it.
    let own = ours.capture();
    let mut child = Store::open(&own);
    child.spawn(Place(2));
    assert_eq!(child.restore(&own), 1);
    assert_eq!(child.len(), 1);
}

#[cfg(debug_assertions)]
#[test]
fn the_fault_that_turns_off_the_hold_check_is_not_injected_by_a_safe_call() {
    let s = store();
    let refused = catch_unwind(AssertUnwindSafe(|| s.work().inject(Fault::NoHoldCheck)));
    let why = said(refused.expect_err("a safe call turned off the hold check"));
    assert!(why.contains("inject_unsound"), "{why}");
}

/// A saved column: its runs, then its rows.
fn saved(runs: &[(u32, u32)], rows: &[u32]) -> Writer {
    let mut w = Writer::new();
    w.len(runs.len());
    for (start, len) in runs {
        w.u32(*start);
        w.u32(*len);
    }
    rows.iter().for_each(|row| w.u32(*row));
    w
}

fn refusal<T>(decoded: Result<T, DecodeError>) -> &'static str {
    match decoded {
        Err(DecodeError::Invalid { what, .. }) => what,
        Err(other) => panic!("not refused as invalid: {other:?}"),
        Ok(_) => panic!("not refused"),
    }
}

/// A load as a simulation makes one: the allocator and the column of `Place` are
/// read apart from the store, and installed together when both are valid.
fn load(s: &mut Store, allocator: &[u8], places: &[u8]) -> Result<(), DecodeError> {
    let mut rows = s.decode_allocator(&mut Reader::new(allocator))?;
    s.decode_column(&mut rows, 0, &mut Reader::new(places))?;
    s.restore(&rows);
    Ok(())
}

/// Whether a store is as `Store::new` made it: its allocator, its saved column
/// and its revision.
fn as_new(s: &Store) -> bool {
    let saved = |s: &Store| {
        let (mut w, at) = (Writer::new(), Location::caller());
        s.encode_allocator(&mut w, at);
        s.columns()[0].encode(&mut w, at);
        (w.into_bytes(), s.len(), s.revision())
    };
    saved(s) == saved(&store()) && (0..4).all(|index| s.at(index).is_none())
}

#[test]
fn a_saved_allocator_that_claims_a_live_row_with_no_generation_is_refused() {
    // Two indexes were given out; only index 1 has a generation; index 0 is alive.
    let mut w = Writer::new();
    w.u32(2);
    w.raw(saved(&[(1, 1)], &[7]).as_bytes());
    w.raw(saved(&[(0, 1)], &[]).as_bytes());
    let s = store();
    let refused = s.decode_allocator(&mut Reader::new(w.as_bytes()));
    assert_eq!(
        refusal(refused),
        "a generation for every entity that is alive"
    );
    assert!(as_new(&s));
}

#[test]
fn a_refused_load_leaves_the_store_as_it_was_made() {
    // Two indexes were given out; only index 1 has a generation, and it is alive:
    // both columns of the allocator are read before the missing one is found.
    let mut partial = Writer::new();
    partial.u32(2);
    partial.raw(saved(&[(1, 1)], &[7]).as_bytes());
    partial.raw(saved(&[(1, 1)], &[]).as_bytes());
    // Three indexes, each with a generation; indexes 0 and 2 are alive, with places.
    let mut allocator = Writer::new();
    allocator.u32(3);
    allocator.raw(saved(&[(0, 3)], &[4, 5, 6]).as_bytes());
    allocator.raw(saved(&[(0, 1), (2, 1)], &[]).as_bytes());
    let (allocator, places) = (allocator.into_bytes(), saved(&[(0, 1), (2, 1)], &[10, 12]));
    let places = places.as_bytes();

    let mut s = store();
    let refused = load(&mut s, partial.as_bytes(), &[]);
    assert_eq!(refusal(refused), "a generation for every entity ever made");
    assert!(as_new(&s), "a refused allocator was installed in part");
    // Cut anywhere, and so at the end of each of its parts, either section is
    // refused: the count of indexes, each column's runs, the rows.
    for cut in 0..allocator.len() {
        let refused = load(&mut s, &allocator[..cut], places);
        assert!(refused.is_err() && as_new(&s), "the allocator cut at {cut}");
    }
    for cut in 0..places.len() {
        let refused = load(&mut s, &allocator, &places[..cut]);
        assert!(refused.is_err() && as_new(&s), "the column cut at {cut}");
    }
    // A row of an entity that is not alive is found after the allocator is read.
    let refused = load(&mut s, &allocator, saved(&[(0, 2)], &[10, 11]).as_bytes());
    assert_eq!(refusal(refused), "rows of entities that are alive");
    assert!(as_new(&s), "a refused column left its allocator installed");
    // The store that refused all of those takes the whole load.
    load(&mut s, &allocator, places).unwrap();
    let places: Vec<(Entity, u32)> = s.query::<&Place>().iter().map(|(e, p)| (e, p.0)).collect();
    let entity = |index, generation| Entity { index, generation };
    assert_eq!(places, [(entity(0, 4), 10), (entity(2, 6), 12)]);
    assert_eq!((s.len(), s.spawn(Place(11))), (2, entity(1, 5)));
}

#[test]
fn a_saved_column_is_checked_whole_before_any_row_of_it_is_read() {
    // Three indexes, each with a generation; indexes 0 and 2 are alive.
    let allocator = || {
        let mut w = Writer::new();
        w.u32(3);
        w.raw(saved(&[(0, 3)], &[0, 0, 0]).as_bytes());
        w.raw(saved(&[(0, 1), (2, 1)], &[]).as_bytes());
        w
    };
    let column = |runs: &[(u32, u32)], rows: &[u32]| {
        let s = store();
        let allocator = allocator();
        let mut loaded = s
            .decode_allocator(&mut Reader::new(allocator.as_bytes()))
            .unwrap();
        let rows = saved(runs, rows);
        let decoded = s.decode_column(&mut loaded, 0, &mut Reader::new(rows.as_bytes()));
        (s, loaded, decoded)
    };
    let places = |s: &Store| -> Vec<u32> { s.query::<&Place>().iter().map(|(_, p)| p.0).collect() };
    let (mut s, loaded, decoded) = column(&[(0, 1), (2, 1)], &[10, 12]);
    decoded.unwrap();
    s.restore(&loaded);
    assert_eq!(places(&s), [10, 12]);
    for (runs, what) in [
        (&[(0, 2)][..], "rows of entities that are alive"),
        (
            &[(2, 1), (0, 1)],
            "runs of rows in order, within the entities ever made",
        ),
        (
            &[(0, 1), (0, 1)],
            "runs of rows in order, within the entities ever made",
        ),
        (
            &[(2, 2)],
            "runs of rows in order, within the entities ever made",
        ),
        (
            &[(2, 0)],
            "runs of rows in order, within the entities ever made",
        ),
        (
            &[(u32::MAX, 2)],
            "runs of rows in order, within the entities ever made",
        ),
    ] {
        let (_, loaded, decoded) = column(runs, &[10, 12]);
        assert_eq!(refusal(decoded), what, "{runs:?}");
        let rows = places(&Store::open(&loaded));
        assert!(rows.is_empty(), "{runs:?}: a row was read");
    }
    // A column is read once.
    let (s, mut loaded, _) = column(&[(0, 1)], &[10]);
    let twice = saved(&[(2, 1)], &[12]);
    let again = s.decode_column(&mut loaded, 0, &mut Reader::new(twice.as_bytes()));
    assert_eq!(refusal(again), "a column read once");
}

#[test]
fn a_store_refuses_a_column_made_for_pages_of_another_size() {
    let kinds = || vec![Kind::saved::<Place>(Place::ID, "Place", 64)];
    let refused = catch_unwind(|| Store::new(512, vec![(LIST, kinds())]));
    let why = said(
        refused
            .err()
            .expect("a store took a column of another geometry"),
    );
    assert!(
        why.contains("`Place` was made for pages of 64 rows"),
        "{why}"
    );
}

fn lending_refusal(seed: bool) -> bool {
    let mut s = store();
    s.spawn(Place(1));
    #[cfg(debug_assertions)]
    if seed {
        // SAFETY: this check does not dereference its writer, so the seeded copy
        // cannot alias a live reference. The Miri-only seed below does so.
        unsafe { s.work().inject_unsound(Fault::ReadCurrentRow) };
    }
    #[cfg(not(debug_assertions))]
    let _ = seed;
    let mut refused = false;
    s.for_each_with::<Place>(|e, writer, reader| {
        let result = catch_unwind(AssertUnwindSafe(|| reader.get(e)));
        refused = result.is_err_and(|e| said(e).contains("read it through the writer"));
        drop(writer);
    });
    refused
}
#[test]
fn lending_refuses_its_current_row() {
    assert!(lending_refusal(false));
}
#[test]
#[cfg(debug_assertions)]
fn seeded_current_row_copy_is_refused_by_the_same_check() {
    assert!(!lending_refusal(true));
    let s = store();
    assert!(catch_unwind(AssertUnwindSafe(|| s.work().inject(Fault::ReadCurrentRow))).is_err());
}
#[test]
fn lending_checks_presence_generation_and_live_pages_after_copy_on_write() {
    let mut s = store();
    let a = s.spawn(Place(1));
    let b = s.spawn(Place(2));
    let gone = s.spawn(Place(3));
    s.despawn(gone);
    let absent = s.spawn(());
    let captured = s.capture();
    s.for_each_with::<Place>(|e, mut writer, reader| {
        if e == a {
            writer.0 = 17;
        }
        if e == b {
            let held = &mut writer.0;
            *held += reader.get(a).unwrap().0;
            assert_eq!(*held, 19);
        }
        assert!(reader.get(gone).is_none());
        assert!(reader.get(absent).is_none());
        assert_eq!(reader.iter().count(), 1);
    });
    assert_eq!(Store::open(&captured).get::<Place>(a).unwrap().0, 1);
}
#[test]
#[cfg(all(miri, debug_assertions))]
#[ignore = "intentional undefined behavior, run separately and require Miri to refuse"]
fn seeded_current_copy_aliases_a_live_writer() {
    let mut s = store();
    s.spawn(Place(1));
    // SAFETY: deliberately violated only in this ignored Miri counterexample.
    unsafe { s.work().inject_unsound(Fault::ReadCurrentRow) };
    s.for_each_with::<Place>(|e, mut writer, reader| {
        let held = &mut writer.0;
        *held = 7;
        std::hint::black_box(reader.get(e));
        *held += 1;
        std::hint::black_box(held);
    });
}

#[test]
fn an_unbounded_allocator_len_is_refused_before_allocating_slots() {
    let mut w = Writer::new();
    for word in [u32::MAX, 1, u32::MAX - 1, 1, 0] {
        w.u32(word);
    }
    for rows in [64, 512] {
        let kinds = vec![Kind::saved::<Place>(Place::ID, "Place", rows)];
        let s = Store::new(rows, vec![(LIST, kinds)]);
        let refused = s.decode_allocator(&mut Reader::new(w.as_bytes()));
        assert_eq!(refusal(refused), "a generation for every entity ever made");
        #[cfg(debug_assertions)]
        assert_eq!(s.work().counters().pages_allocated(), 0);
        assert_eq!(s.len(), 0);
    }
}

#[test]
fn multi_page_allocator_and_zero_sized_column_round_trip() {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Tag;
    impl Data for Tag {
        fn encode(&self, _: &mut Writer) {}
        fn decode(_: &mut Reader) -> Result<Self, DecodeError> {
            Ok(Tag)
        }
        fn shape() -> Shape {
            <() as Data>::shape()
        }
    }
    component!(Tag, 0);
    for rows in [64, 512] {
        let count = rows + 188;
        let kinds = || vec![Kind::saved::<Tag>(Tag::ID, "Tag", rows)];
        let mut src = Store::new(rows, vec![(LIST, kinds())]);
        for i in 0..count {
            let e = src.spawn(());
            if i % 2 == 0 {
                src.insert(e, Tag);
            }
        }
        let mut alloc = Writer::new();
        src.encode_allocator(&mut alloc, Location::caller());
        let mut col = Writer::new();
        src.columns()[0].encode(&mut col, Location::caller());

        let mut dst = Store::new(rows, vec![(LIST, kinds())]);
        let mut cap = dst
            .decode_allocator(&mut Reader::new(alloc.as_bytes()))
            .expect("multi-page allocator decodes");
        dst.decode_column(&mut cap, 0, &mut Reader::new(col.as_bytes()))
            .expect("multi-page zero-sized column decodes");
        dst.restore(&cap);
        assert_eq!(dst.len() as usize, count);
    }
}
