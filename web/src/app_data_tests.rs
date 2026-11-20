use super::*;
use exact_runner::Runner;
use std::{cell::Cell, rc::Rc, time::Instant};

const SCRIPT: &[u8] = include_bytes!("../../apps/web-fixture/data/app.ts");

#[derive(Clone, Default)]
pub(super) struct Work {
    counts: Rc<Cell<(usize, usize)>>,
    repeat: bool,
}

impl Work {
    pub(super) fn visit(&self) {
        let (asks, visits) = self.counts.get();
        self.counts.set((asks, visits + 1));
    }
}

impl Count {
    pub(super) fn observe_query(&self, text: &str) {
        let (asks, visits) = self.work.counts.get();
        self.work.counts.set((asks + 1, visits));
        if self.work.repeat {
            std::hint::black_box(self.run(text));
        }
    }
}

fn open(plan: exact_plan::Plan, data: Count, url: &str) -> Runner<Count> {
    Runner::boot(
        plan,
        data,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        url,
    )
    .unwrap()
}

fn plan_with_launch_argument(input: &str) -> exact_plan::Plan {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        include_str!("../../apps/web-fixture/data/app.json"),
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        format!(
            r#"routes nav
  home "/" render=build
  answerPage "/answer" render=build

component App
  derive raw = searchParam(top(nav), "q")
  derive text = raw == "" ? "{input}" : raw
  resource answer = countLetters(text) as shape number
  view
    text `${{answer}}`
"#
        ),
    )
    .unwrap();
    contract::compile_path(&app.join("app.contract")).unwrap()
}

#[test]
fn app_data_bake_and_launch_work() {
    for size in [8, 64, 512] {
        let input = "aaaaaabc".repeat(size / 8);
        let plan = plan_with_launch_argument(&input);
        let module = Count::read("countLetters", SCRIPT).unwrap();
        let work = &module.work.counts;
        let start = Instant::now();
        let baked = contract::bake(plan.clone(), module.clone()).unwrap();
        let bake_us = start.elapsed().as_micros();
        assert_eq!(work.replace((0, 0)), (1, size));

        let start = Instant::now();
        let same = open(baked.clone(), module.clone(), "/answer");
        let equal_us = start.elapsed().as_micros();
        assert_eq!(
            same.resource("answer"),
            Some(&Value::Number((size * 3 / 4) as f64))
        );
        assert_eq!(work.get(), (0, 0));

        let start = Instant::now();
        let new = open(
            baked,
            module.clone(),
            &format!("/answer?q={}", "ab".repeat(size / 2)),
        );
        let changed_us = start.elapsed().as_micros();
        assert_eq!(
            new.resource("answer"),
            Some(&Value::Number((size / 2) as f64))
        );
        assert_eq!(work.replace((0, 0)), (1, size));

        let mut seed = module.clone();
        seed.work.repeat = true;
        contract::bake(plan, seed).unwrap();
        let counts = work.get();
        assert_eq!(counts, (1, size * 2));
        assert_ne!(counts, (1, size), "second traversal met the work law");
        println!(
            "APP_DATA_WORK units={size} bake=1/{size}/{bake_us}us equal=0/0/{equal_us}us changed=1/{size}/{changed_us}us seed=1/{}",
            counts.1
        );
    }
}

#[test]
fn seeded_app_data_utf16_visits_and_argument_refusal() {
    let mut module = Count::read("countLetters", SCRIPT).unwrap();
    assert_eq!(
        module
            .query("countLetters", &[Value::str("aé🙂a")])
            .unwrap(),
        Value::Number(2.0)
    );
    assert_eq!(module.work.counts.replace((0, 0)), (1, 5));
    for (name, value) in [
        ("anotherSource", Value::Unit),
        ("countLetters", Value::Bool(false)),
    ] {
        assert!(module.query(name, &[value]).is_err());
        assert_eq!(module.work.counts.get(), (0, 0));
    }
}

#[path = "app_data_publication_tests.rs"]
mod publication;

#[test]
fn rust_bake_preserves_nested_record_answers_when_folding_resources() {
    let source = r#"shape Departure
  at: number
  train: string
shape Station
  north: Departure[]
  south: Departure[]
  platform: option<number>

component App
  resource stations = timetable() as shape Station[]
  derive firstStation = first(stations)
  derive north = match firstStation { case some(s) => s.north, case none => [] }
  view
    column
      for d in north key=d.train
        text d.train testId="train"
"#;
    let compiled = contract::compile(source).unwrap();
    let entry = rust_plan::Entry::new(&compiled).unwrap();
    let names = |fields: &[&str]| Value::list(fields.iter().copied().map(Value::str).collect());
    let departure = names(&["at", "train"]);
    let orders = Value::list(vec![
        names(&["north", "south", "platform"]),
        departure.clone(),
        departure,
    ]);
    let reply = |fields| {
        Value::record(vec![
            orders.clone(),
            Value::list(vec![Value::record(vec![
                Value::list(vec![Value::record(fields)]),
                Value::list(vec![]),
                Value::some(Value::Number(3.0)),
            ])]),
        ])
    };
    let mut fields = vec![Value::Number(1000.0), Value::str("Limited 202")];
    let answer = reply(fields.clone());
    fields.swap(0, 1);
    let wrong = reply(fields);
    let error = entry.evaluate(|_| Ok(wrong.clone())).unwrap_err();
    assert_eq!(error.id, "web.rust-bake-type");
    assert_eq!(error.source.as_deref(), Some("timetable"));

    let baked = entry.evaluate(|_| Ok(answer.clone())).unwrap();
    let folded = entry.fold(baked).unwrap();
    assert!(folded.resources.is_empty());
    let runner = Runner::boot(
        folded,
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let node = runner.kernel().find_by_test_id("train")[0];
    assert_eq!(
        runner
            .kernel()
            .node_by_key(node)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text),
        Some("Limited 202")
    );
}
