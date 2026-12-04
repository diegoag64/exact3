//! No authority follows a row pair (LLP 1078): with pairing on, input a host
//! captured on a row before the list retired it is refused after the move by
//! today's checks, exactly as with pairing off, while the row that took the
//! retired row's views answers fresh input for its own item.
use super::*;
use exact_scene::Snapshot;

struct Measure;
impl Platform for Measure {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

const ROW: f64 = 32.;

const SOURCE: &str = "component App
  state saved = -1
  action save(n)
    saved = n
  view
    column
      text `Saved ${saved}` testId=\"saved\"
      list virtualized=true height=160 width=320 estimated-item-height=32 testId=\"list\"
        for row in range(400) key=row
          button height=32 press=save(row) appearance=\"none\" testId=`row-${row}`
            text `Row ${row}`
            scroll height=16 width=100 testId=`scroll-${row}`
              text \"wide\"
";

/// Rows retire by moving the window; which switch is on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rows {
    Destroyed,
    Paired,
    Rebound,
}

struct Host {
    engine: Interim,
    shown: Snapshot,
    list: u32,
    paired: Vec<(u32, u32)>,
}

impl Host {
    fn new(rows: Rows) -> Self {
        let plan = contract::compile(SOURCE).unwrap().encode();
        // The publisher alone turns pairing on; rebinding, where a host sets it, wins.
        let publish = match rows {
            Rows::Destroyed => RECEIPTS,
            Rows::Paired | Rows::Rebound => crate::ROW_PAIRS,
        };
        let mut engine = Interim::from_plan(
            &plan,
            7,
            Box::new(Measure),
            DEFAULT_VIEWPORT,
            Linked(Links::ALL, publish),
        )
        .unwrap();
        engine.open("/").unwrap();
        let runner = engine.runner.as_mut().unwrap();
        runner.set_row_reuse(rows == Rows::Rebound);
        let mut host = Host {
            engine,
            shown: Snapshot::default(),
            list: 0,
            paired: Vec::new(),
        };
        host.present();
        host.list = host.find("list").unwrap();
        host
    }

    fn present(&mut self) {
        while let Some(r) = self.engine.take_revision().unwrap() {
            self.shown.apply(&r).unwrap();
            self.paired
                .extend(r.replaces.iter().map(|p| (p.from, p.node)));
            let h = r.header;
            let ack = Acknowledgement::new(h.session, h.revision, h.generation);
            assert_eq!(self.engine.acknowledge(ack), Verdict::Accepted);
        }
    }

    fn find(&mut self, test_id: &str) -> Option<u32> {
        match self.engine.sync(Question::Find {
            test_id: test_id.into(),
        }) {
            Ok(Answered::Node(node)) => node,
            other => panic!("{test_id}: {other:?}"),
        }
    }

    fn shown_press(&self, node: u32) -> Event {
        Event::Shown {
            revision: self.shown.header.revision,
            generation: self.shown.item(node).expect("a shown node").node.generation,
            input: Box::new(Event::Press { node }),
        }
    }

    fn deliver(&mut self, event: Event) -> (Verdict, String) {
        let verdict = match self.engine.post(event) {
            Verdict::Queued => self.engine.run(),
            other => other,
        };
        self.present();
        (
            verdict,
            self.engine.state(&["saved".into()]).unwrap().remove(0),
        )
    }

    fn scroll(&mut self, offset: f64) {
        let scroll = Event::Scroll {
            node: self.list,
            motion: ScrollMotion::Offset(offset),
            position: None,
        };
        assert_eq!(self.engine.post(scroll), Verdict::Queued);
        assert_eq!(self.engine.run(), Verdict::Accepted);
        self.present();
    }
}

/// One route's outcome: the stale input's verdict and the state after it,
/// and the same input, fresh, on the row now in the retired row's place.
#[derive(Debug, PartialEq)]
struct Outcome {
    route: &'static str,
    stale: (Verdict, String),
    fresh: (Verdict, String),
}

