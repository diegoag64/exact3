//! What tells why, in the store (LLP 1183.003 T6, T8; LLP 1183.001 A10): keyed
//! reductions and their ties, the walk the order test permutes, a watch on named
//! rows, and their counted costs.
//!
//! Each check is a function that returns what it found wrong; a `seeded_` test
//! breaks one behaviour and requires the same function to refuse it.
#![cfg(debug_assertions)]

use exact_game_data::{fnv1a, Data, DecodeError, Reader, Shape, Writer};
use exact_game_store::*;

const LIST: ListId = ListId(7);

macro_rules! component {
    ($ty:ident, $index:expr, $of:ty, $shape:ident) => {
        impl Component for $ty {
            const ID: u64 = fnv1a(stringify!($ty).as_bytes());
            const LIST: ListId = LIST;
            const INDEX: u32 = $index;
            const CLASS: Class = Class::Saved;
            const LISTED: Listed = Listed::by_the_list_macro();
        }
        impl Stored for $ty {}
        impl Data for $ty {
            fn encode(&self, w: &mut Writer) {
                self.0.encode(w);
            }
            fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
                <$of>::decode(r).map(Self)
            }
            fn shape() -> Shape {
                Shape::$shape
            }
        }
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place(u32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Speed(f32);

component!(Place, 0, u32, U32);
component!(Speed, 1, f32, F32);

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

#[track_caller]
fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

/// A store of `n` places, of which every third has a speed of half its index.
fn store(rows: usize, n: u32) -> Store {
    let kinds = vec![
        Kind::saved::<Place>(Place::ID, "Place", rows),
        Kind::saved::<Speed>(Speed::ID, "Speed", rows),
    ];
    let mut s = Store::new(rows, vec![(LIST, kinds)]);
    for i in 0..n {
        let entity = s.spawn(Place(i));
        if i % 3 == 0 {
            s.insert(entity, Speed(i as f32 * 0.5));
        }
    }
    s
}

/// The source line a warning or a record names, as this file holds it.
fn line(at: &std::panic::Location) -> &'static str {
    assert!(at.file().ends_with("tools.rs"), "{at}");
    include_str!("tools.rs")
        .lines()
        .nth(at.line() as usize - 1)
        .expect("a line of this file")
}

// 1. A reduction names its key, and a tie goes to the lower index.

/// The entity a reduction must return: the least key (or the greatest), and
/// among the rows that share it the lowest index. Computed by hand, in entity order.
fn by_hand(s: &Store, greatest: bool, key: impl Fn(&Place) -> u32) -> Option<Entity> {
    let mut best: Option<(u32, Entity)> = None;
    s.query::<&Place>().for_each_entity(|entity, place| {
        let k = key(place);
        let better = best.is_none_or(|(b, _)| if greatest { k > b } else { k < b });
        if better {
            best = Some((k, entity));
        }
    });
    best.map(|(_, entity)| entity)
}

/// The three reductions agree with the hand-written loop, in entity order and at
/// ten seeds of the order test, in pages of both sizes.
fn reductions_ignore_the_walk(fault: Option<Fault>) -> Check {
    for rows in [64, 512] {
        let s = store(rows, 700);
        fault.into_iter().for_each(|fault| s.work().inject(fault));
        let band = |place: &Place| place.0 % 7;
        let (least, most) = (by_hand(&s, false, band), by_hand(&s, true, band));
        ensure!(
            least.map(|e| e.index) == Some(0) && most.map(|e| e.index) == Some(6),
            "the hand-written loop is wrong: {least:?} {most:?}"
        );
        for seed in [None].into_iter().chain((1..=10).map(Some)) {
            s.work().permute(seed);
            let mut places = s.query::<&Place>();
            let found = places.min_by_key(|place| band(place));
            let found = found.map(|(entity, place)| (entity, *place));
            ensure!(
                found.map(|(entity, _)| entity) == least,
                "a reduction returned {found:?} for the least key at seed {seed:?}, not {least:?}"
            );
            ensure!(
                found.is_some_and(|(entity, place)| place.0 == entity.index),
                "a reduction returned an item that is not its entity's: {found:?}"
            );
            let found = places.max_by_key(|place| band(place));
            let found = found.map(|(entity, _)| entity);
            ensure!(
                found == most,
                "a reduction returned {found:?} for the greatest key at seed {seed:?}, not {most:?}"
            );
            // Speeds are 0, 1.5, 3, …: 9 and 10.5 are as far from 9.75, and 9 is
            // at the lower index.
            let mut speeds = s.query::<&Speed>();
            let found = speeds.nearest([9.75], |speed| [speed.0]);
            let found = found.map(|(entity, speed)| (entity.index, speed.0));
            ensure!(
                found == Some((18, 9.0)),
                "a reduction returned {found:?} as nearest at seed {seed:?}, not entity 18"
            );
        }
    }
    Ok(())
}

#[test]
fn a_reduction_returns_the_same_row_however_its_rows_are_walked() {
    reductions_ignore_the_walk(None).unwrap();
}

#[test]
fn seeded_a_reduction_that_keeps_the_first_row_it_walked_is_refused() {
    refused(
        reductions_ignore_the_walk(Some(Fault::TieByOrder)),
        "a reduction returned",
    );
}

#[test]
fn a_reduction_over_no_rows_returns_none_and_one_row_is_no_tie() {
    let mut s = store(64, 1);
    assert!(s.query::<&Speed>().with::<Place>().iter().count() == 1);
    let mut places = s.query::<&Place>();
    let one = places.min_by_key(|place| place.0);
    assert_eq!(one.map(|(entity, _)| entity.index), Some(0));
    drop(places);
    let entity = s.at(0).unwrap();
    s.despawn(entity);
    assert!(s.query::<&Place>().min_by_key(|place| place.0).is_none());
    assert!(s.query::<&Speed>().nearest([0.0], |s| [s.0]).is_none());
    assert_eq!(s.work().ties(), vec![]);
}

#[test]
fn a_tie_is_reported_once_a_call_site_with_both_entities_the_key_and_the_line() {
    let s = store(64, 100);
    for _ in 0..5 {
        let mut places = s.query::<&Place>();
        let found = places.min_by_key(|place| place.0 / 50); // the tie
        assert_eq!(found.map(|(entity, _)| entity.index), Some(0));
        // A key that decides is no tie, and is not reported.
        s.query::<&Place>().max_by_key(|place| place.0);
    }
    let ties = s.work().ties();
    assert_eq!(ties.len(), 5);
    for (at, winner, other, key) in ties {
        assert!(line(at).contains("// the tie"));
        assert_eq!((winner.index, other.index, key.as_str()), (0, 1, "0"));
    }
}

#[test]
fn a_rounded_float_is_a_total_key_that_refuses_nan() {
    let ordered = [
        f32::NEG_INFINITY,
        -2.5,
        -0.0,
        1e-30,
        1.0,
        1.5,
        f32::INFINITY,
    ];
    for pair in ordered.windows(2) {
        assert!(
            Rounded::new(pair[0]) < Rounded::new(pair[1]),
            "{pair:?} are out of order"
        );
    }
    assert_eq!(Rounded::new(-0.0), Rounded::new(0.0));
    // The rounding is stated: toward zero, to sixteen binary digits. Two floats
    // that differ below it are one key.
    assert_eq!(Rounded::new(1.0), Rounded::new(1.000_001));
    assert_eq!(Rounded::new(-1.0), Rounded::new(-1.000_001));
    assert!(Rounded::new(1.0) < Rounded::new(1.001));
    let nan = std::panic::catch_unwind(|| Rounded::new(f32::NAN));
    let message = *nan.unwrap_err().downcast::<&str>().unwrap();
    assert!(message.contains("NaN"), "{message}");
}

// 2. The order test's walk: the same rows, permuted by page and within a page.

fn the_walk_is_permuted(rows: usize, fault: Option<Fault>) -> Check {
    for n in [600, 4_800] {
        the_walk_is_permuted_at(rows, n, fault)?;
    }
    Ok(())
}
fn the_walk_is_permuted_at(rows: usize, n: u32, fault: Option<Fault>) -> Check {
    let s = store(rows, n);
    fault.into_iter().for_each(|fault| s.work().inject(fault));
    let walk = |s: &Store| {
        s.work().reset();
        let mut by_iter = Vec::new();
        for (entity, (place, speed)) in s.query::<(&Place, &Speed)>().iter() {
            by_iter.push((entity, place.0, speed.0));
        }
        let mut by_loop = Vec::new();
        s.query::<(&Place, &Speed)>()
            .for_each_entity(|entity, (place, speed)| by_loop.push((entity, place.0, speed.0)));
        (by_iter, by_loop, s.work().counters())
    };
    let (in_order, by_loop, counted) = walk(&s);
    let matches = n.div_ceil(3) as u64;
    ensure!(in_order == by_loop, "the two loops differ in entity order");
    // The law, stated before the run: each of the two loops considers the rows
    // that match and no other.
    ensure!(
        counted.rows_inspected() == 2 * matches,
        "a walk of {n} rows inspected {} rows, not {}",
        counted.rows_inspected(),
        2 * matches
    );
    ensure!(counted.sort_comparisons() == 0, "ordinary walk sorted rows");
    let mut orders = vec![in_order.clone()];
    for seed in 1..=10 {
        s.work().permute(Some(seed));
        let (by_iter, by_loop, permuted) = walk(&s);
        s.work().permute(None);
        ensure!(
            by_iter == by_loop,
            "the two loops differ at seed {seed} of {n} rows"
        );
        ensure!(
            permuted.rows_inspected() == counted.rows_inspected()
                && permuted.words_inspected() == counted.words_inspected(),
            "a permuted walk of {n} rows counted {permuted:?}, not {counted:?}"
        );
        let bound = 4 * matches * (matches.ilog2() as u64 + 1);
        ensure!(
            permuted.sort_comparisons() > 0 && permuted.sort_comparisons() <= bound,
            "sort exceeded its comparison bound: {} > {bound}",
            permuted.sort_comparisons()
        );
        let mut sorted = by_iter.clone();
        sorted.sort_by_key(|(entity, _, _)| entity.index);
        ensure!(
            sorted == in_order,
            "a permuted walk changed a row, an index or a handle at seed {seed}"
        );
        ensure!(
            !orders.contains(&by_iter),
            "seed {seed} walks {n} rows in an order already seen"
        );
        orders.push(by_iter);
    }
    ensure!(walk(&s).0 == in_order, "the walk stayed permuted");

    Ok(())
}

#[test]
fn the_order_test_preserves_rows_and_bounds_scan_and_sort_work() {
    for rows in [64, 512] {
        the_walk_is_permuted(rows, None).unwrap();
    }
}

#[test]
fn seeded_a_walk_that_considers_every_row_is_refused_by_the_law() {
    refused(
        the_walk_is_permuted(512, Some(Fault::InspectEveryRow)),
        "inspected",
    );
}

// 3. A watch on named rows.

fn encoded<T: Data>(value: T) -> Option<Vec<u8>> {
    let mut w = Writer::new();
    value.encode(&mut w);
    Some(w.into_bytes())
}

#[test]
fn a_watch_records_each_change_to_its_row_and_none_to_another() {
    let mut s = store(64, 4);
    let entity = |index| Entity {
        index,
        generation: 0,
    };
    let place = |s: &Store, how, before: Option<u32>, after: Option<u32>, mark: &str| {
        let wrote = s.wrote();
        assert_eq!(wrote.len(), 1, "{wrote:?}");
        let found = &wrote[0];
        let values = (found.before.clone(), found.after.clone());
        let expected = (before.and_then(encoded), after.and_then(encoded));
        assert_eq!((found.component, found.index), (Place::ID, 1));
        assert_eq!((found.how, values), (how, expected), "{mark}");
        assert!(line(found.at).contains(mark), "{} is not {mark}", found.at);
    };
    s.columns()[0].watch(1);
    // A guard is one change, however many assignments it makes; the line is the
    // one that took the guard.
    {
        let mut guard = s.get_mut::<Place>(entity(1)).unwrap(); // took the guard
        guard.0 = 5;
        guard.0 = 7;
    }
    place(&s, How::Changed, Some(1), Some(7), "// took the guard");
    // Reading through a guard, and a write to another row, record nothing.
    assert_eq!(s.get_mut::<Place>(entity(1)).unwrap().0, 7);
    s.get_mut::<Place>(entity(2)).unwrap().0 = 9;
    assert_eq!(s.wrote().len(), 0);
    // A query's guard names the query's line.
    let mut all = s.query::<&mut Place>(); // took the query
    all.for_each(|mut place| place.0 += 1);
    drop(all);
    place(&s, How::Changed, Some(7), Some(8), "// took the query");
    s.insert(entity(1), Place(3)); // inserted
    place(&s, How::Inserted, Some(8), Some(3), "// inserted");
    assert_eq!(s.remove::<Place>(entity(1)), Some(Place(3))); // removed
    place(&s, How::Removed, Some(3), None, "// removed");
    s.insert(entity(1), Place(4)); // inserted again
    place(&s, How::Inserted, None, Some(4), "// inserted again");
    assert!(s.despawn(entity(1))); // despawned
    place(&s, How::Despawned, Some(4), None, "// despawned");
    // The watch is on the row: the entity that takes the index is recorded too.
    assert_eq!(s.spawn(Place(6)).index, 1);
    assert_eq!(s.wrote()[0].how, How::Inserted);
    assert_eq!(s.work().counters().changes_recorded(), 7);
    s.columns()[0].unwatch(1);
    // A row that is not watched is not read back when it is inserted or removed.
    s.work().reset();
    s.insert(entity(2), Place(0));
    assert_eq!(s.remove::<Place>(entity(2)), Some(Place(0)));
    assert_eq!(s.wrote().len(), 0);
    assert_eq!(s.work().counters().rows_encoded(), 0);
}

/// A loop that writes `n` unwatched rows counts the same work with no watch, one
/// and a hundred on rows it does not write.
fn only_watched_rows_pay(fault: Option<Fault>) -> Check {
    for n in [600u32, 4_800] {
        only_watched_rows_pay_at(n, fault)?;
    }
    Ok(())
}
fn only_watched_rows_pay_at(n: u32, fault: Option<Fault>) -> Check {
    let counted = |watches: u32| {
        let s = store(512, n);
        fault.into_iter().for_each(|fault| s.work().inject(fault));
        // The rows with a speed are written; the watches are on others.
        (0..watches).for_each(|i| s.columns()[1].watch(3 * i + 1));
        s.work().reset();
        s.query::<&mut Speed>().for_each(|mut speed| speed.0 += 1.0);
        (s.work().counters(), s.wrote().len())
    };
    let (none, recorded) = counted(0);
    // The law, stated before the run: the loop writes the rows that have a
    // speed, and a watch records none of them. An unwatched row is never encoded.
    ensure!(
        none.rows_written() == n.div_ceil(3) as u64 && recorded == 0,
        "a loop over {n} rows wrote {} and recorded {recorded}",
        none.rows_written()
    );
    ensure!(
        none.rows_encoded() == 0,
        "a loop over {n} rows encoded {} of them",
        none.rows_encoded()
    );
    ensure!(
        none.watch_membership_tests() == 0,
        "unwatched guard did extra work: {none:?}"
    );
    for watches in [1, 100] {
        let (some, recorded) = counted(watches);
        ensure!(
            some.watch_membership_tests() <= 2 * n.div_ceil(3) as u64,
            "watch exceeded its test bound: {some:?}"
        );
        ensure!(
            some.rows_written() == none.rows_written() && some.rows_encoded() == 0 && recorded == 0,
            "{watches} watches elsewhere changed the counted work of writing {n} rows: \
             {some:?}, not {none:?}, and {recorded} records"
        );
    }

    Ok(())
}

#[test]
fn a_write_to_an_unwatched_row_costs_the_same_with_a_hundred_watches_elsewhere() {
    only_watched_rows_pay(None).unwrap();
}

#[test]
fn seeded_a_watch_that_records_unwatched_rows_is_refused_by_the_law() {
    refused(
        only_watched_rows_pay(Some(Fault::WatchEveryRow)),
        "watches elsewhere changed the counted work",
    );
}

#[test]
fn unwatched_writes_encode_no_rows() {
    let s = store(64, 64);
    s.work().reset();
    s.query::<&mut Place>().for_each(|mut place| place.0 += 1);
    assert_eq!(s.work().counters().rows_encoded(), 0);
}

fn finite_nearest(fault: bool) -> Check {
    for value in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        for point in [true, false] {
            let mut s = store(64, 1);
            if fault {
                s.work().inject(Fault::NearestUnchecked);
            }
            if !point {
                s.insert(s.at(0).unwrap(), Speed(value));
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                s.query::<&Speed>()
                    .nearest([if point { value } else { 0.0 }], |v| [v.0]);
            }));
            let Err(panic) = result else {
                return Err("nearest accepted a non-finite coordinate".into());
            };
            let message = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap();
            ensure!(
                message.contains(if point { "point" } else { "position" }),
                "{message}"
            );
            ensure!(message.contains("finite"), "{message}");
        }
    }
    Ok(())
}

