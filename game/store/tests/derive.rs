//! A page of a derived column set whole (LLP 1183.005 P2): the caller's test
//! decides, the store writes every row it then makes present. Each `seeded_`
//! check injects the fault named and is refused.

use exact_game_data::{fnv1a, Data, DecodeError, Reader, Shape, Writer};
use exact_game_store::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

const LIST: ListId = ListId(1);
const ROWS: u32 = 64;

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
        impl Data for $ty {
            fn encode(&self, w: &mut Writer) {
                self.0.encode(w);
            }
            fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
                u32::decode(r).map(Self)
            }
            fn shape() -> Shape {
                Shape::U32
            }
        }
    };
}

/// The source.
#[derive(Clone, Copy, Debug, PartialEq)]
struct A(u32);
/// Set from `A`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct D(u32);

component!(A, 0, Saved);
component!(D, 1, Derived);

/// What the destination page holds before the derivation.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dest {
    Absent,
    Present,
    /// Present, in a page a capture shares.
    Shared,
}

/// A full page of `A(1..=64)` and, unless `Absent`, `D(1000 + i)` beside it.
fn filled(dest: Dest) -> (Store, Option<Capture>, Vec<Entity>) {
    let kinds = vec![
        Kind::saved::<A>(A::ID, "A", ROWS as usize),
        Kind::derived::<D>(D::ID, "D", ROWS as usize),
    ];
    let mut s = Store::new(ROWS as usize, vec![(LIST, kinds)]);
    let all: Vec<_> = (0..ROWS).map(|i| s.spawn(A(i + 1))).collect();
    if dest != Dest::Absent {
        all.iter().for_each(|e| s.insert(*e, D(1000 + e.index)));
    }
    let held = (dest == Dest::Shared).then(|| s.capture());
    (s, held, all)
}

/// Derives the page whole, its copy panicking at the row whose `A` is `panic_at`,
/// and returns the test's calls and the copy's rows in order.
fn derive(s: &mut Store, panic_at: Option<u32>) -> (u32, Vec<u32>) {
    let (mut tests, mut rows) = (0, Vec::new());
    let caught = catch_unwind(AssertUnwindSafe(|| {
        s.derive_pages::<A, D>(
            Revision(0),
            |_, _, _| {},
            |a| D(a.0 * 2),
            |from| {
                tests += 1;
                from.len() == ROWS as usize
            },
            |a| {
                rows.push(a.0);
                assert_ne!(Some(a.0), panic_at, "the copy panics");
                D(a.0 * 3)
            },
        )
    }));
    assert_eq!(caught.is_err(), panic_at.is_some());
    (tests, rows)
}

#[test]
fn the_test_is_asked_once_a_page_and_the_copy_once_a_row() {
    for dest in [Dest::Absent, Dest::Present, Dest::Shared] {
        let (mut s, held, all) = filled(dest);
        let since = s.revision();
        s.work().reset();
        let (tests, rows) = derive(&mut s, None);
        assert_eq!((tests, rows), (1, (1..=ROWS).collect()), "{dest:?}");
        for e in &all {
            assert_eq!(s.get::<D>(*e).map(|d| *d), Some(D(3 * (e.index + 1))));
        }
        assert_eq!(s.changed::<D>(since).count(), ROWS as usize, "{dest:?}");
        if let Some(held) = held {
            let opened = Store::open(&held);
            assert!(all
                .iter()
                .all(|e| *opened.require::<D>(*e) == D(1000 + e.index)));
        }
        let c = s.work().counters();
        if Counters::COUNTED {
            let words = (dest == Dest::Absent) as u64 * ROWS as u64 / 64;
            assert_eq!(c.derived_presence_writes(), words, "{dest:?}");
            assert_eq!(c.derived_bytes_written(), ROWS as u64 * 4, "{dest:?}");
            assert_eq!(c.floors_set(), 1, "{dest:?}");
        }
    }
}

/// After the copy panicked at `at`: no row made present, each present row a
/// whole `D` (the new value before `at`, the old from it) and marked, a capture
/// taken before as it was; and a second derivation completes.
fn unwound(dest: Dest, at: u32, fault: Option<Fault>) -> Result<(), String> {
    let (mut s, held, all) = filled(dest);
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        // SAFETY: no row of `D` is read when its presence is refused below.
        unsafe { s.work().inject_unsound(fault) };
    }
    let _ = fault;
    let since = s.revision();
    let (_, rows) = derive(&mut s, Some(at));
    assert_eq!(rows, (1..=at).collect::<Vec<_>>());
    let present = all.iter().filter(|e| s.has::<D>(**e)).count();
    let was = if dest == Dest::Absent { 0 } else { all.len() };
    if present != was {
        return Err(format!(
            "{present} rows present after the panic, {was} before"
        ));
    }
    for e in all.iter().filter(|e| s.has::<D>(**e)) {
        let a = e.index + 1;
        let want = if a < at { 3 * a } else { 1000 + e.index };
        let read = s.require::<D>(*e).0;
        if read != want {
            return Err(format!("row {a}: {read}, not {want}"));
        }
    }
    if s.changed::<D>(since).count() != was {
        return Err(format!("{} rows marked", s.changed::<D>(since).count()));
    }
    if let Some(held) = held {
        let opened = Store::open(&held);
        assert!(all
            .iter()
            .all(|e| *opened.require::<D>(*e) == D(1000 + e.index)));
    }
    derive(&mut s, None);
    assert!(all
        .iter()
        .all(|e| *s.require::<D>(*e) == D(3 * (e.index + 1))));
    Ok(())
}

#[test]
fn a_copy_that_panics_makes_no_row_present_and_leaves_each_present_row_whole() {
    for dest in [Dest::Absent, Dest::Present, Dest::Shared] {
        for at in [1, ROWS / 2, ROWS] {
            unwound(dest, at, None).unwrap_or_else(|why| panic!("{dest:?} at {at}: {why}"));
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_rows_made_present_before_they_are_written_are_refused() {
    let why = unwound(Dest::Absent, ROWS, Some(Fault::DerivePresenceFirst)).unwrap_err();
    assert!(why.contains("rows present after the panic"), "{why}");
}

/// Run alone under Miri (`scripts/miri`), which must refuse it: the last row is
/// made present before it is written, and its copy panics.
#[test]
#[cfg(all(miri, debug_assertions))]
#[ignore = "expected undefined behavior; scripts/miri requires this refusal"]
fn seeded_a_row_present_before_it_is_written_is_undefined_behaviour() {
    let (mut s, _, all) = filled(Dest::Absent);
    // SAFETY: deliberately violated only in this expected-failure counterexample.
    unsafe { s.work().inject_unsound(Fault::DerivePresenceFirst) };
    derive(&mut s, Some(ROWS));
    std::hint::black_box(s.require::<D>(all[ROWS as usize - 1]).0);
}
