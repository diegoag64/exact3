#[path = "window_schedules.rs"]
mod schedules;

use crate::{
    consumer::{Answer, Consumer},
    counted::Counted,
    fixture::*,
    order::attach,
    reference::Reference,
};
use exact_collection::{Engine, View};
use exact_collection_api::*;
use exact_store_api::{Store, StoreDirectory};
use exact_store_memory::Directories;
use std::path::Path;

#[test]
fn window_matches_candidate_run() {
    let memory = Directories::default();
    compare(
        || memory.open(Path::new("window"), 1).unwrap(),
        |s| memory.close(s).unwrap(),
    );
    #[cfg(not(target_arch = "wasm32"))]
    {
        use exact_store_sqlite::SqliteDirectory;
        let dir = tempfile::tempdir().unwrap();
        compare(
            || SqliteDirectory::open_exclusive(dir.path(), 1).unwrap(),
            |s| SqliteDirectory.close(s).unwrap(),
        );
    }
}

fn compare<S: Store>(open: impl Fn() -> S, close: impl Fn(S)) {
    let mut trace = Trace::new(open());
    trace.apply(std::iter::once(mark(all(), Coverage::Loaded)).chain((0..300).map(put)));
    let mut start = demand(Anchor::Start);
    start.after = 49;
    let first = trace.open(&start);
    assert_eq!(
        trace.engine.open(start.clone()).unwrap_err(),
        Refusal::LeaseExists
    );
    trace.present(&start, first);
    trace.engine.store().take();
    let mut near = demand(Anchor::At(at(5)));
    near.after = 49;
    let next = trace.move_to(&near).unwrap();
    assert_eq!(
        trace.engine.store().take().seeks,
        0,
        "motion above the lead threshold"
    );
    assert_eq!(next.anchor, Some(at(5)));
    assert!(matches!(next.changes, Changes::Edit(ref edits) if edits.is_empty()));
    trace.present_quiet_motion(&near, next);

    let mut refill = demand(Anchor::At(at(64)));
    refill.after = 49;
    let old = snapshot(trace.engine.current(trace.lease).unwrap());
    trace.engine.store().take();
    let next = trace.move_to(&refill).unwrap();
    let counts = trace.engine.store().take();
    let expected = trace.reference.window(&refill, [false; 2]).unwrap();
    let entering = expected
        .rows
        .iter()
        .filter(|r| !old.rows.iter().any(|old| r.at.identity == old.at.identity))
        .count();
    assert_eq!(
        counts.primary_seeks, entering,
        "warm refill reread an overlapping body"
    );
    trace.present(&refill, next);

    refill.velocity_rows_per_second = -500.0;
    let next = trace.move_to(&refill).unwrap();
    trace.present(&refill, next);
    trace.apply([put(800)]);
    assert_eq!(trace.engine.take_receipt(trace.lease).unwrap(), None);
    assert_eq!(trace.engine.store().take().publication_attempts, 0);
    assert_eq!(trace.move_to(&refill), None);

    let boundary = Span {
        lo: Cut::Before(at(70).position),
        hi: Cut::After(at(99).position),
        ..all()
    };
    let mark_head = trace.head + 1;
    trace.apply([mark(boundary.clone(), Coverage::Hole)]);
    let next = trace.take().unwrap();
    trace.present(&refill, next);
    let mut inside = demand(Anchor::At(at(80)));
    let next = trace.move_to(&inside).unwrap();
    assert_eq!(next.low.state, EdgeState::Hole);
    trace.present(&inside, next);
    let ticket = trace.begin(boundary.clone());
    let next = trace.take().unwrap();
    assert_eq!(next.high.state, EdgeState::Loading);
    trace.present(&inside, next);
    trace.reference.cancel(&ticket).unwrap();
    trace.engine.source_grant(0).cancel_page(&ticket).unwrap();
    let next = trace.take().unwrap();
    trace.present(&inside, next);
    trace.apply([put(80)]);
    let next = trace.take().unwrap();
    trace.present(&inside, next);
    assert_eq!(
        trace.consumer.answer().unwrap().rows.len(),
        1,
        "retired rows escaped the hole"
    );
    trace.engine.reclaim().unwrap();
    assert_eq!(trace.take(), None);
    let ticket = trace.begin(boundary);
    let loading = trace.take().unwrap();
    trace.present(&inside, loading);
    assert!(trace.head > mark_head);
    trace.apply([delta(DeltaEdit::Replace(Page {
        ticket,
        served_position: None,
        rows: (70..100).map(row).collect(),
    }))]);
    let next = trace.take().unwrap();
    trace.present(&inside, next);

    trace.apply([delta(DeltaEdit::Put(message("0080", 94.5)))]);
    let moved = trace.take().unwrap();
    assert_eq!(
        moved.anchor.as_ref().unwrap().position.order[1],
        Value::Number(94.5)
    );
    trace.apply([delta(DeltaEdit::Remove(key("0080")))]);
    assert_eq!(trace.take(), None);
    inside.anchor = Anchor::At(at_row(message("0080", 94.5)));
    trace.present_followed(&inside, moved);

    let mut end = demand(Anchor::End);
    end.velocity_rows_per_second = -500.0;
    let inflight = trace.move_to(&end).unwrap();
    let mut newest = demand(Anchor::At(at(155)));
    newest.after = 2;
    assert_eq!(trace.move_to(&start), None);
    assert_eq!(trace.move_to(&newest), None);
    let released = trace
        .engine
        .return_credit(trace.lease, trace.consumer.base())
        .unwrap()
        .unwrap();
    assert_eq!(released.generation, inflight.generation + 2);
    assert_eq!(
        trace.consumer.apply(
            inflight,
            (0, trace.lease, released.generation),
            &newest,
            released.next
        ),
        Err("receipt is superseded")
    );
    trace.present(&newest, released);

    let inflight = trace.move_to(&end).unwrap();
    let repair = trace
        .engine
        .return_credit(trace.lease, inflight.next + 10)
        .unwrap()
        .unwrap();
    assert!(matches!(repair.changes, Changes::Reset(_)));
    assert_eq!(repair.base, inflight.next + 10);
    assert_eq!(
        trace
            .engine
            .return_credit(trace.lease, repair.base)
            .unwrap(),
        None
    );
    assert_eq!(
        trace
            .engine
            .return_credit(trace.lease, repair.next)
            .unwrap(),
        None
    );

    trace.engine.close(trace.lease).unwrap();
    close(trace.engine.into_store().into_inner());
    trace.engine = Engine::new(&SCHEMA, Counted::new(open())).unwrap();
    assert!(matches!(
        trace.engine.current(trace.lease),
        Err(Refusal::LostAuthority)
    ));
    let first = trace.open(&end);
    trace.present(&end, first);
    close(trace.engine.into_store().into_inner());
}

