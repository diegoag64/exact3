use exact_apple_session::{captured_session, Session};
use exact_engine_api::{Answered, Engine, Event, Metrics, Platform, Question, Reply, Verdict};
use exact_engine_interim::{Calling, CapturedInputs, Links, DEFAULT_VIEWPORT};
use exact_loader::Exchange;
use std::time::Instant;

mod history_allocations {
    // Use the loader oracle's allocator so both checks count the same record copies.
    include!("../../../loader/tests/refused_history.rs");

    pub(super) fn materialized<R>(retained: usize, during: impl FnOnce() -> R) -> (R, usize) {
        history_allocations::measure(retained, during)
    }

    pub(super) fn copying_control() -> Vec<usize> {
        refused_completion_history(|engine| engine.turns(0).len())
    }
}

struct Measure;

impl Platform for Measure {
    fn measure(&self, _: &str, _: f32, _: f32) -> Metrics {
        Metrics {
            width: 20.0,
            height: 12.0,
            baseline: 9.0,
        }
    }
}

const RETAINED: [usize; 3] = [8, 64, 512];

fn check_history(copies: &[usize]) {
    assert_eq!(copies, [0; 3], "a refusal needs only the turn count");
}

#[test]
#[should_panic(expected = "a refusal needs only the turn count")]
fn a_copying_callback_fails_the_apple_refusal_budget() {
    let copies = history_allocations::copying_control();
    assert_eq!(copies, RETAINED);
    check_history(&copies);
}

#[test]
#[ignore = "awaited: the counted loader must fit the device text and compact unwind ceilings"]
fn apple_loader_refusals_use_the_retained_turn_count() {
    let plan = contract::compile(
        r#"shape Item
  value: string
source read() as shape Item
  url "https://items.example/item"
component App
  resource item = read() as shape Item else empty()
  state counter = 0
  action increment
    counter = counter + 1
  view
    column
      text item.value
      button press=increment testId="turn"
        text `${counter}`
"#,
    )
    .unwrap()
    .encode();
    let viewport = DEFAULT_VIEWPORT;
    let mut plain_copies = Vec::new();
    let mut captured_copies = Vec::new();
    for retained in RETAINED {
        let mut plain = Session::boot::<true>(
            &plan,
            1,
            viewport.width,
            viewport.height,
            viewport.font,
            Box::new(Measure),
            Links::ALL,
        )
        .unwrap();
        let engine = Calling::<CapturedInputs<true, true>>::new(
            &plan,
            2,
            Box::new(Measure),
            viewport,
            Links::ALL,
        )
        .unwrap();
        let mut captured = captured_session::Session::prepared::<true>(engine).unwrap();
        plain_copies.push(refused_completion(
            "plain",
            plain.engine().unwrap(),
            retained,
        ));
        captured_copies.push(refused_completion(
            "captured",
            captured.engine().unwrap(),
            retained,
        ));
    }
    eprintln!("plain copies: {plain_copies:?}; captured copies: {captured_copies:?}");
    check_history(&plain_copies);
    check_history(&captured_copies);
}

fn refused_completion(
    constructor: &str,
    engine: &mut impl Engine<Capability = Exchange>,
    retained: usize,
) -> usize {
    let request = engine
        .take_work()
        .pop()
        .expect("opening issues the request");
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"value":"done"}"#.to_vec(),
    };
    assert_eq!(
        engine.deliver(&request.capability, reply.clone()),
        Verdict::Accepted
    );
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "turn".into(),
    }) else {
        panic!("the turn control is shown");
    };
    for _ in engine.turns(0).len()..retained {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    assert_eq!(engine.turns(0).len(), retained);

    let start = Instant::now();
    let (verdict, copies) =
        history_allocations::materialized(retained, || engine.deliver(&request.capability, reply));
    let elapsed = start.elapsed();
    assert_eq!(verdict, Verdict::Consumed);
    let turns = engine.turns(retained as u64);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].index, retained as u64);
    assert_eq!(turns[0].verdict, Verdict::Consumed);
    assert!(turns[0].writes.is_empty());
    assert!(engine.take_work().is_empty());
    eprintln!(
        "{constructor}: {retained} retained, {copies} copied in {} µs",
        elapsed.as_micros()
    );
    copies
}
