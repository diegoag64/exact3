//! A dense traversal (LLP 1183.005 P1): the marks a reader sees, when they
//! appear, what it holds, a panic inside it, a capture's pages, and what it
//! costs. Each `seeded_` check injects the fault named and is refused.

use exact_game_data::{fnv1a, Data, DecodeError, Reader, Shape, Writer};
use exact_game_store::*;
use std::panic::{catch_unwind, AssertUnwindSafe, Location};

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

/// Written by the traversals.
#[derive(Clone, Copy, Debug, PartialEq)]
struct A(u32);
/// Read beside `A`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct B(u32);
/// A second written term.
#[derive(Clone, Copy, Debug, PartialEq)]
struct C(u32);
/// A column no traversal names.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Other(u32);
/// Set from `A`, to read what a derivation's `pick` is given.
#[derive(Clone, Copy, Debug, PartialEq)]
struct D(u32);

component!(A, 0, Saved);
component!(B, 1, Saved);
component!(C, 2, Saved);
component!(Other, 3, Saved);
component!(D, 4, Derived);

fn store(rows: usize) -> Store {
    let kinds = vec![
        Kind::saved::<A>(A::ID, "A", rows),
        Kind::saved::<B>(B::ID, "B", rows),
        Kind::saved::<C>(C::ID, "C", rows),
        Kind::saved::<Other>(Other::ID, "Other", rows),
        Kind::derived::<D>(D::ID, "D", rows),
    ];
    Store::new(rows, vec![(LIST, kinds)])
}

/// The page size of the checks that need more than one run: smaller under Miri.
const ROWS: u32 = if cfg!(miri) { 64 } else { 512 };

/// Injects a fault in a development build; a release build has none to inject.
fn inject(_s: &Store, _fault: Option<Fault>) {
    #[cfg(debug_assertions)]
    if let Some(fault) = _fault {
        _s.work().inject(fault);
    }
}