/// The input `route` delivers to row `row` as the host shows it now.
fn input(host: &mut Host, route: &str, row: usize) -> Event {
    let button = host.find(&format!("row-{row}")).unwrap();
    let scroller = host.find(&format!("scroll-{row}")).unwrap();
    match route {
        "shown press" => host.shown_press(button),
        "bare press" => Event::Press { node: button },
        #[cfg(exact_native)]
        "native activate" => Event::Native {
            target: exact_scene::Target::new(
                host.shown.header.revision,
                button,
                host.shown.item(button).unwrap().node.generation,
            ),
            kind: exact_scene::NativeEvent::Activate,
            request: 1,
            value: String::new(),
        },
        "scroll observation" => Event::Observed {
            record: exact_scene::Observation {
                session: 7,
                revision: host.shown.header.revision,
                generation: host.shown.header.generation,
                node: scroller,
                node_generation: host.shown.item(scroller).unwrap().node.generation,
                interaction: 1,
                kind: exact_scene::Observed::Scroll as u32,
                phase: exact_scene::Phase::Changed as u32,
                value_offset: 0,
                value_count: 2,
            },
            value: b"10".to_vec(),
        },
        _ => Event::Scroll {
            node: scroller,
            motion: ScrollMotion::Offset(10.),
            position: None,
        },
    }
}

/// Capture on the top visible row, move one row at a time until that row
/// retires (and, with pairing on, is paired), and deliver what was captured.
fn routes(rows: Rows) -> Vec<Outcome> {
    let mut out = Vec::new();
    let mut all = vec![
        "shown press",
        "bare press",
        "nested scroll report",
        "scroll observation",
    ];
    if cfg!(exact_native) {
        all.push("native activate");
    }
    for route in all {
        let mut host = Host::new(rows);
        for step in 1..=6 {
            host.scroll(f64::from(step) * ROW);
        }
        let captured = 6;
        let button = host.find(&format!("row-{captured}")).unwrap();
        let wrapper = host.shown.parent(button).expect("a row wrapper");
        let stale = input(&mut host, route, captured);
        let mut offset = 6;
        while host.find(&format!("row-{captured}")).is_some() {
            offset += 1;
            assert!(offset < 64, "row {captured} retires");
            host.scroll(f64::from(offset) * ROW);
        }
        if rows == Rows::Paired {
            assert!(
                host.paired.iter().any(|p| p.0 == wrapper),
                "row {captured}'s wrapper {wrapper} was paired: {:?}",
                host.paired
            );
        } else {
            assert_eq!(host.paired, [], "{rows:?} publishes no pair");
        }
        let stale = host.deliver(stale);
        let now = (offset as usize) + 1;
        let fresh = input(&mut host, route, now);
        let fresh = host.deliver(fresh);
        out.push(Outcome {
            route,
            stale,
            fresh,
        });
    }
    out
}

#[test]
fn no_route_acts_on_a_paired_row_with_what_was_captured_before() {
    let off = routes(Rows::Destroyed);
    let on = routes(Rows::Paired);
    for o in &on {
        println!("{o:?}");
    }
    assert_eq!(on, off, "pairing changes what a route does");
    for o in &on {
        assert_ne!(
            o.stale.0,
            Verdict::Accepted,
            "{}: stale input acted",
            o.route
        );
        assert_eq!(o.stale.1, "-1", "{}: stale input wrote", o.route);
        assert_eq!(o.fresh.0, Verdict::Accepted, "{}: fresh input", o.route);
    }
}

/// Seed: a row whose retiring nodes carry over to the new item (today's
/// rebind keeps their keys) lets the press captured before act after.
#[test]
#[should_panic(expected = "shown press: stale input acted")]
fn seeded_a_rebind_carries_the_captured_press_to_the_new_item() {
    let on = routes(Rows::Rebound);
    for o in &on {
        println!("{o:?}");
        assert_ne!(
            o.stale.0,
            Verdict::Accepted,
            "{}: stale input acted",
            o.route
        );
    }
}