#[test]
fn nearest_names_a_non_finite_point_or_position() {
    finite_nearest(false).unwrap();
    refused(finite_nearest(true), "non-finite coordinate");
}

#[test]
fn seeded_excess_watch_lookups_are_refused_at_both_sizes() {
    for n in [600, 4_800] {
        refused(
            only_watched_rows_pay_at(n, Some(Fault::WatchExtraWork)),
            "test bound",
        );
    }
}
#[test]
fn seeded_excess_sort_work_is_refused_at_both_sizes() {
    for n in [600, 4_800] {
        refused(
            the_walk_is_permuted_at(512, n, Some(Fault::SortExtraWork)),
            "comparison bound",
        );
    }
}

struct Bomb(u32);
impl Clone for Bomb {
    fn clone(&self) -> Self {
        panic!("seeded clone panic")
    }
}
component!(Bomb, 2, u32, U32);

fn poisoned_watch(fault: bool) -> Check {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let mut s = Store::new(
        64,
        vec![(
            LIST,
            vec![
                Kind::saved::<Place>(Place::ID, "Place", 64),
                Kind::saved::<Speed>(Speed::ID, "Speed", 64),
                Kind::saved_owned::<Bomb>(Bomb::ID, "Bomb", 64),
            ],
        )],
    );
    let entity = s.spawn((Place(1), Bomb(2)));
    let capture = s.capture();
    s.columns()[0].watch(entity.index);
    if fault {
        s.work().inject(Fault::WatchReadsPoison);
    }
    let mut guard = s.get_mut::<Place>(entity).unwrap();
    guard.0 = 3;
    let poisoned = catch_unwind(AssertUnwindSafe(|| {
        s.get_mut::<Bomb>(entity).unwrap().0 = 4
    }));
    ensure!(poisoned.is_err(), "clone did not poison the store");
    let before = s.work().counters();
    let dropped = catch_unwind(AssertUnwindSafe(|| drop(guard)));
    ensure!(dropped.is_ok(), "watched cleanup read a poisoned store");
    ensure!(
        s.work().counters().rows_encoded() == before.rows_encoded()
            && s.work().counters().changes_recorded() == before.changes_recorded(),
        "watched cleanup encoded or recorded after poison"
    );
    drop(capture);
    Ok(())
}
#[test]
#[cfg_attr(miri, ignore = "run separately with the leak check disabled")]
fn a_watched_guard_dropped_after_poison_reads_and_records_nothing() {
    poisoned_watch(false).unwrap();
    refused(poisoned_watch(true), "cleanup read");
}

#[test]
fn a_derived_watch_uses_a_type_checked_codec_for_guards_and_structure() {
    let mut store = Store::new(
        64,
        vec![(LIST, vec![Kind::derived::<Place>(Place::ID, "Place", 64)])],
    );
    let e = store.spawn(Place(1));
    let column = &store.columns()[0];
    let refused =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| column.watch_as::<u64>()));
    assert!(refused.is_err());
    column.watch_as::<Place>();
    column.watch(e.index);
    store.get_mut::<Place>(e).unwrap().0 = 2;
    store.remove::<Place>(e);
    store.insert(e, Place(3));
    let records = store.wrote();
    assert_eq!(records.len(), 3);
    let bytes = |n: u32| Some(n.to_le_bytes().to_vec());
    assert_eq!(
        (records[0].before.clone(), records[0].after.clone()),
        (bytes(1), bytes(2))
    );
    assert_eq!(
        (records[1].before.clone(), records[1].after.clone()),
        (bytes(2), None)
    );
    assert_eq!(
        (records[2].before.clone(), records[2].after.clone()),
        (None, bytes(3))
    );
    assert!(store.columns()[0].kind().shape().is_none());
}