struct Trace<S> {
    engine: Engine<'static, Counted<S>>,
    reference: Reference<'static>,
    head: u64,
    lease: u64,
    consumer: Consumer,
}

impl<S: Store> Trace<S> {
    fn new(store: S) -> Self {
        Self {
            engine: Engine::new(&SCHEMA, Counted::new(store)).unwrap(),
            reference: Reference::new(&SCHEMA, 0),
            head: 0,
            lease: 0,
            consumer: Consumer::default(),
        }
    }

    fn apply(&mut self, edits: impl IntoIterator<Item = Delta>) {
        self.head += 1;
        let input = batch(self.head, edits);
        let expected = self.reference.apply(input.clone());
        assert!(matches!(expected, ApplyReply::Accepted(_)), "{expected:?}");
        assert_eq!(self.engine.source_grant(0).apply(&input), expected);
    }

    fn begin(&mut self, span: Span) -> Ticket {
        let actual = self
            .engine
            .source_grant(0)
            .begin_page(MESSAGES, span.clone())
            .unwrap();
        assert_eq!(self.reference.begin(MESSAGES, span).unwrap(), actual);
        actual
    }

    fn open(&mut self, demand: &Demand) -> Receipt {
        let receipt = self.engine.open(demand.clone()).unwrap();
        self.lease = receipt.lease;
        self.consumer = Consumer::default();
        receipt
    }

    fn move_to(&mut self, demand: &Demand) -> Option<Receipt> {
        self.engine.move_to(self.lease, demand.clone()).unwrap()
    }

    fn take(&mut self) -> Option<Receipt> {
        self.engine.take_receipt(self.lease).unwrap()
    }

    fn deliver(&mut self, demand: &Demand, receipt: Receipt) -> u64 {
        let next = receipt.next;
        self.consumer
            .apply(
                roundtrip(&receipt),
                (0, self.lease, receipt.generation),
                demand,
                next,
            )
            .unwrap();
        assert_eq!(
            self.consumer.answer().unwrap(),
            &snapshot(self.engine.current(self.lease).unwrap())
        );
        next
    }

    fn present(&mut self, demand: &Demand, receipt: Receipt) {
        let base = self.deliver(demand, receipt);
        let expected = self.reference.window(demand, [false; 2]).unwrap();
        let observed = self.consumer.answer().unwrap();
        assert_eq!(observed.anchor, expected.anchor, "anchor differs");
        assert_eq!(
            (&observed.low, &observed.high),
            (&expected.low, &expected.high),
            "edges differ"
        );
        assert_eq!(
            observed.rows.len(),
            expected.rows.len(),
            "run has a different number of rows"
        );
        assert!(
            observed.rows == expected.rows,
            "run identities or bodies differ"
        );
        assert_eq!(observed.head, expected.head, "source head differs");
        assert_eq!(self.engine.return_credit(self.lease, base).unwrap(), None);
    }

    fn present_quiet_motion(&mut self, demand: &Demand, receipt: Receipt) {
        let base = self.deliver(demand, receipt);
        assert_eq!(self.engine.return_credit(self.lease, base).unwrap(), None);
    }

    fn present_followed(&mut self, demand: &Demand, first: Receipt) {
        let base = self.deliver(demand, first);
        let next = self
            .engine
            .return_credit(self.lease, base)
            .unwrap()
            .unwrap();
        self.present(demand, next);
        assert_eq!(self.consumer.answer().unwrap().anchor, Some(at(95)));
    }
}

fn snapshot(view: &View) -> Answer {
    Answer {
        head: view.head,
        anchor: view.anchor.clone(),
        low: view.low.clone(),
        high: view.high.clone(),
        rows: view.rows().cloned().collect(),
    }
}

fn row(n: u32) -> Row {
    message(&format!("{n:04}"), f64::from(n))
}

fn put(n: u32) -> Delta {
    delta(DeltaEdit::Put(row(n)))
}

fn at(n: u32) -> Located {
    at_row(row(n))
}

fn at_row(row: Row) -> Located {
    attach(SCHEMA.collection(MESSAGES).unwrap(), row)
        .unwrap()
        .at
}

fn mark(span: Span, coverage: Coverage) -> Delta {
    delta(DeltaEdit::Mark(Mark { span, coverage }))
}

#[test]
fn window_work_short() {
    for size in [1_000, 8_000] {
        let directories = Directories::default();
        let store = directories.open(Path::new("window-work"), 1).unwrap();
        check_work(store, size, "sequential", 1, WorkSeed::None).unwrap();
    }
}

#[test]
#[ignore = "large retained window controls"]
fn window_work_large() {
    work_sizes([1_000, 8_000, 64_000, 512_000]);
}

