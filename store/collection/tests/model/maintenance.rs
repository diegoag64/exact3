use crate::{
    counted::Counted,
    durable::{Fault, FaultStore},
    fixture::*,
};
use exact_collection::Engine;
use exact_collection_api::*;
use exact_store_api::{Bound, Range, Store};
use std::time::Instant;

pub(crate) fn row(index: u32) -> Row {
    Message {
        id: format!("{index:08}"),
        thread: "room\0".into(),
        sent_at: f64::from(index),
        from: "sender".into(),
        text: "v".repeat(200),
    }
    .row()
}

pub(crate) fn span(first: u32) -> Span {
    let cut = |index| {
        Cut::Before(
            SCHEMA
                .collection(MESSAGES)
                .unwrap()
                .position(&row(index))
                .unwrap(),
        )
    };
    Span {
        lo: cut(first),
        hi: cut(first + 1_000),
        ..all()
    }
}

pub(crate) fn accepted(reply: ApplyReply) -> Counts {
    let ApplyReply::Accepted(ack) = reply else {
        panic!("{reply:?}")
    };
    ack.counts
}

pub(crate) fn fill(engine: &mut Engine<'_, impl Store>, n: u32) -> u64 {
    accepted(engine.source_grant(0).apply(&batch(
        1,
        [delta(DeltaEdit::Mark(Mark {
            span: all(),
            coverage: Coverage::Loaded,
        }))],
    )));
    for (index, start) in (0..n).step_by(1_000).enumerate() {
        while engine.maintain().unwrap() {}
        let mut input = batch(
            index as u64 + 2,
            (start..start + 1_000).map(|i| delta(DeltaEdit::Put(row(i)))),
        );
        input.durability = Durability::Relaxed;
        assert_eq!(
            accepted(engine.source_grant(0).apply(&input)).inserted,
            1_000
        );
    }
    u64::from(n / 1_000) + 2
}

pub(crate) fn replace(engine: &mut Engine<'_, impl Store>, seq: u64, first: u32) -> Batch {
    let ticket = engine
        .source_grant(1)
        .begin_page(MESSAGES, span(first))
        .unwrap();
    batch(
        seq,
        [delta(DeltaEdit::Replace(Page {
            ticket,
            served_position: None,
            rows: (first..first + 1_000)
                .map(|i| {
                    let mut row = row(i);
                    row.fields[4] = Value::Text("u".repeat(200));
                    row
                })
                .collect(),
        }))],
    )
}

pub(crate) fn hole(seq: u64, first: u32) -> Batch {
    batch(
        seq,
        [delta(DeltaEdit::Mark(Mark {
            span: span(first),
            coverage: Coverage::Hole,
        }))],
    )
}

pub(crate) fn refusal_fixture(engine: &mut Engine<'_, impl Store>) {
    accepted(engine.source_grant(0).apply(&batch(
        1,
        [
            delta(DeltaEdit::Mark(Mark {
                span: all(),
                coverage: Coverage::Loaded,
            })),
            delta(DeltaEdit::Put(row(0))),
        ],
    )));
}

pub(crate) fn refuse_then_reprepare<S: Store>(
    mut engine: Engine<'_, FaultStore<Counted<S>>>,
    expected: Refusal,
    fault: Fault,
) -> S {
    let store_contents = |store: &dyn Store| {
        let mut entries = Vec::new();
        store
            .range(
                Range {
                    lo: Bound::Unbounded,
                    hi: Bound::Unbounded,
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut |k, v| {
                    entries.push((k.to_vec(), v.to_vec()));
                    true
                },
            )
            .unwrap();
        entries
    };
    let marked = span(0);
    let initial = engine.open(demand(Anchor::Start)).unwrap();
    let lease = initial.lease;
    assert!(engine.return_credit(lease, initial.next).unwrap().is_none());
    let rows = engine
        .current(lease)
        .unwrap()
        .rows()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 1);
    let ticket = engine
        .source_grant(1)
        .begin_page(MESSAGES, marked.clone())
        .unwrap();
    let before = store_contents(engine.store());
    engine.store().inner().take();
    engine.store().fault.set(fault);
    assert_eq!(engine.mark_hole(MESSAGES, &marked), Err(expected));
    assert_eq!(engine.store().inner().take().maintenance, 0);
    assert_eq!(store_contents(engine.store()), before);
    assert!(!engine.reclaim().unwrap());
    assert_eq!(engine.store().inner().take().commits, 0);
    assert_eq!(
        engine
            .current(lease)
            .unwrap()
            .rows()
            .cloned()
            .collect::<Vec<_>>(),
        rows
    );
    assert!(engine.take_receipt(lease).unwrap().is_none());

    while engine.maintain().unwrap() {}
    // The captured ticket still admits a page, and an intervening mark spends
    // the generation that was available when the refused mark was prepared.
    let fresh = row(1);
    let next = engine.resume(CHAT).unwrap().head + 1;
    accepted(engine.source_grant(1).apply(&batch(
        next,
        [delta(DeltaEdit::Replace(Page {
            ticket,
            served_position: None,
            rows: vec![fresh.clone()],
        }))],
    )));
    assert_eq!(
        engine.lookup(MESSAGES, &key("00000001")).unwrap(),
        Some(fresh)
    );
    engine.mark_hole(MESSAGES, &span(2_000)).unwrap();
    let retry_ticket = engine
        .source_grant(1)
        .begin_page(MESSAGES, marked.clone())
        .unwrap();
    engine.mark_hole(MESSAGES, &marked).unwrap();
    assert_eq!(
        engine.source_grant(1).cancel_page(&retry_ticket),
        Err(Refusal::StaleTicket)
    );
    assert!(engine.lookup(MESSAGES, &key("00000001")).unwrap().is_none());
    assert!(engine.take_receipt(lease).unwrap().is_some());
    let job_prefix = [
        exact_collection::storage::collection_prefix(MESSAGES).as_slice(),
        &[4],
    ]
    .concat();
    let jobs: Vec<_> = store_contents(engine.store())
        .into_iter()
        .filter_map(|(key, _)| {
            key.strip_prefix(job_prefix.as_slice())
                .map(|generation| u64::from_be_bytes(generation.try_into().unwrap()))
        })
        .collect();
    assert_eq!(jobs, [1, 2]);
    engine.into_store().into_inner().into_inner()
}

