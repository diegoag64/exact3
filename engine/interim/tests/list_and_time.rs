//! The two inputs a list and a timer need from a host (LLP 1172.005 E1, E6): a platform's
//! scroll report, which the list's window and edges read in the report's own turn, and a live
//! session clock, whose deadline a host arms one wake for. Run on `apps/apple-list`.
use exact_engine_api::*;
use exact_engine_interim::Interim;
use exact_scene::{Observation, Observed, Phase, Snapshot};
use std::{cell::Cell, path::Path, rc::Rc};

type Asked = Work<<Interim as Engine>::Capability>;
fn app() -> Interim {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-list/app.contract");
    Interim::new(&source, 7).unwrap()
}
fn body(name: &str) -> Vec<u8> {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-list/data");
    std::fs::read(data.join(name)).unwrap()
}
fn node(e: &mut Interim, id: &str) -> Option<Node> {
    match e.sync(Question::Find { test_id: id.into() }) {
        Ok(Answered::Node(n)) => n,
        other => panic!("{id}: {other:?}"),
    }
}
/// Present every published revision, as a host does between turns, into its snapshot.
fn present(e: &mut Interim, shown: &mut Option<Snapshot>) {
    while let Some(r) = e.take_revision().unwrap() {
        let h = r.header;
        shown
            .get_or_insert_with(Snapshot::default)
            .apply(&r)
            .unwrap();
        let ack = Acknowledgement::new(7, h.revision, h.generation);
        assert_eq!(e.acknowledge(ack), Verdict::Accepted);
    }
}
fn answer(e: &mut Interim, work: &Asked, name: &str) -> Verdict {
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: body(name),
    };
    e.deliver(&work.capability, reply)
}
/// The report a host posts for a scroll view's offset, aimed at the node as presented.
fn report(e: &mut Interim, shown: &Snapshot, node: Node, offset: f64) -> Verdict {
    let generation = shown.item(node).unwrap().node.generation;
    let value = offset.to_string().into_bytes();
    let record = Observation {
        session: 7,
        revision: shown.header.revision,
        generation: 1,
        node,
        node_generation: generation,
        interaction: 1,
        kind: Observed::Scroll as u32,
        phase: Phase::Changed as u32,
        value_offset: 0,
        value_count: value.len() as u32,
    };
    assert_eq!(e.post(Event::Observed { record, value }), Verdict::Queued);
    e.run()
}
/// The list's maximum offset as the engine lays it out, and its port.
fn extent(e: &mut Interim, list: Node, shown: &Snapshot) -> (f64, f64) {
    let scroll = Event::Scroll {
        node: list,
        motion: ScrollMotion::By(0.0),
        position: None,
    };
    assert_eq!(e.post(scroll), Verdict::Queued);
    assert_eq!(e.run(), Verdict::Accepted);
    let Some(Turn {
        cause: Cause::Event(Event::Scroll {
            position: Some(p), ..
        }),
        ..
    }) = e.turns(0).pop()
    else {
        panic!("a scroll turn states its position")
    };
    let port = shown.item(list).unwrap().node.height as f64;
    (p.maximum, port)
}

