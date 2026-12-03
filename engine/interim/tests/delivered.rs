use exact_engine_api::{Answered, Engine, Event, Metrics, Platform, Question, Verdict};
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use std::path::Path;

struct Wide;
impl Platform for Wide {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let natural = text.chars().count() as f32 * size * 0.91;
        let lines = if width > 0. {
            (natural / width).ceil().max(1.)
        } else {
            text.chars().count().max(1) as f32
        };
        Metrics {
            width: natural.min(width),
            height: size * 1.7 * lines,
            baseline: size * 1.3,
        }
    }
}

#[test]
fn delivered_counter_presents_three_expected_steps() {
    check_delivered("web-fixture/counter", 3);
}

#[test]
fn delivered_notes_presents_forty_two_expected_steps() {
    check_delivered("notes", 42);
}

fn check_delivered(app: &str, steps: usize) {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps")
        .join(app);
    let plan = contract::compile_path(&directory.join("app.contract"))
        .unwrap()
        .encode();
    let mut engine =
        Interim::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    let report = exact_engine_slice::run_delivered(&mut engine, &directory).unwrap();
    assert_eq!(report.0.len(), steps, "{app}");
    let failures = report.failures();
    assert!(failures.is_empty(), "{app}: {}", failures.join("\n"));
}

fn gate_requests(engine: &mut Interim, presses: usize) -> Vec<Vec<bool>> {
    let forced = |engine: &mut Interim| {
        engine
            .take_work()
            .into_iter()
            .map(|work| {
                assert_eq!(work.url, "https://gate.example/read");
                work.forced
            })
            .collect()
    };
    engine.open("/").unwrap();
    let mut turns = vec![forced(engine)];
    for _ in 0..presses {
        let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
            test_id: "turn".into(),
        }) else {
            panic!("the button is mounted");
        };
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        turns.push(forced(engine));
    }
    turns
}

#[test]
fn a_gate_first_read_open_asks_unforced_and_a_wake_asks_forced() {
    for (gate, on, presses, expected) in [
        ("true", true, 0, vec![vec![false]]),
        ("on", true, 2, vec![vec![false], vec![], vec![true]]),
        ("on", false, 3, vec![vec![], vec![true], vec![], vec![true]]),
    ] {
        let source = format!(
            r#"shape Answer
  count: number

source read() as shape Answer
  url "https://gate.example/read"

component App
  state on = {on}
  resource r = read() when {gate} as shape Answer else empty()
  action turn
    on = not on
  view
    column
      text `${{r.count}}`
      button "Turn" press=turn testId="turn"
"#
        );
        let plan = contract::compile(&source).unwrap().encode();
        let mut engine =
            Interim::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::ALL).unwrap();
        assert_eq!(
            gate_requests(&mut engine, presses),
            expected,
            "`when {gate}` from {on}"
        );
    }
}
