use crate::{
    counted::{Counted, Counts as Work},
    durable::{Fault, FaultStore},
    fixture::*,
    marks::{cut, mark, put},
};
use exact_collection::Engine;
use exact_collection_api::*;
use exact_store_api::StoreDirectory;
use exact_store_memory::Directories;
use std::{path::Path, time::Instant};

fn accepted(reply: ApplyReply) -> Counts {
    let ApplyReply::Accepted(ack) = reply else {
        panic!("{reply:?}");
    };
    ack.counts
}

fn check(work: Work, d: usize, s: usize, b: usize) -> Result<(), &'static str> {
    if work.returned > 4 + 8 * d + 8 * s + 4 * b {
        return Err("replacement returned entries beyond 4+8d+8s+4b");
    }
    if work.seeks > 4 + 6 * d + 6 * s + 3 * b {
        return Err("replacement made seeks beyond 4+6d+6s+3b");
    }
    if work.submitted > 2 + 3 * d + 5 * s + 2 * b {
        return Err("replacement submitted entries beyond 2+3d+5s+2b");
    }
    Ok(())
}

fn control(n: u32, peer_count: usize, fault: Fault) -> Result<(), &'static str> {
    let map = Directories::default();
    let store = map.open(Path::new("page work"), 1).unwrap();
    let mut engine = Engine::new(&SCHEMA, FaultStore::new(Counted::new(store))).unwrap();
    let mut seq = 0;
    for base in (0..n).step_by(1_000) {
        seq += 1;
        let end = (base + 1_000).min(n);
        let input = batch(seq, (base..end).map(|i| put(&i.to_string(), f64::from(i))));
        assert_eq!(
            accepted(engine.source_grant(0).apply(&input)).inserted,
            end - base
        );
    }
    seq += 1;
    accepted(engine.source_grant(0).apply(&batch(
        seq,
        [
            mark(cut("lo", 23.5), cut("hi", 25.5), Coverage::Hole),
            mark(cut("lo", 22.5), cut("hi", 26.5), Coverage::Loaded),
        ],
    )));
    let span = Span {
        lo: cut("lo", 20.5),
        hi: cut("hi", 27.5),
        ..all()
    };
    let ticket = engine
        .source_grant(1)
        .begin_page(MESSAGES, span.clone())
        .unwrap();
    let disjoint = Span {
        lo: span.hi.clone(),
        ..all()
    };
    for i in 0..peer_count {
        let peer = if i % 2 == 0 { &disjoint } else { &span };
        engine
            .source_grant(1)
            .begin_page(MESSAGES, peer.clone())
            .unwrap();
    }
    engine.store().inner().take();
    let start = Instant::now();
    seq += 1;
    accepted(
        engine
            .source_grant(0)
            .apply(&batch(seq, [put("outside", f64::from(n) + 1.0)])),
    );
    let point = engine.store().inner().take();
    #[cfg(debug_assertions)]
    assert_eq!(
        engine.page_visits(),
        (0, 0),
        "point put visited a ticket or remove stamp"
    );
    check(point, 1, 0, 0)?;
    println!(
        "{n} rows, {peer_count} peers, point {:?}: {}/{}/{} seeks/returned/submitted",
        start.elapsed(),
        point.seeks,
        point.returned,
        point.submitted
    );

    let page = Page {
        ticket,
        served_position: Some(vec![0xFF, 0]),
        rows: vec![
            message("21", 21.0),
            message("24", 24.0),
            message("fresh", 24.5),
        ],
    };
    seq += 1;
    let start = Instant::now();
    engine.store().fault.set(fault);
    let counts = accepted(
        engine
            .source_grant(1)
            .apply(&batch(seq, [delta(DeltaEdit::Replace(page))])),
    );
    let work = engine.store().inner().take();
    // Five old active rows, three supplied rows, one span, four durable interior cuts.
    let (d, s, b) = (8, 1, 4);
    check(work, d, s, b)?;
    assert_eq!(
        (counts.inserted, counts.identical, counts.removed),
        (2, 1, 4)
    );
    assert_eq!(
        work.order_reads, 5,
        "replacement visited a detached or out-of-span order"
    );
    #[cfg(debug_assertions)]
    {
        let (tickets, stamps) = engine.page_visits();
        assert!(tickets <= peer_count + 1 && stamps <= d);
        println!("{n} rows, {peer_count} peers, page visits {tickets} tickets and {stamps} remove stamps");
    }
    println!("{n} rows, {peer_count} peers, page {:?}: {}/{}/{} seeks/returned/submitted, bounds {}/{}/{}",
        start.elapsed(), work.seeks, work.returned, work.submitted,
        4 + 6 * d + 6 * s + 3 * b, 4 + 8 * d + 8 * s + 4 * b, 2 + 3 * d + 5 * s + 2 * b);
    for id in ["22", "23", "25", "26", "27"] {
        assert_eq!(engine.lookup(MESSAGES, &key(id)).unwrap(), None);
    }
    assert_eq!(
        engine.lookup(MESSAGES, &key("24")).unwrap(),
        Some(message("24", 24.0))
    );
    assert_eq!(
        engine.lookup(MESSAGES, &key("outside")).unwrap(),
        Some(message("outside", f64::from(n) + 1.0))
    );
    Ok(())
}