/// A host's reports over one drag from the top to the end, `step` px a frame. A page is asked
/// when its list's last row meets the port extended by `reach-margin`, as an intersection
/// observer on that row would say.
/// `margin-ignored` reports only at the end; `reachend-twice` reports a reset to the start
/// and the offset again after the report that asked.
pub fn pages_by_report(seed: Option<&str>) -> Result<Vec<(u32, f64)>, String> {
    let step = 22.0;
    let mut e = app();
    e.open("/").unwrap();
    let mut out: Vec<Asked> = e.take_work();
    if out.iter().map(|w| w.url.as_str()).collect::<Vec<_>>() != ["https://list.example/rows/1"] {
        return Err(format!(
            "open asked {:?}",
            out.iter().map(|w| &w.url).collect::<Vec<_>>()
        ));
    }
    assert_eq!(
        answer(&mut e, &out.remove(0), "page-1.json"),
        Verdict::Accepted
    );
    let list = node(&mut e, "rows").unwrap();
    let mut shown = None;
    present(&mut e, &mut shown);
    let mut asked = vec![];
    for page in 2..=5u32 {
        let (maximum, port) = extent(&mut e, list, shown.as_ref().unwrap());
        present(&mut e, &mut shown);
        let margin = port * 0.5;
        let mut this: Vec<(f64, Asked)> = vec![];
        let mut at = 0.0;
        while at <= maximum {
            if seed != Some("margin-ignored") || at + step > maximum {
                let to = if seed == Some("margin-ignored") {
                    maximum
                } else {
                    at
                };
                assert_eq!(
                    report(&mut e, shown.as_ref().unwrap(), list, to),
                    Verdict::Accepted
                );
                present(&mut e, &mut shown);
                let before = this.len();
                this.extend(e.take_work().into_iter().map(|w| (to, w)));
                if seed == Some("reachend-twice") && this.len() > before {
                    for again in [0.0, to] {
                        report(&mut e, shown.as_ref().unwrap(), list, again);
                        present(&mut e, &mut shown);
                        this.extend(e.take_work().into_iter().map(|w| (again, w)));
                    }
                }
            }
            at += step;
        }
        let urls: Vec<_> = this.iter().map(|(_, w)| w.url.clone()).collect();
        // One edge for each page asked: a report never makes the edge fire twice.
        let state = node(&mut e, "state").unwrap();
        let edges = match e.sync(Question::Text { node: state }) {
            Ok(Answered::Texts(t)) => t[0].rsplit('|').next().unwrap().parse::<u32>().unwrap(),
            other => panic!("{other:?}"),
        };
        if edges != page - 1 {
            return Err(format!("the edge fired {edges} times by page {page}"));
        }
        if page == 5 {
            return match urls.is_empty() {
                true => Ok(asked),
                false => Err(format!("the last page asked {urls:?}")),
            };
        }
        if urls != [format!("https://list.example/rows/{page}")] {
            return Err(format!("page {page}: asked {urls:?}"));
        }
        let (at, work) = this.remove(0);
        // The first report at which the last row (44 px) meets the port extended by the
        // margin asks; the frame before it did not.
        let reaches = |at: f64| maximum - 44.0 - at < margin;
        if !(reaches(at) && !reaches(at - step)) {
            return Err(format!(
                "page {page} asked at {at} of {maximum}, margin {margin}"
            ));
        }
        asked.push((page, at));
        let reply = answer(&mut e, &work, &format!("page-{page}.json"));
        assert_eq!(reply, Verdict::Accepted);
        present(&mut e, &mut shown);
    }
    unreachable!()
}

#[test]
fn a_scroll_report_asks_each_page_once_at_the_margin() {
    let asked = pages_by_report(None).unwrap();
    eprintln!("pages asked at (page, offset): {asked:?}");
    assert_eq!(asked.len(), 3);
}
#[test]
fn seeded_a_page_asked_twice_for_one_arrival_is_refused() {
    let refused = pages_by_report(Some("reachend-twice")).unwrap_err();
    eprintln!("refused: {refused}");
    assert!(
        refused.contains("the edge fired 2 times by page 2"),
        "{refused}"
    );
}
#[test]
fn seeded_a_report_that_ignores_the_margin_is_refused() {
    let refused = pages_by_report(Some("margin-ignored")).unwrap_err();
    eprintln!("refused: {refused}");
    assert!(refused.contains("asked at"), "{refused}");
}

/// The debounce on a live clock: typing `a`, then `ab` 100 ms later, is due 300 ms after the
/// second; a wake before it asks nothing, a wake at it asks once, for `ab`. `seed`:
/// `settles` wakes with a settle to the deadline instead of the clock's reading.
fn debounce(
    now: Rc<dyn Fn() -> f64>,
    wait: &dyn Fn(f64),
    seed: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut e = app();
    e.open("/").unwrap();
    let first = e.take_work();
    assert_eq!(answer(&mut e, &first[0], "page-1.json"), Verdict::Accepted);
    let clock = now.clone();
    assert_eq!(e.live_clock(Box::new(move || clock())), Verdict::Accepted);
    let field = node(&mut e, "search").unwrap();
    let typed = |e: &mut Interim, text: &str| {
        assert_eq!(
            e.post(Event::Text {
                node: field,
                text: text.into()
            }),
            Verdict::Queued
        );
        assert_eq!(e.run(), Verdict::Accepted);
    };
    if e.deadline().is_some() {
        return Err("a deadline before anything was typed".into());
    }
    let start = now();
    typed(&mut e, "a");
    wait(start + 100.0);
    typed(&mut e, "ab");
    let due = e.deadline().ok_or("typing armed no deadline")?;
    if (due.at_ms - (start + 400.0)).abs() > 20.0 {
        return Err(format!(
            "due at {} for a second keystroke at {}",
            due.at_ms,
            start + 100.0
        ));
    }
    let wake = |e: &mut Interim| {
        let d = e.deadline();
        let by = match (seed, d) {
            (Some("settles"), _) => None,
            (_, Some(d)) => Some((now() - d.now_ms).max(0.0)),
            (_, None) => Some(0.0),
        };
        assert_eq!(e.post(Event::Clock { by_ms: by }), Verdict::Queued);
        let verdict = e.run();
        (
            verdict,
            e.take_work().into_iter().map(|w| w.url).collect::<Vec<_>>(),
        )
    };
    // A wake that comes early, as a stale one would, moves the clock and asks nothing.
    wait(due.at_ms - 50.0);
    let (verdict, early) = wake(&mut e);
    if !early.is_empty() {
        return Err(format!("an early wake asked {early:?}"));
    }
    if verdict != Verdict::Accepted {
        return Err(format!("the early wake was {verdict:?}"));
    }
    let due = e.deadline().ok_or("the early wake dropped the deadline")?;
    wait(due.at_ms);
    let (verdict, asked) = wake(&mut e);
    if verdict != Verdict::Accepted || asked != ["https://list.example/search/ab"] {
        return Err(format!(
            "the wake at the deadline was {verdict:?}, asked {asked:?}"
        ));
    }
    if let Some(d) = e.deadline() {
        return Err(format!(
            "a deadline at {} after the search was asked",
            d.at_ms
        ));
    }
    Ok(asked)
}
fn fake() -> (Rc<dyn Fn() -> f64>, impl Fn(f64)) {
    let at = Rc::new(Cell::new(5_000.0));
    let read = at.clone();
    (Rc::new(move || read.get()), move |to: f64| {
        at.set(at.get().max(to))
    })
}