fn work_sizes(sizes: [u32; 4]) {
    for size in sizes {
        for (distribution, multiplier) in [("sequential", 1), ("scattered", 7919)] {
            let directories = Directories::default();
            let store = directories.open(Path::new("window-work"), 1).unwrap();
            check_work(store, size, distribution, multiplier, WorkSeed::None).unwrap();
            #[cfg(not(target_arch = "wasm32"))]
            {
                use exact_store_sqlite::SqliteDirectory;
                let dir = tempfile::tempdir().unwrap();
                let store = SqliteDirectory::open_exclusive(dir.path(), 1).unwrap();
                check_work(store, size, distribution, multiplier, WorkSeed::None).unwrap();
            }
        }
    }
}

#[derive(Clone, Copy)]
enum WorkSeed {
    None,
    ReadOverlap,
    SeekFromStart,
    OffWindow,
}

#[test]
fn seeded_window_work() {
    for (seed, expected) in [
        (WorkSeed::ReadOverlap, "refill fetched a retained body"),
        (
            WorkSeed::SeekFromStart,
            "refill visited a prefix before the seek",
        ),
        (WorkSeed::OffWindow, "off-window edit did view work"),
    ] {
        let directories = Directories::default();
        let store = directories.open(Path::new("window-work-seed"), 1).unwrap();
        let error = check_work(store, 1_000, "sequential", 1, seed).unwrap_err();
        assert_eq!(error, expected);
        println!("{error}");
    }
}

fn check_work<S: Store>(
    store: S,
    n: u32,
    distribution: &str,
    multiplier: u32,
    seed: WorkSeed,
) -> Result<(), &'static str> {
    use exact_collection::storage::{collection_prefix, order_key, primary_key};
    use exact_store_api::{Bound, Range};
    use std::time::Instant;

    let at = |index| at_row(work_row(index, n, multiplier));
    let mut engine = Engine::new(&SCHEMA, Counted::new(store)).unwrap();
    assert!(matches!(
        engine
            .source_grant(0)
            .apply(&batch(1, [mark(all(), Coverage::Loaded)])),
        ApplyReply::Accepted(_)
    ));
    let mut seq = 1;
    for start in (0..n).step_by(2_000) {
        while engine.maintain().unwrap() {}
        seq += 1;
        let input = batch(
            seq,
            (start..n.min(start + 2_000))
                .map(|idx| delta(DeltaEdit::Put(work_row(idx, n, multiplier)))),
        );
        let ApplyReply::Accepted(ack) = engine.source_grant(0).apply(&input) else {
            panic!("fixture put was refused");
        };
        assert_eq!(ack.counts.inserted, input.deltas.len() as u32);
    }
    while engine.maintain().unwrap() {}
    let c = SCHEMA.collection(MESSAGES).unwrap();
    let mut start = demand(Anchor::Start);
    start.after = 49;
    engine.store().take();
    let opened_at = Instant::now();
    let initial = engine.open(start.clone()).unwrap();
    let lease = initial.lease;
    let mut consumer = Consumer::default();
    present_work(&mut engine, &mut consumer, &start, initial.clone());
    let counts = engine.store().take();
    let row_count = consumer.answer().unwrap().rows.len();
    assert_eq!(row_count, 178);
    check_count(counts, row_count, 0)?;
    println!(
        "{n} {distribution} {} open e={row_count} g=0 {}/{} {:?}, {} bytes",
        std::any::type_name::<S>(),
        counts.seeks,
        counts.returned,
        opened_at.elapsed(),
        encode(&SCHEMA, &initial).unwrap().len()
    );

    let at_test = Instant::now();
    let mut anchor = demand(Anchor::At(at(64)));
    anchor.after = 49;
    if matches!(seed, WorkSeed::ReadOverlap) {
        engine
            .store()
            .get(&primary_key(c, &at(64).identity.key).unwrap())
            .unwrap()
            .unwrap();
    }
    let next = engine.move_to(lease, anchor.clone()).unwrap().unwrap();
    let previous = consumer.answer().unwrap().rows.clone();
    present_work(&mut engine, &mut consumer, &anchor, next.clone());
    let runway = previous[(64 + anchor.after as usize + 1)..].to_vec();
    assert_eq!(runway.len(), 64);
    let mut runway_bytes = Vec::new();
    runway.write(&mut runway_bytes).unwrap();
    let following = &consumer.answer().unwrap().rows;
    let entering = changed(following, &previous);
    let e = entering + changed(&previous, following);
    let counts = engine.store().take();
    if counts.primary_seeks != entering {
        return Err("refill fetched a retained body");
    }
    check_count(counts, e, 0)?;
    check_edit_count(&next, e);
    println!(
        "{n} {distribution} {} refill e={e} g=0 {}/{} {:?}, lead {} rows and {} bytes",
        std::any::type_name::<S>(),
        counts.seeks,
        counts.returned,
        at_test.elapsed(),
        runway.len(),
        runway_bytes.len()
    );

    let mut jump = demand(Anchor::At(at(n / 2)));
    jump.after = 49;
    let old = consumer.answer().unwrap().rows.clone();
    if matches!(seed, WorkSeed::SeekFromStart) {
        let mut family = collection_prefix(MESSAGES).to_vec();
        family.push(2);
        let end = order_key(c, &at(n / 2).position, 0).unwrap();
        engine
            .store()
            .range(
                Range {
                    lo: Bound::Included(&family),
                    hi: Bound::Excluded(&end),
                    reverse: false,
                    limit: n as usize,
                },
                &mut |_, _| true,
            )
            .unwrap();
    }
    let jumped_at = Instant::now();
    let next = engine.move_to(lease, jump.clone()).unwrap().unwrap();
    present_work(&mut engine, &mut consumer, &jump, next.clone());
    let rows = &consumer.answer().unwrap().rows;
    let e = changed(&old, rows) + changed(rows, &old);
    let counts = engine.store().take();
    if counts.order_reads > 2 + e + rows.len().min(old.len()) {
        return Err("refill visited a prefix before the seek");
    }
    check_count(counts, e, 0)?;
    check_edit_count(&next, e);
    println!(
        "{n} {distribution} {} jump e={e} g=0 {}/{} {:?}",
        std::any::type_name::<S>(),
        counts.seeks,
        counts.returned,
        jumped_at.elapsed()
    );

    jump.velocity_rows_per_second = -500.0;
    let old = rows.clone();
    let reversed_at = Instant::now();
    let next = engine.move_to(lease, jump.clone()).unwrap().unwrap();
    present_work(&mut engine, &mut consumer, &jump, next.clone());
    let rows = &consumer.answer().unwrap().rows;
    let e = changed(&old, rows) + changed(rows, &old);
    let entering = changed(rows, &old);
    let counts = engine.store().take();
    assert_eq!(
        counts.primary_seeks, entering,
        "reversal reread an overlapping body"
    );
    check_count(counts, e, 0)?;
    check_edit_count(&next, e);
    println!(
        "{n} {distribution} {} reversal e={e} g=0 {}/{} {:?}",
        std::any::type_name::<S>(),
        counts.seeks,
        counts.returned,
        reversed_at.elapsed()
    );

    let far = work_row(n - 1, n, multiplier);
    assert!(matches!(
        engine
            .source_grant(0)
            .apply(&batch(seq + 1, [delta(DeltaEdit::Put(far))])),
        ApplyReply::Accepted(_)
    ));
    engine.store().take();
    if matches!(seed, WorkSeed::OffWindow) {
        engine
            .store()
            .get(&primary_key(c, &at(n - 1).identity.key).unwrap())
            .unwrap();
    }
    let receipt = engine.take_receipt(lease).unwrap();
    if receipt.is_some() || engine.store().take().seeks != 0 {
        return Err("off-window edit did view work");
    }
    let mut row = work_row(n / 2, n, multiplier);
    row.fields[4] = Value::Text("edit".into());
    assert!(matches!(
        engine
            .source_grant(0)
            .apply(&batch(seq + 2, [delta(DeltaEdit::Put(row))])),
        ApplyReply::Accepted(_)
    ));
    engine.store().take();
    let receipt = engine.take_receipt(lease).unwrap().unwrap();
    let bytes = encode(&SCHEMA, &receipt).unwrap().len();
    assert!(
        matches!(&receipt.changes, Changes::Edit(edits) if matches!(edits.as_slice(), [Edit::Update(_)]))
    );
    present_work(&mut engine, &mut consumer, &jump, receipt);
    let counts = engine.store().take();
    assert_eq!(counts.seeks, 0, "a body edit read the store");
    println!(
        "{n} {distribution} {} in-run update e=1 g=0 {}/{} {bytes} bytes",
        std::any::type_name::<S>(),
        counts.seeks,
        counts.returned
    );
    Ok(())
}