#[test]
fn bounded_page_work() {
    for n in [1_000, 8_000] {
        for peers in [0, 24] {
            control(n, peers, Fault::None).unwrap();
        }
    }
}

#[test]
#[ignore = "hourly replacement workloads"]
fn large_page_work() {
    for n in [64_000, 512_000] {
        control(n, 24, Fault::None).unwrap();
    }
}

#[test]
fn seeded_replacement_scans_the_retained_prefix() {
    for n in [1_000, 8_000] {
        let refusal = control(n, 24, Fault::ScanPagePrefix).unwrap_err();
        assert_eq!(refusal, "replacement returned entries beyond 4+8d+8s+4b");
        println!("{refusal}");
    }
}

fn retained(n: u32) -> Engine<'static, Counted<impl exact_store_api::Store>> {
    let map = Directories::default();
    let store = map.open(Path::new("probe work"), 1).unwrap();
    let mut engine = Engine::new(&SCHEMA, Counted::new(store)).unwrap();
    for (chunk, base) in (0..n).step_by(1_000).enumerate() {
        let input = batch(
            chunk as u64 + 1,
            (base..(base + 1_000).min(n)).map(|i| put(&i.to_string(), f64::from(i))),
        );
        accepted(engine.source_grant(1).apply(&input));
    }
    engine
}

fn probe_counts(work: Work) -> Result<(), &'static str> {
    // At most limit/8 work items. Each item uses at most four seeks or returned entries.
    if work.seeks > 4 + 4 * (4096 / 8)
        || work.returned > 4 + 4 * (4096 / 8)
        || work.order_reads > 1 + 4096 / 8
    {
        return Err("light probe exceeded its seek or visit budget");
    }
    if work.commits != 0 || work.maintenance != 0 {
        return Err("light probe wrote or maintained the store");
    }
    Ok(())
}

