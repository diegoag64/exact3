//! Run with `cargo run --release -p exact-js-hermes --features seam-bench --example seam_bench`.

use exact_js_api::{CallSignature, JsEngine};
use exact_js_hermes::{BundleInput, HermesEngine};
use exact_js_value::Shape;
use exact_plan::Value;
use std::fmt::Write;
use std::time::{Duration, Instant};

fn feed(rows: usize) -> String {
    let mut body = String::with_capacity(rows * 520);
    body.push('[');
    let text = "a".repeat(432);
    for id in 0..rows {
        if id > 0 {
            body.push(',');
        }
        write!(body, r#"{{"id":{id},"body":"{text}","active":true,"count":3,"score":0.5,"seen":false,"title":"Row","weight":12}}"#).unwrap();
    }
    body.push(']');
    body
}

fn median(mut readings: [Duration; 21]) -> f64 {
    readings.sort_unstable();
    readings[10].as_secs_f64() * 1_000.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arm {
    Named,
    Positional,
}

fn main() {
    let mut engine = HermesEngine::new(Default::default()).unwrap();
    let mut baseline = HermesEngine::new(Default::default()).unwrap();
    baseline.use_named_wire_for_benchmark();
    let source = "function run(body) { return JSON.parse(body); }\nexport { run };";
    let range = source.len() - "export { run };".len()..source.len();
    let bindings = [("run".into(), "run".into())];
    let bundle = BundleInput::admit(source, range.clone(), &bindings).unwrap();
    let module = engine
        .compile_bundle("feed.js", &bundle, Some(range))
        .unwrap();
    let row = Shape::Record(
        [
            ("id", Shape::Number),
            ("body", Shape::String),
            ("active", Shape::Bool),
            ("count", Shape::Number),
            ("score", Shape::Number),
            ("seen", Shape::Bool),
            ("title", Shape::String),
            ("weight", Shape::Number),
        ]
        .into_iter()
        .map(|(name, shape)| (name.into(), shape))
        .collect(),
    );
    let signature = CallSignature {
        args: vec![Shape::String],
        result: Some(Shape::List(Box::new(row))),
    };
    // The old typed decoder rejects an extra field that the positional decoder ignores.
    let mut extra = feed(1);
    extra.insert_str(2, r#""extra":1,"#);
    let args = [Value::str(&extra)];
    let refusal = baseline
        .call_stateless(&module, "run", &args, Some(&signature))
        .unwrap_err();
    assert!(refusal
        .to_string()
        .contains("field `extra` is not in the shape"));
    engine
        .call_stateless(&module, "run", &args, Some(&signature))
        .unwrap();

    for rows in [2_000, 25_000] {
        let body = feed(rows);
        let body_bytes = body.len();
        let args = [Value::str(&body)];
        let mut named = [Duration::ZERO; 21];
        let mut positional = [Duration::ZERO; 21];
        for index in 0..named.len() {
            let mut measure = |arm: Arm, elapsed: &mut Duration| {
                let engine = match arm {
                    Arm::Named => &mut baseline,
                    Arm::Positional => &mut engine,
                };
                let start = Instant::now();
                let result = engine
                    .call_stateless(&module, "run", &args, Some(&signature))
                    .unwrap();
                *elapsed = start.elapsed();
                (arm, result.value_bytes)
            };
            let first = measure(Arm::Named, &mut named[index]);
            let second = measure(Arm::Positional, &mut positional[index]);
            assert_eq!([first.0, second.0], [Arm::Named, Arm::Positional]);
            assert_eq!(first.1, second.1);
        }
        let (a, b) = (median(named), median(positional));
        println!("{rows} rows ({body_bytes} bytes), named {a:.3} ms, positional {b:.3} ms, {ratio:.3}x, {saved:.1}% saved", ratio = b / a, saved = (1.0 - b / a) * 100.0);
    }
}