fn work_row(index: u32, count: u32, multiplier: u32) -> Row {
    let key = u64::from(index) * u64::from(multiplier) % u64::from(count);
    message(&format!("{key:06}"), f64::from(index))
}

fn changed(from: &Run, to: &Run) -> usize {
    from.iter()
        .filter(|row| !to.iter().any(|other| other == *row))
        .count()
}

fn check_count(counts: crate::counted::Counts, e: usize, g: usize) -> Result<(), &'static str> {
    if counts.seeks > 8 + 3 * g + 3 * e {
        return Err("window exceeded its seek bound");
    }
    if counts.returned > 10 + 4 * g + 4 * e {
        return Err("window exceeded its returned-entry bound");
    }
    Ok(())
}

fn check_edit_count(receipt: &Receipt, e: usize) {
    let Changes::Edit(edits) = &receipt.changes else {
        panic!("motion reset the base");
    };
    assert!(edits.len() <= 2 * e);
}

fn present_work<S: Store>(
    engine: &mut Engine<'_, Counted<S>>,
    consumer: &mut Consumer,
    demand: &Demand,
    receipt: Receipt,
) {
    let (lease, base) = (receipt.lease, receipt.next);
    engine.store().publication_attempt();
    engine.store().receipt(&encode(&SCHEMA, &receipt).unwrap());
    consumer
        .apply(
            roundtrip(&receipt),
            (0, lease, receipt.generation),
            demand,
            base,
        )
        .unwrap();
    assert_eq!(engine.return_credit(lease, base).unwrap(), None);
    assert_eq!(
        consumer.answer().unwrap(),
        &snapshot(engine.current(lease).unwrap())
    );
}