fn probe_work(n: u32, full: bool) -> Result<[(usize, usize); 3], &'static str> {
    let mut engine = retained(n);
    let head = engine.resume(CHAT).unwrap().head;
    let ticket = engine.source_grant(1).begin_page(MESSAGES, all()).unwrap();
    let cases = [
        (
            "page",
            batch(
                head + 1,
                [delta(DeltaEdit::Replace(Page {
                    ticket,
                    served_position: None,
                    rows: vec![],
                }))],
            ),
        ),
        (
            "puts",
            batch(
                head + 1,
                (0..100_000).map(|i| put(&format!("new{i:06}"), f64::from(i))),
            ),
        ),
        (
            "marks",
            batch(
                head + 1,
                (0..1_000).map(|i| {
                    mark(
                        cut("lo", -2.0 - f64::from(i)),
                        cut("hi", -1.5 - f64::from(i)),
                        Coverage::Loaded,
                    )
                }),
            ),
        ),
    ];
    let mut counts = [(0, 0); 3];
    for (i, (name, input)) in cases.into_iter().enumerate() {
        engine.store().take();
        let start = Instant::now();
        let result = engine
            .source_grant(1)
            .fits_packet(&input, if full { usize::MAX } else { 4096 });
        let work = engine.store().take();
        println!(
            "{n} retained, {name}: {}/{} seeks/returned, {:?}",
            work.seeks,
            work.returned,
            start.elapsed()
        );
        probe_counts(work)?;
        counts[i] = (work.seeks, work.returned);
        assert_eq!(result, Ok(false));
        assert_eq!(engine.resume(CHAT).unwrap().head, head);
    }
    Ok(counts)
}

#[test]
fn light_pricing_stops_at_its_budget() {
    assert_eq!(
        probe_work(1_000, false).unwrap(),
        probe_work(8_000, false).unwrap()
    );
}

#[test]
fn seeded_light_pricing_prepares_the_whole_page() {
    for n in [1_000, 8_000] {
        assert_eq!(
            probe_work(n, true),
            Err("light probe exceeded its seek or visit budget")
        );
    }
}

#[test]
#[ignore = "hourly light pricing over a 512,000-row span"]
fn large_light_pricing() {
    assert_eq!(
        probe_work(8_000, false).unwrap(),
        probe_work(512_000, false).unwrap()
    );
}

#[test]
fn live_ticket_limit() {
    for n in [1_000, 8_000] {
        let mut engine = retained(n);
        let mut reference = crate::reference::Reference::new(&SCHEMA, 1);
        let tickets: Vec<_> = (0..64)
            .map(|_| engine.source_grant(1).begin_page(MESSAGES, all()).unwrap())
            .collect();
        for _ in 0..64 {
            reference.begin(MESSAGES, all()).unwrap();
        }
        assert_eq!(
            engine
                .source_grant(2)
                .begin_page(MESSAGES, all())
                .unwrap_err()
                .remedy(),
            "cancel or finish a page first"
        );
        assert_eq!(
            reference.begin(MESSAGES, all()).unwrap_err().remedy(),
            "cancel or finish a page first"
        );
        engine.source_grant(1).cancel_page(&tickets[0]).unwrap();
        let spare = engine.source_grant(2).begin_page(MESSAGES, all()).unwrap();
        engine.source_grant(2).cancel_page(&spare).unwrap();
    }
}

#[test]
fn marks_visit_each_live_ticket_once_per_batch() {
    for n in [1_000, 8_000] {
        let mut engine = retained(n);
        let tickets: Vec<_> = (0..64)
            .map(|_| engine.source_grant(1).begin_page(MESSAGES, all()).unwrap())
            .collect();
        let disjoint = Span {
            prefix: vec![Value::Text("other".into())],
            ..all()
        };
        let head = engine.resume(CHAT).unwrap().head;
        let start = Instant::now();
        accepted(engine.source_grant(1).apply(&batch(
            head + 1,
            (0..100).map(|_| {
                delta(DeltaEdit::Mark(Mark {
                    span: disjoint.clone(),
                    coverage: Coverage::Loaded,
                }))
            }),
        )));
        #[cfg(debug_assertions)]
        {
            let (visits, _) = engine.page_visits();
            println!(
                "{n} retained, 100 marks and 64 live tickets: {visits} visits, {:?}",
                start.elapsed()
            );
            assert_eq!(visits, 64);
        }
        #[cfg(not(debug_assertions))]
        let _ = start;

        engine.source_grant(1).cancel_page(&tickets[0]).unwrap();
    }
}