#[cfg(not(target_arch = "wasm32"))]
mod sqlite {
    use super::*;
    use exact_store_api::{
        Batch as StoreBatch, Durability as Flush, Operation, Refusal as StoreRefusal,
        StoreDirectory,
    };
    use exact_store_sqlite::SqliteDirectory;

    fn mark_cost(n: u32, fault: Fault) -> Result<(), &'static str> {
        let root = tempfile::tempdir().unwrap();
        let store = SqliteDirectory::open_exclusive(root.path(), 1).unwrap();
        let mut engine = Engine::new(&SCHEMA, FaultStore::new(Counted::new(store))).unwrap();
        let seq = fill(&mut engine, n);
        let page = replace(&mut engine, seq, n / 2);
        engine.store().inner().take();
        let start = Instant::now();
        assert_eq!(accepted(engine.source_grant(1).apply(&page)).edited, 1_000);
        let page_work = engine.store().inner().take();
        println!(
            "{n} rows, SQLite page in {:?}: {page_work:?}",
            start.elapsed()
        );
        assert_eq!((page_work.commits, page_work.maintenance), (1, 0));
        engine.store().fault.set(fault);
        let start = Instant::now();
        accepted(engine.source_grant(0).apply(&hole(seq + 1, n * 4 / 5)));
        let work = engine.store().inner().take();
        println!("{n} rows, SQLite mark in {:?}: {work:?}", start.elapsed());
        if work.maintenance == 0 {
            let start = Instant::now();
            let more = engine.maintain().unwrap();
            let slices = engine.store().inner().take().maintenance;
            println!(
                "{n} rows, SQLite maintenance in {:?}: {slices} slice, more={more}",
                start.elapsed()
            );
            assert_eq!(slices, 1);
            while engine.maintain().unwrap() {}
        }
        SqliteDirectory
            .close(engine.into_store().into_inner().into_inner())
            .unwrap();
        if work.maintenance != 0 {
            return Err("hole mark ran SQLite maintenance");
        }
        assert_eq!(work.commits, 1);
        Ok(())
    }

    #[test]
    #[ignore = "512,000 retained rows on SQLite"]
    fn sqlite_hole_mark_after_page() {
        for n in [64_000, 512_000] {
            mark_cost(n, Fault::None).unwrap();
            assert_eq!(
                mark_cost(n, Fault::DrainBeforeCommit),
                Err("hole mark ran SQLite maintenance")
            );
            println!("drain before commit: hole mark ran SQLite maintenance");
        }
    }

    #[test]
    fn sqlite_mark_refusal_keeps_ticket_job_and_view() {
        for (expected, fault) in [
            (Refusal::Busy, Fault::None),
            (Refusal::Full, Fault::Refuse(StoreRefusal::Full)),
        ] {
            let root = tempfile::tempdir().unwrap();
            // The shared handle has no light-edit exemption above the WAL gate.
            let store = SqliteDirectory.open(root.path(), 1).unwrap();
            let mut engine = Engine::new(&SCHEMA, store).unwrap();
            refusal_fixture(&mut engine);
            let mut store = engine.into_store();
            if expected == Refusal::Busy {
                let crossing = StoreBatch::new([Operation::Put(
                    b"pressure".to_vec(),
                    vec![0; 2 * 1024 * 1024],
                )])
                .unwrap();
                store.commit(&crossing, Flush::Strict).unwrap();
            }
            let engine = Engine::new(&SCHEMA, FaultStore::new(Counted::new(store))).unwrap();
            SqliteDirectory
                .close(refuse_then_reprepare(engine, expected, fault))
                .unwrap();
        }
    }

    #[test]
    fn sqlite_follower_batch_coalesces_ordered_deltas_and_cursor_atomically_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        crate::source_records::check_follower_coalescing_store(
            || SqliteDirectory::open_exclusive(dir.path(), 1).unwrap(),
            |store| SqliteDirectory.close(store).unwrap(),
        )
        .unwrap();
    }
}