#[test]
fn seeded_window_receipts_and_caps() {
    let memory = Directories::default();
    let store = memory.open(Path::new("window-receipt-seeds"), 1).unwrap();
    let mut trace = Trace::new(store);
    trace.apply(std::iter::once(mark(all(), Coverage::Loaded)).chain((0..300).map(put)));
    let mut start = demand(Anchor::Start);
    start.after = 127;
    let receipt = trace.open(&start);
    let mut quiet = receipt.clone();
    quiet.base = quiet.next;
    quiet.next += 1;
    trace.present(&start, receipt.clone());
    check_quiet(trace.take()).unwrap();
    refused(check_quiet(Some(quiet)), "quiet frame produced a receipt");

    let wrong_open = Receipt {
        anchor: Some(at(1)),
        ..receipt.clone()
    };
    let answer = trace.reference.window(&start, [false; 2]).unwrap();
    checked_open(&start, &answer, receipt.clone()).unwrap();
    refused(
        checked_open(&start, &answer, wrong_open),
        "cold open resolved a different anchor",
    );

    let mut too_many = receipt.clone();
    let Changes::Reset(rows) = &mut too_many.changes else {
        unreachable!()
    };
    assert_eq!(rows.len(), 256);
    rows.push(attach(SCHEMA.collection(MESSAGES).unwrap(), row(256)).unwrap());
    refused(check_cap(&too_many), "encoded run exceeds 256 rows");
    let mut oversized = start.clone();
    oversized.after = 256;
    assert_eq!(
        trace
            .engine
            .move_to(trace.lease, oversized.clone())
            .unwrap_err(),
        trace.reference.window(&oversized, [false; 2]).unwrap_err()
    );
    assert_eq!(
        trace.engine.current(trace.lease).unwrap().anchor,
        Some(at(0))
    );

    let mut wanted = demand(Anchor::At(at(20)));
    wanted.velocity_rows_per_second = -500.0;
    let initial = trace.move_to(&wanted).unwrap();
    trace.present(&wanted, initial);
    trace.apply([delta(DeltaEdit::Put(message("0020", 28.5)))]);
    let moved = trace.take().unwrap();
    trace.apply([delta(DeltaEdit::Remove(key("0020")))]);
    check_single_credit(trace.take()).unwrap();
    refused(
        check_single_credit(Some(moved.clone())),
        "two receipts spent one frame credit",
    );

    let presented = trace.deliver(&wanted, moved);
    let fallback = trace
        .engine
        .return_credit(trace.lease, presented)
        .unwrap()
        .unwrap();
    let mut last = wanted.clone();
    last.anchor = Anchor::At(at_row(message("0020", 28.5)));
    let answer = trace.reference.window(&last, [false; 2]).unwrap();
    check_anchor(&answer, &fallback).unwrap();
    let wrong_fallback = Receipt {
        anchor: Some(at(21)),
        ..fallback.clone()
    };
    refused(
        check_anchor(&answer, &wrong_fallback),
        "anchor sought its original position",
    );
    trace.present(&last, fallback);

    let first = trace.move_to(&start).unwrap();
    let newest = demand(Anchor::End);
    assert_eq!(trace.move_to(&newest), None);
    let accepted = trace
        .engine
        .return_credit(trace.lease, trace.consumer.base())
        .unwrap()
        .unwrap();
    let verdict = trace.consumer.apply(
        roundtrip(&first),
        (0, trace.lease, accepted.generation),
        &newest,
        accepted.next,
    );
    refused(verdict, "receipt is superseded");
    trace.present(&newest, accepted);
    trace.engine.close(trace.lease).unwrap();

    let gap = Span {
        lo: Cut::Before(at(60).position),
        hi: Cut::After(at(160).position),
        ..all()
    };
    trace.apply([mark(gap, Coverage::Hole)]);
    let receipt = trace.open(&start);
    let expected = trace.reference.window(&start, [false; 2]).unwrap();
    check_cut_run(&start, &expected, receipt.clone()).unwrap();
    let mut retired = receipt.clone();
    let Changes::Reset(rows) = &mut retired.changes else {
        unreachable!()
    };
    rows.push(attach(SCHEMA.collection(MESSAGES).unwrap(), row(60)).unwrap());
    refused(
        check_cut_run(&start, &expected, retired),
        "retired generation appeared during reclaim",
    );
    let mut false_end = receipt.clone();
    false_end.high = Edge {
        state: EdgeState::End,
        cut: Cut::High,
    };
    refused(
        check_cut_run(&start, &expected, false_end),
        "end edge was claimed past a hole",
    );
    trace.present(&start, receipt.clone());
    trace.engine.reclaim().unwrap();
    assert_eq!(trace.take(), None);
    trace.engine.close(trace.lease).unwrap();

    let large = |i: u32| {
        let mut row = row(i);
        row.fields[4] = Value::Text("b".repeat(300_000));
        DeltaEdit::Put(row)
    };
    for i in 1..=17 {
        trace.apply([delta(large(i))]);
    }
    let mut start = demand(Anchor::Start);
    start.after = 12;
    let receipt = trace.open(&start);
    check_cap(&receipt).unwrap();
    let mut too_large = receipt.clone();
    let Changes::Reset(rows) = &mut too_large.changes else {
        unreachable!()
    };
    rows.push(
        attach(
            SCHEMA.collection(MESSAGES).unwrap(),
            match large(14) {
                DeltaEdit::Put(row) => row,
                _ => unreachable!(),
            },
        )
        .unwrap(),
    );
    refused(check_cap(&too_large), "encoded run exceeds 4 MiB");
    start.after = 15;
    let expected = trace.reference.window(&start, [false; 2]).unwrap_err();
    trace
        .engine
        .return_credit(trace.lease, receipt.next)
        .unwrap();
    assert_eq!(
        trace.engine.move_to(trace.lease, start).unwrap_err(),
        expected
    );
}

fn refused(result: Result<(), &'static str>, expected: &'static str) {
    assert_eq!(result.unwrap_err(), expected);
    println!("{expected}");
}

fn check_quiet(receipt: Option<Receipt>) -> Result<(), &'static str> {
    receipt
        .is_none()
        .then_some(())
        .ok_or("quiet frame produced a receipt")
}

fn check_single_credit(receipt: Option<Receipt>) -> Result<(), &'static str> {
    receipt
        .is_none()
        .then_some(())
        .ok_or("two receipts spent one frame credit")
}