#[test]
fn a_live_clock_debounce_asks_once_after_the_last_keystroke() {
    let (now, wait) = fake();
    assert_eq!(debounce(now, &wait, None).unwrap().len(), 1);
}
/// The same check on the machine's clock, sleeping to each deadline.
#[test]
fn a_live_clock_debounce_on_the_machines_clock() {
    let started = std::time::Instant::now();
    let now: Rc<dyn Fn() -> f64> = Rc::new(move || started.elapsed().as_secs_f64() * 1000.0);
    let clock = now.clone();
    let wait = move |to: f64| {
        let left = to - clock();
        if left > 0.0 {
            std::thread::sleep(std::time::Duration::from_secs_f64(left / 1000.0));
        }
    };
    assert_eq!(debounce(now, &wait, None).unwrap().len(), 1);
}
#[test]
fn seeded_a_wake_that_settles_past_the_clock_is_refused() {
    let (now, wait) = fake();
    let refused = debounce(now, &wait, Some("settles")).unwrap_err();
    eprintln!("refused: {refused}");
    assert!(refused.contains("early wake was AppRefused"), "{refused}");
}

/// Closing the search ends the debounce's wait: no deadline is left for a host to arm.
#[test]
fn closing_the_search_leaves_no_deadline() {
    let (now, _) = fake();
    let mut e = app();
    e.open("/").unwrap();
    let clock = now.clone();
    assert_eq!(e.live_clock(Box::new(move || clock())), Verdict::Accepted);
    let field = node(&mut e, "search").unwrap();
    assert_eq!(
        e.post(Event::Text {
            node: field,
            text: "a".into()
        }),
        Verdict::Queued
    );
    assert_eq!(e.run(), Verdict::Accepted);
    assert!(e.deadline().is_some());
    let close = node(&mut e, "close-search").unwrap();
    assert_eq!(e.post(Event::Press { node: close }), Verdict::Queued);
    assert_eq!(e.run(), Verdict::Accepted);
    assert_eq!(e.deadline(), None);
    assert_eq!(node(&mut e, "search"), None);
}

/// Without a live clock the session clock is a seek clock: time passing asks nothing, and
/// only a `Clock` input moves it (the development host's clock).
#[test]
fn a_seek_clock_ignores_the_machines_clock() {
    let mut e = app();
    e.open("/").unwrap();
    let field = node(&mut e, "search").unwrap();
    assert_eq!(
        e.post(Event::Text {
            node: field,
            text: "a".into()
        }),
        Verdict::Queued
    );
    assert_eq!(e.run(), Verdict::Accepted);
    std::thread::sleep(std::time::Duration::from_millis(320));
    assert_eq!(e.post(Event::Clock { by_ms: Some(299.0) }), Verdict::Queued);
    assert_eq!(e.run(), Verdict::Accepted);
    let urls = |e: &mut Interim| e.take_work().into_iter().map(|w| w.url).collect::<Vec<_>>();
    assert_eq!(urls(&mut e), ["https://list.example/rows/1"]);
    assert_eq!(e.post(Event::Clock { by_ms: Some(1.0) }), Verdict::Queued);
    assert_eq!(e.run(), Verdict::Accepted);
    assert_eq!(urls(&mut e), ["https://list.example/search/a"]);
}