const PLAIN: &str = "component App
  view
    list virtualized=true height=320 width=320 estimated-item-height=40 testId=\"list\"
      for i in range(400) key=i
        column height=40
          text `row ${i}`
          text \"fixed\"
";

/// Each revision a session on the plain list publishes, made with `links` and nothing else
/// (rebinding on, if `rebind`), scrolled a row at a time and then by windows.
fn plain_session(links: SelectedLinks, rebind: bool) -> Vec<exact_scene::Revision> {
    let plan = contract::compile(PLAIN).unwrap().encode();
    let measure = Box::new(Measure);
    let mut engine =
        Interim::from_plan_selected::<true>(&plan, 7, measure, DEFAULT_VIEWPORT, links).unwrap();
    engine.open("/").unwrap();
    engine.runner.as_mut().unwrap().set_row_reuse(rebind);
    let mut out = Vec::new();
    let present = |engine: &mut Interim, out: &mut Vec<exact_scene::Revision>| {
        while let Some(r) = engine.take_revision().unwrap() {
            let h = r.header;
            let ack = Acknowledgement::new(h.session, h.revision, h.generation);
            assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
            out.push(r);
        }
    };
    present(&mut engine, &mut out);
    let Ok(Answered::Node(Some(list))) = engine.sync(Question::Find {
        test_id: "list".into(),
    }) else {
        panic!("the list");
    };
    let offsets = (1..=24).map(|k| f64::from(k) * 40.);
    for offset in offsets.chain([2000., 2040., 400., 0.]) {
        let motion = ScrollMotion::Offset(offset);
        let scroll = Event::Scroll {
            node: list,
            motion,
            position: None,
        };
        assert_eq!(engine.post(scroll), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        present(&mut engine, &mut out);
    }
    out
}

/// Each revision's JSON, folded (FNV-1a): a revision without pairs writes none.
fn digest(revisions: &[exact_scene::Revision]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for r in revisions {
        for b in serde_json::to_vec(r).unwrap() {
            hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

fn pairs(revisions: &[exact_scene::Revision]) -> usize {
    revisions.iter().map(|r| r.replaces.len()).sum()
}

/// What `main` publishes for the plain session, before pairs existed.
const MAIN_PLAIN: u64 = 0x37b5_26de_8eae_4b30;

/// A host turns pairing on by installing the publisher of row pairs, and by nothing else, by
/// links alone or through a registry with the ordinary lists entry; with the publisher of
/// receipts it publishes what `main` does.
fn the_publisher_switches(rebind: bool) {
    let paired = plain_session(Linked(Links::ALL, crate::ROW_PAIRS).into(), rebind);
    println!("ROW_PAIRS pairs {}", pairs(&paired));
    assert!(pairs(&paired) >= 67, "ROW_PAIRS: {} pairs", pairs(&paired));
    let registry = SelectedLinks::from_registry(
        Linked(Links::ALL, crate::ROW_PAIRS),
        None,
        None,
        Some(SelectedLinks::LIST_FEEDBACK),
    );
    assert_eq!(pairs(&plain_session(registry, rebind)), pairs(&paired));
    let receipts = plain_session(Linked(Links::ALL, RECEIPTS).into(), rebind);
    println!("RECEIPTS digest {:016x}", digest(&receipts));
    assert_eq!(pairs(&receipts), 0, "RECEIPTS publishes no pair");
    assert_eq!(
        digest(&receipts),
        MAIN_PLAIN,
        "RECEIPTS publishes main's revisions"
    );
}

#[test]
fn the_row_pairs_publisher_turns_pairing_on() {
    the_publisher_switches(false);
}

/// Seed: a session made with the publisher of row pairs whose host turns rebinding on, which
/// wins: it publishes no pair.
#[test]
#[should_panic(expected = "ROW_PAIRS: 0 pairs")]
fn seeded_rebinding_over_the_row_pairs_publisher() {
    the_publisher_switches(true);
}
