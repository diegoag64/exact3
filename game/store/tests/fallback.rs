//! Fallback derived columns (LLP 1183.005 P2): reading a derived column falls
//! back to its layout-identical source column where the derived column has no
//! row, holds conflict cleanly with source writes, and marks are the union.

use exact_game_data::{fnv1a, Data, DecodeError, Reader, Shape, Writer};
use exact_game_store::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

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

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Source(u32);

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DerivedVal(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tag(u32);

component!(Source, 0, Saved);
component!(DerivedVal, 1, Derived);
component!(Tag, 2, Saved);

fn store(rows: usize) -> Store {
    let kinds = vec![
        Kind::saved::<Source>(Source::ID, "Source", rows),
        Kind::derived::<DerivedVal>(DerivedVal::ID, "DerivedVal", rows),
        Kind::saved::<Tag>(Tag::ID, "Tag", rows),
    ];
    let mut s = Store::new(rows, vec![(LIST, kinds)]);
    // SAFETY: `Source` and `DerivedVal` are both `#[repr(transparent)]` over `u32`.
    unsafe { s.set_fallback::<Source, DerivedVal>() };
    s
}

#[test]
fn pure_and_mixed_fallback_reads_match_across_page_sizes() {
    let sizes = if cfg!(miri) {
        &[64][..]
    } else {
        &[64, 512][..]
    };
    for &rows in sizes {
        let mut s = store(rows);
        let n = (rows * 2 + 19) as u32;
        let mut ents = Vec::new();
        for i in 0..n {
            let e = s.spawn(Tag(i));
            // Page 0: pure fallback (no own DerivedVal); Page 1+: mixed with holes.
            if !i.is_multiple_of(11) {
                s.insert(e, Source(1000 + i));
            }
            if i >= rows as u32 && i.is_multiple_of(3) && !i.is_multiple_of(11) {
                s.insert(e, DerivedVal(2000 + i));
            }
            ents.push(e);
        }
        let expected = |i: u32| -> Option<u32> {
            if i.is_multiple_of(11) {
                None
            } else if i >= rows as u32 && i.is_multiple_of(3) {
                Some(2000 + i)
            } else {
                Some(1000 + i)
            }
        };
        // Own vs effective presence and single-row get.
        for (i, &e) in ents.iter().enumerate() {
            let i = i as u32;
            let want = expected(i);
            assert_eq!(s.has::<DerivedVal>(e), want.is_some());
            assert_eq!(
                s.own_has::<DerivedVal>(e),
                i >= rows as u32 && i.is_multiple_of(3) && !i.is_multiple_of(11)
            );
            assert_eq!(s.get::<DerivedVal>(e).map(|r| r.0), want);
        }
        // Query iter, for_each, Option<&DerivedVal>, with, without.
        let got: Vec<(u32, u32)> = s
            .query::<&DerivedVal>()
            .iter()
            .map(|(e, d)| (e.index, d.0))
            .collect();
        let want_all: Vec<(u32, u32)> =
            (0..n).filter_map(|i| expected(i).map(|v| (i, v))).collect();
        assert_eq!(got, want_all);

        let opt: Vec<(u32, Option<u32>)> = s
            .query::<(&Tag, Option<&DerivedVal>)>()
            .iter()
            .map(|(e, (_, d))| (e.index, d.map(|v| v.0)))
            .collect();
        assert_eq!(opt, (0..n).map(|i| (i, expected(i))).collect::<Vec<_>>());

        let with_d: Vec<u32> = s
            .query::<&Tag>()
            .with::<DerivedVal>()
            .iter()
            .map(|(e, _)| e.index)
            .collect();
        assert_eq!(with_d, want_all.iter().map(|(i, _)| *i).collect::<Vec<_>>());

        let without_d: Vec<u32> = s
            .query::<&Tag>()
            .without::<DerivedVal>()
            .iter()
            .map(|(e, _)| e.index)
            .collect();
        assert_eq!(
            without_d,
            (0..n)
                .filter(|i| expected(*i).is_none())
                .collect::<Vec<_>>()
        );

        // Dense traversal for_each_run on pure and mixed pages (plus permuted order).
        let mut run_rows = Vec::new();
        s.query::<(&DerivedVal, &mut Tag)>()
            .for_each_run(|first, (ds, tags)| {
                assert_eq!(ds.len(), tags.len());
                for (k, (d, t)) in ds.iter().zip(tags.iter_mut()).enumerate() {
                    let idx = first + k as u32;
                    assert_eq!(t.0, idx);
                    run_rows.push((idx, d.0));
                }
            });
        assert_eq!(run_rows, want_all);

        #[cfg(debug_assertions)]
        {
            s.work().permute(Some(7));
            let mut perm_rows = Vec::new();
            s.query::<(&DerivedVal, &mut Tag)>()
                .for_each_run(|first, (ds, tags)| {
                    assert_eq!(ds.len(), 1);
                    assert_eq!(tags.len(), 1);
                    perm_rows.push((first, ds[0].0));
                });
            s.work().permute(None);
            perm_rows.sort_unstable();
            assert_eq!(perm_rows, want_all);
        }

        // Pages API: get, word, and for_each_run across full and sub-ranges.
        let pages = s.pages::<DerivedVal>();
        assert_eq!(pages.len(), (n as usize).div_ceil(rows));
        let mut page_rows = Vec::new();
        for p in 0..pages.len() {
            let page = pages.page(p).unwrap();
            page.for_each_run(0..rows, |start, slice| {
                for (k, d) in slice.iter().enumerate() {
                    page_rows.push(((p * rows + start + k) as u32, d.0));
                }
            });
            // Sub-range crossing a 64-row word boundary when page size > 64.
            let lo = 5.min(rows);
            let hi = (rows - 3).max(lo);
            let mut sub = Vec::new();
            page.for_each_run(lo..hi, |start, slice| {
                for (k, d) in slice.iter().enumerate() {
                    sub.push(((p * rows + start + k) as u32, d.0));
                }
            });
            let want_sub: Vec<(u32, u32)> = (p * rows + lo..p * rows + hi)
                .filter(|&i| (i as u32) < n)
                .filter_map(|i| expected(i as u32).map(|v| (i as u32, v)))
                .collect();
            assert_eq!(sub, want_sub);
        }
        assert_eq!(page_rows, want_all);
        drop(pages);

        // Mutable query on DerivedVal visits ONLY own rows (never mutates Source).
        let mut own_mut = Vec::new();
        s.query::<&mut DerivedVal>().for_each_entity(|e, mut d| {
            d.0 += 1;
            own_mut.push(e.index);
        });
        assert!(own_mut
            .iter()
            .all(|&i| i >= rows as u32 && i % 3 == 0 && i % 11 != 0));
        assert_eq!(s.get::<Source>(ents[1]).unwrap().0, 1001);
    }
}

#[test]
fn fallback_holds_conflict_with_source_writes_and_allow_disjoint_shapes() {
    let mut s = store(64);
    let e0 = s.spawn((Source(10), Tag(1)));
    let e1 = s.spawn((Source(20), DerivedVal(200), Tag(2)));
    let e2 = s.spawn(Source(30)); // no Tag

    // Holding Ref<DerivedVal> refuses get_mut<Source> on the same entity (both fallback and own).
    for e in [e0, e1] {
        let r = s.get::<DerivedVal>(e).unwrap();
        let err = catch_unwind(AssertUnwindSafe(|| drop(s.get_mut::<Source>(e))));
        assert!(
            err.is_err(),
            "source write should conflict with derived read"
        );
        drop(r);
        // After dropping Ref, source write succeeds.
        s.get_mut::<Source>(e).unwrap().0 += 1;
    }

    // Holding Mut<Source> refuses get<DerivedVal> and pages<DerivedVal>.
    let m = s.get_mut::<Source>(e0).unwrap();
    assert!(catch_unwind(AssertUnwindSafe(|| drop(s.get::<DerivedVal>(e0)))).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| drop(s.pages::<DerivedVal>()))).is_err());
    drop(m);

    // Query (&mut Source, &DerivedVal) conflicts and leaves no partial holds.
    assert!(catch_unwind(AssertUnwindSafe(|| {
        s.query::<(&mut Source, &DerivedVal)>().for_each(|_| {});
    }))
    .is_err());
    // And (&mut Source).with::<DerivedVal>() conflicts too.
    assert!(catch_unwind(AssertUnwindSafe(|| {
        s.query::<&mut Source>()
            .with::<DerivedVal>()
            .for_each(|_| {});
    }))
    .is_err());
    // Store is still clean after refused queries.
    assert_eq!(s.get::<DerivedVal>(e0).unwrap().0, 11);

    // Disjoint shapes work: query (&DerivedVal, &Tag) does not conflict with get_mut<Source>(e2).
    // Matches e0 and e1 (2 rows), incrementing e2 twice.
    s.query::<(&DerivedVal, &Tag)>().for_each(|_| {
        s.get_mut::<Source>(e2).unwrap().0 += 1;
    });
    assert_eq!(s.get::<DerivedVal>(e2).unwrap().0, 32);
}

