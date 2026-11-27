use crate::{counted::Counted, fixture::*, workload::Reading, FileIo};
use exact_collection::Engine;
use exact_collection_api::{
    Anchor, ApplyReply, Coverage, Cut, DeltaEdit, Identity, Located, Mark, Page, Row, Span,
};
use exact_store_api::{Batch, Durability, Store};
use std::{hint::black_box, time::Instant};

const ROWS: u32 = 512_000;

fn row(index: u32) -> Row {
    Message {
        id: format!("{index:08}"),
        thread: "room\0".into(),
        sent_at: f64::from(index),
        from: "sender".into(),
        text: "v".repeat(200),
    }
    .row()
}

fn at(index: u32) -> Located {
    let position = SCHEMA
        .collection(MESSAGES)
        .unwrap()
        .position(&row(index))
        .unwrap();
    Located {
        identity: Identity {
            collection: MESSAGES,
            key: position.key.clone(),
        },
        position,
    }
}

fn accepted(reply: ApplyReply) -> exact_collection_api::Counts {
    let ApplyReply::Accepted(ack) = reply else {
        panic!("collection refused: {reply:?}");
    };
    ack.counts
}

fn publish<S: Store>(engine: &mut Engine<'_, Counted<S>>, receipt: exact_collection_api::Receipt) {
    let work = engine.store();
    work.publication_attempt();
    work.receipt(&exact_collection_api::encode(&SCHEMA, &receipt).unwrap());
    assert!(engine
        .return_credit(receipt.lease, receipt.next)
        .unwrap()
        .is_none());
}

pub(super) fn prepare(store: impl Store) {
    let mut engine = Engine::new(&SCHEMA, store).unwrap();
    accepted(engine.source_grant(0).apply(&batch(
        1,
        [delta(DeltaEdit::Mark(Mark {
            span: all(),
            coverage: Coverage::Loaded,
        }))],
    )));
    for (i, first) in (0..ROWS).step_by(1_000).enumerate() {
        while engine.maintain().unwrap() {}
        let mut input = batch(
            i as u64 + 2,
            (first..first + 1_000).map(|index| delta(DeltaEdit::Put(row(index)))),
        );
        input.durability = exact_collection_api::Durability::Relaxed;
        assert_eq!(
            accepted(engine.source_grant(0).apply(&input)).inserted,
            1_000
        );
    }
    let mut store = engine.into_store();
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    while store.maintain().unwrap() {}
}

pub(super) fn run<S: Store>(
    reading: Reading<'_>,
    open: impl FnOnce() -> S,
    io: impl Fn(&S) -> FileIo,
) {
    let start = Instant::now();
    let mut engine = Engine::new(&SCHEMA, Counted::new(open())).unwrap();
    let mut demand = crate::fixture::demand(Anchor::At(at(250_000)));
    demand.after = 49;
    let receipt = engine.open(demand.clone()).unwrap();
    let lease = receipt.lease;
    assert!(engine.current(lease).unwrap().rows().len() >= 50);
    publish(&mut engine, receipt);
    let counts = engine.store().take();
    reading.row(
        "cold-50",
        start,
        io(engine.store().store_ref()),
        counts.seeks as u64,
        counts.returned_bytes as u64,
    );
    engine.close(lease).unwrap();

    while engine.maintain().unwrap() {}
    engine.store().take();
    io(engine.store().store_ref());
    let start = Instant::now();
    let span = Span {
        lo: Cut::Before(at(250_000).position),
        hi: Cut::Before(at(251_000).position),
        ..all()
    };
    let ticket = engine.source_grant(1).begin_page(MESSAGES, span).unwrap();
    let input = batch(
        514,
        [delta(DeltaEdit::Replace(Page {
            ticket,
            served_position: None,
            rows: (250_000..251_000)
                .map(|index| {
                    let mut found = row(index);
                    found.fields[4] = exact_collection_api::Value::Text("u".repeat(200));
                    found
                })
                .collect(),
        }))],
    );
    let counts = accepted(engine.source_grant(1).apply(&input));
    assert_eq!(counts.edited, 1_000);
    let counts = engine.store().take();
    reading.row(
        "page-1000",
        start,
        io(engine.store().store_ref()),
        counts.seeks as u64,
        counts.submitted_bytes as u64,
    );

    let start = Instant::now();
    let receipt = engine.open(demand.clone()).unwrap();
    let lease = receipt.lease;
    publish(&mut engine, receipt);
    let counts = engine.store().take();
    reading.row(
        "window-open",
        start,
        io(engine.store().store_ref()),
        counts.seeks as u64,
        counts.returned_bytes as u64,
    );
    let start = Instant::now();
    for index in 1..=200 {
        demand.anchor = Anchor::At(at(250_000 + index * 64));
        let receipt = engine
            .move_to(lease, demand.clone())
            .unwrap()
            .expect("refill receipt");
        black_box(engine.current(lease).unwrap().rows().count());
        publish(&mut engine, receipt);
    }
    let counts = engine.store().take();
    assert!(counts.seeks >= 200);
    reading.row(
        "window-200",
        start,
        io(engine.store().store_ref()),
        counts.seeks as u64,
        counts.returned_bytes as u64,
    );
    engine.close(lease).unwrap();

    // A 1,000-row hole keeps the reclaim just beyond one bounded slice.
    let start = Instant::now();
    let mut span = all();
    span.lo = Cut::Before(at(400_000).position);
    span.hi = Cut::Before(at(401_000).position);
    accepted(engine.source_grant(0).apply(&batch(
        515,
        [delta(DeltaEdit::Mark(Mark {
            span,
            coverage: Coverage::Hole,
        }))],
    )));
    let counts = engine.store().take();
    reading.row(
        "hole",
        start,
        io(engine.store().store_ref()),
        counts.seeks as u64,
        counts.submitted_bytes as u64,
    );
    let start = Instant::now();
    let mut slices = 1;
    while engine.reclaim().unwrap() {
        slices += 1;
        assert!(slices < 8, "reclaim did not settle");
    }
    let counts = engine.store().take();
    assert_eq!(counts.order_reads, 1_000);
    reading.row(
        "reclaim",
        start,
        io(engine.store().store_ref()),
        counts.seeks as u64,
        counts.submitted_bytes as u64,
    );
    assert!(engine.lookup(MESSAGES, &key("00400000")).unwrap().is_none());
}
