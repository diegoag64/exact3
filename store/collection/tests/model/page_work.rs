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
        assert_eq!(accepted(engine.apply(&input)).inserted, end - base);
    }
    seq += 1;
    accepted(engine.apply(&batch(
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
    accepted(engine.apply(&batch(seq, [put("outside", f64::from(n) + 1.0)])));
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