fn check_cap(receipt: &Receipt) -> Result<(), &'static str> {
    let Changes::Reset(rows) = &receipt.changes else {
        return Err("open did not reset the run");
    };
    if rows.len() > 256 {
        return Err("encoded run exceeds 256 rows");
    }
    let mut encoded = Vec::new();
    rows.write(&mut encoded).unwrap();
    if encoded.len() > 4 * 1024 * 1024 {
        return Err("encoded run exceeds 4 MiB");
    }
    Ok(())
}

fn answer(demand: &Demand, receipt: Receipt) -> Answer {
    let mut consumer = Consumer::default();
    let owner = (receipt.grant, receipt.lease, receipt.generation);
    let next = receipt.next;
    consumer
        .apply(roundtrip(&receipt), owner, demand, next)
        .unwrap();
    consumer.answer().unwrap().clone()
}

fn checked_open(demand: &Demand, expected: &Answer, receipt: Receipt) -> Result<(), &'static str> {
    check_cap(&receipt)?;
    if expected.anchor != receipt.anchor {
        return Err("cold open resolved a different anchor");
    }
    assert_eq!(&answer(demand, receipt), expected);
    Ok(())
}

fn check_anchor(expected: &Answer, receipt: &Receipt) -> Result<(), &'static str> {
    (expected.anchor == receipt.anchor)
        .then_some(())
        .ok_or("anchor sought its original position")
}

fn check_cut_run(demand: &Demand, expected: &Answer, receipt: Receipt) -> Result<(), &'static str> {
    let actual = answer(demand, receipt);
    if actual.rows != expected.rows {
        return Err("retired generation appeared during reclaim");
    }
    if actual.high != expected.high {
        return Err("end edge was claimed past a hole");
    }
    assert_eq!(&actual, expected);
    Ok(())
}

#[test]
fn window_refusal_keeps_interest_and_base() {
    use crate::durable::{Fault, FaultStore};
    let memory = Directories::default();
    let store = FaultStore::new(memory.open(Path::new("window-refusal"), 1).unwrap());
    let mut trace = Trace::new(store);
    trace.apply([mark(all(), Coverage::Loaded), put(0), put(1)]);
    let demand = demand(Anchor::Start);
    let first = trace.open(&demand);
    trace.present(&demand, first);
    let previous = snapshot(trace.engine.current(trace.lease).unwrap());

    let change = [delta(DeltaEdit::Remove(key("0000")))];
    let refused = trace
        .engine
        .source_grant(0)
        .apply(&batch(3, change.clone()));
    assert_eq!(refused, ApplyReply::Refused(Refusal::Gap(2)));
    trace.engine.store().store_ref().fault.set(Fault::Busy);
    let aborted = trace
        .engine
        .source_grant(0)
        .apply(&batch(2, change.clone()));
    assert_eq!(aborted, ApplyReply::Refused(Refusal::Busy));
    assert_eq!(
        snapshot(trace.engine.current(trace.lease).unwrap()),
        previous
    );
    assert_eq!(trace.take(), None);
    trace.apply(change);
    let delivery = trace.take().unwrap();
    trace.present(&demand, delivery);
}

#[test]
fn window_demand_generation_exposes_deferred_supersession() {
    let memory = Directories::default();
    let store = memory.open(Path::new("window-generation"), 1).unwrap();
    let mut trace = Trace::new(store);
    trace.apply(std::iter::once(mark(all(), Coverage::Loaded)).chain((0..200).map(put)));
    let start = demand(Anchor::Start);
    let first = trace.open(&start);
    let lease = first.lease;
    trace.present(&start, first);

    let end = demand(Anchor::End);
    let outstanding = trace.move_to(&end).unwrap();
    assert_eq!(
        trace.engine.demand_generation(lease).unwrap(),
        outstanding.generation
    );
    assert_eq!(trace.move_to(&end), None);
    assert_eq!(
        trace.engine.demand_generation(lease).unwrap(),
        outstanding.generation
    );
    let mut wrong = end.clone();
    wrong.velocity_rows_per_second = f64::INFINITY;
    assert_eq!(
        trace.engine.move_to(lease, wrong),
        Err(Refusal::WrongNumber)
    );
    assert_eq!(
        trace.engine.demand_generation(lease).unwrap(),
        outstanding.generation
    );
    assert_eq!(trace.move_to(&start), None);
    let generation = trace.engine.demand_generation(lease).unwrap();
    assert_eq!(generation, outstanding.generation + 1);
    let base = trace.consumer.base();
    let mut seeded = trace.consumer.clone();
    seeded
        .apply(
            outstanding.clone(),
            (0, lease, outstanding.generation),
            &end,
            outstanding.next,
        )
        .expect("the seed uses the obsolete generation");
    assert_ne!(
        seeded.base(),
        base,
        "the obsolete number admits the superseded receipt"
    );
    refused(
        trace.consumer.apply(
            outstanding.clone(),
            (0, lease, generation),
            &end,
            outstanding.next,
        ),
        "receipt is superseded",
    );
    assert_eq!(trace.consumer.base(), base);
    let fresh = trace.engine.return_credit(lease, base).unwrap().unwrap();
    assert_eq!(fresh.generation, generation);
    trace.present(&start, fresh);
    assert_eq!(trace.engine.demand_generation(lease).unwrap(), generation);
    trace.engine.close(lease).unwrap();
    assert_eq!(
        trace.engine.demand_generation(lease),
        Err(Refusal::LostAuthority)
    );
}