#[test]
fn fallback_marks_and_captures_follow_both_columns() {
    let mut s = store(64);
    let e0 = s.spawn(Source(1));
    let e1 = s.spawn((Source(2), DerivedVal(20)));
    let e2 = s.spawn(Source(3));
    let snap = s.capture();

    let since = s.revision();
    s.get_mut::<Source>(e0).unwrap().0 = 10;
    s.get_mut::<DerivedVal>(e1).unwrap().0 = 200;
    let marked: Vec<(u32, bool)> = s.marked_presence::<DerivedVal>(since).collect();
    assert_eq!(marked, vec![(e0.index, true), (e1.index, true)]);
    let changed: Vec<Entity> = s.changed::<DerivedVal>(since).collect();
    assert_eq!(changed, vec![e0, e1]);
    let pages = s.pages::<DerivedVal>();
    let changed_words: Vec<_> = pages.changed(since).collect();
    assert_eq!(changed_words.len(), 1);
    assert_eq!(changed_words[0].0, 0);
    assert_eq!(changed_words[0].1[0], 0b11);
    drop(pages);

    // Removing own DerivedVal reveals Source and marks DerivedVal as still present.
    let since = s.revision();
    s.remove::<DerivedVal>(e1);
    assert_eq!(s.get::<DerivedVal>(e1).unwrap().0, 2);
    assert_eq!(
        s.marked_presence::<DerivedVal>(since).collect::<Vec<_>>(),
        vec![(e1.index, true)]
    );

    // Removing Source on a fallback entity marks DerivedVal as absent.
    let since = s.revision();
    s.remove::<Source>(e2);
    assert!(!s.has::<DerivedVal>(e2));
    assert_eq!(
        s.marked_presence::<DerivedVal>(since).collect::<Vec<_>>(),
        vec![(e2.index, false)]
    );

    // Capture open preserves fallback binding.
    let opened = Store::open(&snap);
    assert_eq!(opened.get::<DerivedVal>(e0).unwrap().0, 1);
    assert_eq!(opened.get::<DerivedVal>(e1).unwrap().0, 20);
    assert_eq!(opened.get::<DerivedVal>(e2).unwrap().0, 3);
}