fn said(panic: Box<dyn std::any::Any + Send>) -> String {
    let text = panic.downcast_ref::<String>().cloned();
    text.or(panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// Where the rows are: `n` entities; with `holes`, one in seven has no `B` and
/// one in eleven is despawned; with `empty`, the second page's entities have
/// none of the three.
#[derive(Clone, Copy, Debug)]
struct Layout {
    rows: usize,
    n: u32,
    holes: bool,
    empty: bool,
}

/// One row, a partial page, holes beside an empty page, and whole pages.
#[cfg(not(miri))]
const LAYOUTS: [Layout; 5] = [
    Layout::of(512, 1, false, false),
    Layout::of(512, 513, false, false),
    Layout::of(512, 1600, true, true),
    Layout::of(64, 200, true, true),
    Layout::of(512, 1024, false, false),
];

/// The same cases in pages of 64 rows, at a size Miri runs.
#[cfg(miri)]
const LAYOUTS: [Layout; 4] = [
    Layout::of(64, 1, false, false),
    Layout::of(64, 65, false, false),
    Layout::of(64, 200, true, true),
    Layout::of(64, 128, false, false),
];

impl Layout {
    const fn of(rows: usize, n: u32, holes: bool, empty: bool) -> Layout {
        Layout {
            rows,
            n,
            holes,
            empty,
        }
    }

    fn make(&self) -> Store {
        let mut s = store(self.rows);
        let page = self.rows as u32;
        for i in 0..self.n {
            let e = s.spawn(Other(i));
            if self.empty && (page..2 * page).contains(&i) {
                continue;
            }
            s.insert(e, A(i));
            s.insert(e, C(i ^ 5));
            if !(self.holes && i % 7 == 3) {
                s.insert(e, B(i.wrapping_mul(3)));
            }
            if self.holes && i % 11 == 5 {
                s.despawn(e);
            }
        }
        s
    }
}

/// The writes both traversals make: `A` from itself and `B`, `C` from `A`.
fn step(b: &B, a: &mut A, c: &mut C) {
    a.0 = a.0.wrapping_mul(31).wrapping_add(b.0);
    c.0 = c.0.wrapping_add(a.0);
}

fn ordinary(s: &Store) {
    s.query::<(&B, &mut A, &mut C)>()
        .for_each(|(b, mut a, mut c)| step(b, &mut a, &mut c));
}

fn dense(s: &Store) {
    s.query::<(&B, &mut A, &mut C)>()
        .for_each_run(|_, (b, a, c)| {
            for ((b, a), c) in b.iter().zip(a).zip(c) {
                step(b, a, c);
            }
        });
}

/// What every reader of marks sees of `A` after `since`: the store's change
/// lists, each row's mark (and one page past the last), whether any is marked,
/// and the words a derivation's `pick` is given; then the rows' values.
fn seen(s: &mut Store, since: Revision) -> String {
    let changed: Vec<u32> = s.changed::<A>(since).map(|e| e.index).collect();
    let marked: Vec<u32> = s.marked::<A>(since).collect();
    let pages: Vec<_> = s.changed_pages::<A>(since).collect();
    let column = &s.columns()[0];
    let rows = (0..LAYOUTS.len() as u32 * 640).filter(|i| column.row_marked(*i, since));
    let (rows, any): (Vec<u32>, _) = (rows.collect(), column.any_marked(since));
    let mut picked = Vec::new();
    s.derive_marked::<A, D>(
        since,
        |_, page, w| picked.push((page, w.to_vec())),
        |a| D(a.0),
    );
    let values: Vec<_> = s
        .query::<(&A, &C)>()
        .iter()
        .map(|(e, (a, c))| (e, *a, *c))
        .collect();
    format!("{changed:?}\n{marked:?}\n{pages:?}\n{rows:?}\n{any}\n{picked:?}\n{values:?}")
}

/// The rows a traversal of `(&B, &mut A, &mut C)` lends.
fn lent(s: &Store) -> Vec<u32> {
    let mut rows = s.query::<(&B, &A, &C)>();
    let rows = rows.iter().map(|(e, _)| e.index);
    rows.collect()
}

// 2. Marks a reader sees.

fn marks_a_reader_sees(fault: Option<Fault>) -> Result<(), String> {
    for layout in LAYOUTS {
        let (mut by_rows, mut by_runs) = (layout.make(), layout.make());
        inject(&by_runs, fault);
        let since = by_runs.revision();
        assert_eq!(since, by_rows.revision());
        ordinary(&by_rows);
        dense(&by_runs);
        let lent = lent(&by_runs);
        let marked: Vec<u32> = by_runs.marked::<A>(since).collect();
        if marked != lent {
            return Err(format!("{layout:?}: marked {marked:?}, lent {lent:?}"));
        }
        let (rows, runs) = (seen(&mut by_rows, since), seen(&mut by_runs, since));
        if rows != runs {
            return Err(format!("{layout:?}: by rows\n{rows}\nby runs\n{runs}"));
        }
    }
    Ok(())
}

#[test]
fn a_dense_traversal_marks_what_the_ordinary_one_marks_and_no_absent_row() {
    marks_a_reader_sees(None).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_runs_last_row_unmarked_is_refused() {
    let why = marks_a_reader_sees(Some(Fault::DenseSkipLastRow)).unwrap_err();
    assert!(why.contains("marked"), "{why}");
}

#[test]
fn runs_are_the_consecutive_rows_present_in_every_term() {
    for layout in LAYOUTS {
        let s = layout.make();
        let mut runs = Vec::new();
        s.query::<(&B, &mut A)>().for_each_run(|first, (b, a)| {
            assert_eq!(b.len(), a.len());
            runs.push((first, a.len() as u32));
        });
        let rows: Vec<u32> = runs.iter().flat_map(|(f, n)| *f..f + n).collect();
        assert_eq!(rows, lent(&s), "{layout:?}");
        let page = layout.rows as u32;
        for pair in runs.windows(2) {
            let ((a, n), (b, _)) = (pair[0], pair[1]);
            assert!(
                a + n < b || b % page == 0,
                "{layout:?}: {pair:?} could be one"
            );
        }
        assert!(runs.iter().all(|(f, n)| f / page == (f + n - 1) / page));
    }
}

// 3. Published once, after the last call.

fn published_after(fault: Option<Fault>) -> Result<(), String> {
    // Two runs: a row with no `B` splits the first page.
    let mut s = store(ROWS as usize);
    for i in 0..ROWS + ROWS / 2 {
        let e = s.spawn((A(i), C(i)));
        if i != 10 {
            s.insert(e, B(i));
        }
    }
    inject(&s, fault);
    let since = s.revision();
    let mut held = None;
    let mut seen_during = 0;
    s.query::<(&B, &mut A, &mut C)>()
        .for_each_run(|_, (_, a, _)| {
            a.iter_mut().for_each(|a| a.0 += 1);
            if held.is_none() {
                held = Some(s.revision());
                seen_during = s.marked::<A>(since).count();
            }
        });
    let held = held.ok_or("no call")?;
    if seen_during != 0 {
        return Err(format!(
            "{seen_during} rows read as marked during the traversal"
        ));
    }
    let after: Vec<u32> = s.marked::<A>(held).collect();
    let lent = lent(&s);
    match after == lent {
        true => Ok(()),
        false => Err(format!("marked after {held:?}: {after:?}; lent {lent:?}")),
    }
}

#[test]
fn a_reader_inside_the_traversal_finds_every_page_marked_after_it() {
    published_after(None).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn seeded_the_revision_taken_before_the_first_call_is_refused() {
    let why = published_after(Some(Fault::DenseRevisionFirst)).unwrap_err();
    assert!(why.contains("marked after"), "{why}");
}

// 4. Holds.

fn holds(shape_only: bool) -> Result<(), String> {
    let mut s = store(512);
    let inside = s.spawn((A(1), B(1), C(1), Other(1)));
    let outside = s.spawn((A(2), C(2), Other(2)));
    #[cfg(debug_assertions)]
    if shape_only {
        // SAFETY: the guards the check takes inside the traversal are not
        // dereferenced, so no lent row is reached through them.
        unsafe { s.work().inject_unsound(Fault::DenseShapeHold) };
    }
    let _ = shape_only;
    let mut found = Vec::new();
    s.query::<(&B, &mut A)>().for_each_run(|_, _| {
        let reach = |what: &str, f: &dyn Fn()| match catch_unwind(AssertUnwindSafe(f)) {
            Ok(()) => format!("{what}: allowed"),
            Err(why) => format!("{what}: {}", said(why)),
        };
        found.push(reach("write", &|| drop(s.get_mut::<A>(outside))));
        found.push(reach("read", &|| drop(s.get::<A>(outside))));
        found.push(reach("query", &|| {
            s.query::<&A>().iter().count();
        }));
        found.push(reach("unrelated", &|| drop(s.get::<Other>(inside))));
    });
    let refused = |i: usize, how: &str| {
        let line = &found[i];
        line.contains(&format!("`A` of entity {outside} is written by the query"))
            && line.contains(&format!("cannot be {how}"))
            && line.matches("tests/dense.rs:").count() == 2
    };
    let query = found[2].contains("`A` is written by the query");
    if refused(0, "written") && refused(1, "read") && query && found[3] == "unrelated: allowed" {
        return Ok(());
    }
    Err(found.join("\n"))
}

#[test]
fn a_written_column_is_held_whole_and_an_unrelated_one_is_not() {
    holds(false).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn seeded_the_per_shape_hold_is_refused() {
    let why = holds(true).unwrap_err();
    assert!(why.contains("write: allowed"), "{why}");
}

// 5. A panic inside the closure.

fn root(s: &Store, slot: usize, cached: bool) -> u64 {
    s.columns()[slot].root(&mut Writer::new(), cached, Location::caller())
}

/// A traversal over two pages panics in its first call, after writing.
fn panics(by_runs: bool, fault: Option<Fault>) -> Result<String, String> {
    let mut s = store(ROWS as usize);
    for i in 0..2 * ROWS {
        s.spawn((A(i), B(i), C(i)));
    }
    inject(&s, fault);
    root(&s, 0, true);
    let before = s.capture();
    let since = s.revision();
    let caught = catch_unwind(AssertUnwindSafe(|| match by_runs {
        true => s.query::<&mut A>().for_each_run(|_, a| {
            a[0].0 = 99;
            panic!("inside");
        }),
        false => s.query::<&mut A>().for_each(|mut a| {
            a.0 = 99;
            panic!("inside");
        }),
    }));
    let why = said(caught.err().ok_or("no panic")?);
    let marked = s.marked::<A>(since).any(|i| i == 0);
    let fresh = root(&s, 0, true) == root(&s, 0, false);
    let opened = Store::open(&before);
    let kept = opened.query::<&A>().iter().all(|(e, a)| a.0 == e.index);
    if !(marked && fresh && kept && why == "inside") {
        let state = format!("marked {marked}, hash fresh {fresh}, capture kept {kept}: {why}");
        return Err(state);
    }
    Ok(format!("{:?}", s.poisoned()))
}

#[test]
fn a_panic_leaves_the_page_marked_its_hash_cleared_and_the_store_as_a_rows_write() {
    let (rows, runs) = (panics(false, None).unwrap(), panics(true, None).unwrap());
    assert_eq!(
        rows, runs,
        "the store after a panic: by rows {rows}, by runs {runs}"
    );
}

#[test]
#[cfg(debug_assertions)]
fn seeded_the_hash_cleared_after_the_call_is_refused() {
    let why = panics(true, Some(Fault::DenseHashAfter)).unwrap_err();
    assert!(why.contains("hash fresh false"), "{why}");
}

// 6. A capture shares the page.

fn shares(lend_shared: bool) -> Result<(), String> {
    let mut s = store(ROWS as usize);
    let n = 2 * ROWS + 76;
    for i in 0..n {
        s.spawn((A(i), B(i)));
    }
    let before = s.capture();
    #[cfg(debug_assertions)]
    if lend_shared {
        // SAFETY: no reference into the capture's pages lives across the write.
        unsafe { s.work().inject_unsound(Fault::DenseLendShared) };
    }
    let _ = lend_shared;
    s.work().reset();
    s.query::<(&B, &mut A)>().for_each_run(|_, (_, a)| {
        a.iter_mut().for_each(|a| a.0 += 1000);
    });
    let copied = s.work().counters().pages_copied();
    let pages = n.div_ceil(ROWS) as u64;
    if Counters::COUNTED && copied != pages {
        return Err(format!(
            "{copied} pages copied for {pages} lent; the law is one each"
        ));
    }
    let opened = Store::open(&before);
    let kept = opened.query::<&A>().iter().all(|(e, a)| a.0 == e.index);
    let now = s.query::<&A>().iter().all(|(e, a)| a.0 == e.index + 1000);
    match kept && now {
        true => Ok(()),
        false => Err(format!("the capture kept its rows: {kept}; written: {now}")),
    }
}

#[test]
fn a_shared_page_is_copied_once_before_it_is_lent() {
    shares(false).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_slice_over_a_shared_page_is_refused() {
    let why = shares(true).unwrap_err();
    assert!(why.contains("pages copied"), "{why}");
}

/// Run alone under Miri (`scripts/miri`), which must refuse it: a slice lent
/// over a page a capture shares writes under a reference read from it.
#[test]
#[cfg(all(miri, debug_assertions))]
#[ignore = "expected undefined behavior; scripts/miri requires this refusal"]
fn seeded_a_slice_over_a_shared_page_is_undefined_behaviour() {
    let mut s = store(64);
    let e = s.spawn((A(1), B(1)));
    let before = s.capture();
    let opened = Store::open(&before);
    let row = opened.get::<A>(e).unwrap();
    let held: &A = &row;
    // SAFETY: deliberately violated only in this expected-failure counterexample.
    unsafe { s.work().inject_unsound(Fault::DenseLendShared) };
    s.query::<&mut A>().for_each_run(|_, a| a[0].0 = 2);
    std::hint::black_box(held.0);
}

// 9. Counted cost.

/// One traversal over `n` rows each of `A` and `B`, all of which match: the
/// work counted, and how far the revision moved.
fn counted(n: u32, by_runs: bool, fault: Option<Fault>) -> (Counters, u64) {
    let mut s = store(512);
    for i in 0..n {
        s.spawn((A(i), B(i)));
    }
    inject(&s, fault);
    s.query::<&B>().for_each(|_| {});
    s.work().reset();
    let before = s.revision();
    match by_runs {
        true => s
            .query::<(&B, &mut A)>()
            .for_each_run(|_, (b, a)| a.iter_mut().zip(b).for_each(|(a, b)| a.0 += b.0)),
        false => s.query::<(&B, &mut A)>().for_each(|(b, mut a)| a.0 += b.0),
    }
    (s.work().counters(), s.revision().0 - before.0)
}

/// Stated before the run: at n rows on n/512 whole pages, a dense traversal
/// prepares each page once and sets its floor, makes no guard and no pass over
/// rows' marks, and advances the revision once.
fn cost(fault: Option<Fault>) -> Result<(), String> {
    if !Counters::COUNTED {
        return Ok(());
    }
    for n in [64_000u32, 512_000] {
        let pages = n as u64 / 512;
        let (c, advanced) = counted(n, true, fault);
        let law = c.pages_prepared() == pages
            && c.floors_set() == pages
            && c.mark_passes() == 0
            && c.rows_marked() == 0
            && c.guards_made() == 0
            && advanced == 1;
        if !law {
            return Err(format!(
                "{n} rows on {pages} pages: {} prepared, {} floors, {} mark passes, {} rows \
                 marked, {} guards, revision advanced {advanced}",
                c.pages_prepared(),
                c.floors_set(),
                c.mark_passes(),
                c.rows_marked(),
                c.guards_made()
            ));
        }
        // The ordinary traversal of the same rows, for contrast: a guard and a
        // mark a row.
        let (c, advanced) = counted(n, false, None);
        assert_eq!((c.guards_made(), c.rows_marked()), (n as u64, n as u64));
        assert_eq!((c.pages_prepared(), advanced), (pages, n as u64));
    }
    Ok(())
}

#[test]
#[cfg_attr(miri, ignore = "half a million rows")]
fn a_dense_traversal_pays_a_page_once_and_a_traversal_one_revision() {
    cost(None).unwrap();
}

#[test]
#[cfg(debug_assertions)]
#[cfg_attr(miri, ignore = "half a million rows")]
fn seeded_a_mark_a_row_is_refused() {
    let why = cost(Some(Fault::DenseMarkEachRow)).unwrap_err();
    assert!(why.contains("0 floors"), "{why}");
}

/// A partly covered page is marked by one pass over its rows.
#[test]
fn a_partial_page_is_marked_in_one_pass() {
    let mut s = store(ROWS as usize);
    for i in 0..ROWS + 11 {
        s.spawn((A(i), B(i)));
    }
    s.work().reset();
    s.query::<(&B, &mut A)>().for_each_run(|_, _| {});
    let c = s.work().counters();
    if Counters::COUNTED {
        assert_eq!(
            (c.floors_set(), c.mark_passes(), c.rows_marked()),
            (1, 1, 11)
        );
    }
}

// 8. A watch, when the closure panics.

/// What a watch on row 1 records when a traversal writes it and then panics:
/// the component, the row, how, and the values before and after.
#[cfg(debug_assertions)]
fn watched_then_panics(by_runs: bool) -> Vec<String> {
    let mut s = store(64);
    for i in 0..3 {
        s.spawn((A(i), B(i)));
    }
    s.columns()[0].watch(1);
    let caught = catch_unwind(AssertUnwindSafe(|| match by_runs {
        true => s.query::<&mut A>().for_each_run(|_, a| {
            a[1].0 = 7;
            panic!("inside");
        }),
        false => s.query::<&mut A>().for_each(|mut a| {
            if a.0 == 1 {
                a.0 = 7;
                panic!("inside");
            }
        }),
    }));
    assert!(caught.is_err());
    let wrote = s.wrote().into_iter();
    let wrote = wrote.map(|w| format!("{} {:?} {:?} {:?}", w.index, w.how, w.before, w.after));
    wrote.collect()
}

#[test]
#[cfg(debug_assertions)]
fn a_watched_row_written_before_a_panic_is_recorded_by_both_forms() {
    let (rows, runs) = (watched_then_panics(false), watched_then_panics(true));
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows, runs, "by rows, by runs");
}

// 3. No revision for a traversal that lends nothing.

/// `A` on one entity and `B` on another of the same page: `(&mut A, &B)` matches
/// no row, so no call is made and the revision stays where it was, in entity
/// order and under the order test.
#[test]
fn a_traversal_that_matches_no_row_leaves_the_revision() {
    for seed in [None, Some(1)] {
        let mut s = store(64);
        s.spawn(A(1));
        s.spawn(B(2));
        #[cfg(debug_assertions)]
        s.work().permute(seed);
        let before = s.revision();
        let mut calls = 0;
        s.query::<(&mut A, &B)>().for_each_run(|_, _| calls += 1);
        assert_eq!((calls, s.revision()), (0, before), "order {seed:?}");
    }
}