#[test]
fn window_filling_keeps_the_usable_run() {
    let memory = Directories::default();
    let store = memory.open(Path::new("window-filling"), 1).unwrap();
    let mut trace = Trace::new(store);
    trace.apply(std::iter::once(mark(all(), Coverage::Loaded)).chain((0..350).map(put)));
    let mut visible = demand(Anchor::At(at(180)));
    visible.before = 3;
    visible.after = 3;
    let in_flight = trace.open(&visible);
    let usable = snapshot(trace.engine.current(trace.lease).unwrap());
    assert_eq!(
        (usable.low.state.clone(), usable.high.state.clone()),
        (EdgeState::Loaded, EdgeState::Loaded)
    );
    visible.anchor = Anchor::At(at(250));
    assert_eq!(trace.move_to(&visible), None);
    let filling = snapshot(trace.engine.current(trace.lease).unwrap());
    assert_eq!(
        filling.high,
        Edge {
            state: EdgeState::Filling,
            cut: usable.high.cut.clone()
        }
    );
    assert_eq!(filling.rows, usable.rows);
    visible.velocity_rows_per_second = -500.0;
    assert_eq!(trace.move_to(&visible), None);
    let reversed = snapshot(trace.engine.current(trace.lease).unwrap());
    assert_eq!(
        reversed.low,
        Edge {
            state: EdgeState::Filling,
            cut: usable.low.cut.clone()
        }
    );
    assert_eq!(reversed.high, usable.high);
    assert_eq!(reversed.rows, usable.rows);
    let ready = trace.engine.return_credit(trace.lease, 0).unwrap().unwrap();
    assert_eq!(ready.generation, in_flight.generation + 2);
    trace.present(&visible, ready);
}

#[test]
fn window_receipt_bytes() {
    let memory = Directories::default();
    let store = memory.open(Path::new("window-bytes"), 1).unwrap();
    let mut trace = Trace::new(store);
    trace.apply(std::iter::once(mark(all(), Coverage::Loaded)).chain((0..50).map(put)));
    let start = demand(Anchor::Start);
    let receipt = trace.open(&start);
    assert!(matches!(&receipt.changes, Changes::Reset(rows) if rows.len() == 50));
    let reset = encode(&SCHEMA, &receipt).unwrap().len();
    trace.present(&start, receipt);
    trace.apply([delta(DeltaEdit::Put(message("arrival", 25.5)))]);
    let receipt = trace.take().unwrap();
    assert!(
        matches!(&receipt.changes, Changes::Edit(edits) if matches!(edits.as_slice(), [Edit::Insert(_)]))
    );
    let arrival = encode(&SCHEMA, &receipt).unwrap().len();
    trace.present(&start, receipt);
    println!("50-row open {reset} bytes, one in-run arrival {arrival} bytes");
}

#[test]
#[ignore = "four sizes on map and exclusive SQLite"]
fn window_in_run_edit_work() {
    edit_work_sizes([1_000, 8_000, 64_000, 512_000]);
}

fn edit_work_sizes(sizes: impl IntoIterator<Item = u32>) {
    for n in sizes {
        for (arrangement, multiplier) in [("sequential", 1), ("scattered", 7919)] {
            let memory = Directories::default();
            let store = memory.open(Path::new("edit-work"), 1).unwrap();
            edit_work(store, n, arrangement, multiplier, false);
            #[cfg(not(target_arch = "wasm32"))]
            {
                let dir = tempfile::tempdir().unwrap();
                let store =
                    exact_store_sqlite::SqliteDirectory::open_exclusive(dir.path(), 1).unwrap();
                edit_work(store, n, arrangement, multiplier, false);
            }
        }
    }
}

#[test]
fn seeded_window_point_work() {
    let memory = Directories::default();
    let store = memory.open(Path::new("point-work-seeds"), 1).unwrap();
    edit_work(store, 1_000, "sequential", 1, true);
}

fn edit_work<S: Store>(store: S, n: u32, arrangement: &str, multiplier: u32, seeded: bool) {
    use std::time::Instant;
    let mut engine = Engine::new(&SCHEMA, Counted::new(store)).unwrap();
    let mut seq = 1;
    let row = |i| work_row(i, n, multiplier);
    let mut submit = |engine: &mut Engine<'_, Counted<S>>, deltas| {
        let input = batch(seq, deltas);
        let reply = engine.source_grant(0).apply(&input);
        assert!(matches!(reply, ApplyReply::Accepted(_)), "{reply:?}");
        seq += 1;
    };
    submit(&mut engine, vec![mark(all(), Coverage::Loaded)]);
    for start in (0..n).step_by(2_000) {
        while engine.maintain().unwrap() {}
        submit(
            &mut engine,
            (start..n.min(start + 2_000))
                .map(|i| delta(DeltaEdit::Put(row(i))))
                .collect(),
        );
    }
    while engine.maintain().unwrap() {}
    let middle = n / 2;
    let put = |row| delta(DeltaEdit::Put(row));
    let move_row = |i, to| {
        let mut row = row(i);
        row.fields[2] = Value::Number(to);
        put(row)
    };
    let edit = |i| {
        let mut row = row(i);
        row.fields[4] = Value::Text("new body".into());
        put(row)
    };
    let center = demand(Anchor::At(at_row(row(middle))));
    let mut end = demand(Anchor::End);
    end.velocity_rows_per_second = -500.0;
    for (name, demand, deltas, e, enters) in [
        ("body", &center, vec![edit(middle + 10)], 1, false),
        (
            "insert",
            &center,
            vec![put(message("new", f64::from(middle) + 5.5))],
            2,
            false,
        ),
        (
            "remove",
            &center,
            vec![delta(DeltaEdit::Remove(
                at_row(row(middle + 20)).identity.key,
            ))],
            2,
            true,
        ),
        (
            "move within",
            &center,
            vec![move_row(middle + 30, f64::from(middle) + 3.5)],
            1,
            false,
        ),
        (
            "move out",
            &center,
            vec![move_row(middle + 40, f64::from(n) - 0.5)],
            2,
            true,
        ),
        (
            "move in",
            &center,
            vec![move_row(4, f64::from(middle) + 6.5)],
            2,
            false,
        ),
        (
            "16 bodies",
            &center,
            (middle + 50..middle + 66).map(edit).collect(),
            16,
            false,
        ),
        (
            "end arrival",
            &end,
            vec![put(message("tail", f64::from(n)))],
            2,
            false,
        ),
    ] {
        let mut consumer = Consumer::default();
        let initial = engine.open(demand.clone()).unwrap();
        let lease = initial.lease;
        present_work(&mut engine, &mut consumer, demand, initial);
        let base = consumer.clone();
        let prior = &base.answer().unwrap().rows;
        engine.store().take();
        let start = Instant::now();
        submit(&mut engine, deltas);
        let receipt = engine.take_receipt(lease).unwrap().unwrap();
        let bytes = encode(&SCHEMA, &receipt).unwrap().len();
        present_work(&mut engine, &mut consumer, demand, receipt.clone());
        let elapsed = start.elapsed();
        let counts = engine.store().delivery_reads();
        engine.store().take();
        println!(
            "{n} {arrangement} {} {name} e={e} g=0 {}/{} {:?}, {bytes} bytes",
            std::any::type_name::<S>(),
            counts.seeks,
            counts.returned,
            elapsed
        );
        engine.close(lease).unwrap();
        let cold = engine.open(demand.clone()).unwrap();
        let expected = answer(demand, cold.clone());
        engine.close(cold.lease).unwrap();
        check_point_work(
            name,
            counts,
            e,
            enters,
            prior,
            &expected,
            consumer.answer().unwrap(),
            &receipt,
            bytes,
        )
        .unwrap();
        if seeded {
            seed_point_work(&engine, demand, name, e, enters, base, &expected, receipt);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn seed_point_work<S: Store>(
    engine: &Engine<'_, Counted<S>>,
    demand: &Demand,
    name: &str,
    e: usize,
    enters: bool,
    base: Consumer,
    expected: &Answer,
    mut receipt: Receipt,
) {
    use exact_collection::storage::{order_key, primary_key};
    use exact_store_api::{Bound, Range};
    let collection = SCHEMA.collection(MESSAGES).unwrap();
    let prior = &base.answer().unwrap().rows;
    let unchanged = prior[0].clone();
    engine.store().take();
    let Changes::Edit(edits) = &mut receipt.changes else {
        unreachable!()
    };
    let why = match name {
        "body" => {
            let first = order_key(collection, &prior[0].at.position, 0).unwrap();
            let last = order_key(collection, &prior.last().unwrap().at.position, 0).unwrap();
            engine
                .store()
                .range(
                    Range {
                        lo: Bound::Included(&first),
                        hi: Bound::Included(&last),
                        reverse: false,
                        limit: prior.len(),
                    },
                    &mut |_, _| true,
                )
                .unwrap();
            assert_eq!(engine.store().counts().order_reads, prior.len());
            "body edit read the store"
        }
        "insert" => {
            let key = primary_key(collection, &unchanged.at.identity.key).unwrap();
            assert!(engine.store().get(&key).unwrap().is_some());
            "insert refetched a retained body"
        }
        "remove" => {
            let before = edits.len();
            edits.retain(|edit| !matches!(edit, Edit::Insert(_)));
            assert_eq!(edits.len() + 1, before);
            "remove left the run short without reading an entering position"
        }
        "move within" => {
            edits.push(Edit::Delete(Delete {
                index: 0,
                identity: unchanged.at.identity.clone(),
            }));
            edits.push(Edit::Insert(Insert {
                index: 0,
                row: unchanged,
            }));
            "move deleted an unchanged neighbour"
        }
        _ => return,
    };
    let mut actual = base.clone();
    actual
        .apply(
            roundtrip(&receipt),
            (0, receipt.lease, receipt.generation),
            demand,
            receipt.next,
        )
        .unwrap();
    if name == "remove" {
        assert_eq!(actual.answer().unwrap().rows.len() + 1, expected.rows.len());
    }
    refused(
        check_point_work(
            name,
            engine.store().take(),
            e,
            enters,
            prior,
            expected,
            actual.answer().unwrap(),
            &receipt,
            bytes_for(&receipt),
        ),
        why,
    );
}

fn bytes_for(receipt: &Receipt) -> usize {
    encode(&SCHEMA, receipt).unwrap().len()
}

#[allow(clippy::too_many_arguments)]
fn check_point_work(
    name: &str,
    counts: crate::counted::Counts,
    e: usize,
    enters: bool,
    prior: &Run,
    expected: &Answer,
    actual: &Answer,
    receipt: &Receipt,
    bytes: usize,
) -> Result<(), &'static str> {
    if matches!(name, "body" | "16 bodies") && counts.seeks != 0 {
        return Err("body edit read the store");
    }
    if counts.primary_seeks > usize::from(enters) {
        return Err("insert refetched a retained body");
    }
    if actual != expected || (enters && counts.order_reads == 0) {
        return Err("remove left the run short without reading an entering position");
    }
    let Changes::Edit(edits) = &receipt.changes else {
        return Err("point commit reset its base");
    };
    for edit in edits {
        if let Edit::Delete(Delete { identity, .. }) = edit {
            if expected.rows.iter().any(|r| &r.at.identity == identity) {
                return Err("move deleted an unchanged neighbour");
            }
        }
    }
    check_count(counts, e, 0)?;
    check_edit_count(receipt, e);
    let largest = prior
        .iter()
        .chain(&expected.rows)
        .map(|row| {
            let mut data = Vec::new();
            row.write(&mut data).unwrap();
            data.len()
        })
        .max()
        .unwrap();
    assert!(bytes <= 128 + 8 * largest + 2 * e * (largest + 32));
    Ok(())
}
