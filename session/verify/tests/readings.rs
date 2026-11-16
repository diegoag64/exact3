//! What the walk costs on each app, printed, not checked: `cargo test -p
//! exact-session-verify --release --test readings -- --ignored --nocapture`. A fork is a
//! replay: an engine built from the app compiled once, and its inputs replayed from launch.
use exact_engine_api::{Engine, Event};
use exact_engine_interim::{Compiled, Interim};
use exact_session_verify::api::{Evidence, Fact, Outcome};
use exact_session_verify::{verify, Answers, Options};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn tree() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

#[test]
#[ignore = "a reading"]
fn readings() {
    for name in ["hello", "notes", "web-fixture/routes", "caltrain"] {
        let app = tree().join("apps").join(name);
        let answers: Option<Box<dyn Answers>> = (name == "caltrain").then(|| {
            let mut adapter = exact_engine_carrier::Adapter(caltrain_data::Caltrain);
            Box::new(move |s: &str, a: &[u8]| adapter.answer(s, a)) as Box<dyn Answers>
        });
        let r = verify(&app, &Options::default(), exact_session::built_carrier(), answers);
        let r = r.unwrap();
        let (Outcome::Held { evidence } | Outcome::False { evidence, .. }) =
            r.claim(Fact::Reachability).outcome()
        else {
            panic!("reachability is decided")
        };
        let (Evidence::Tested(w) | Evidence::Exhaustive(w)) = evidence else { panic!() };
        let forks = w.events + w.roots.len() as u64;
        // One fork's parts: the engine built from the app compiled once, its open, and one
        // input; and the compile the walk does once.
        let t = Instant::now();
        let compiled = Compiled::new(&app.join("app.contract")).unwrap();
        let compile = t.elapsed().as_secs_f64() * 1e3;
        let (mut built, mut opened, mut pressed, mut each) = (vec![], vec![], vec![], vec![]);
        for _ in 0..9 {
            // As a fork was built before the walk compiled once: the app compiled each time.
            let t = Instant::now();
            drop(Interim::<exact_engine_interim::Declared>::new(&app.join("app.contract"), 1));
            each.push(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            let mut e = match name {
                "caltrain" => None,
                _ => Some(Interim::compiled(&compiled, 1).unwrap()),
            };
            built.push(t.elapsed().as_secs_f64() * 1e3);
            let Some(e) = e.as_mut() else { continue };
            let t = Instant::now();
            e.open("/").unwrap();
            opened.push(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            e.post(Event::Back);
            e.run();
            pressed.push(t.elapsed().as_secs_f64() * 1e3);
        }
        let parts = match name {
            "caltrain" => "built with its calls answered in the walk".to_string(),
            _ => format!(
                "compiled once {compile:.2} ms; engine built {:.2} ms (compiling each time {:.2} ms), open {:.2} ms, one input {:.2} ms",
                median(built),
                median(each),
                median(opened),
                median(pressed)
            ),
        };
        println!(
            "{name}: {} states, {} inputs, depth {} of {}, {} cut, {} ms, {:.1} states/s, {:.2} ms a fork ({parts}); {}",
            w.states,
            w.events,
            w.deepest,
            w.depth,
            w.cut,
            w.elapsed_ms,
            w.states as f64 * 1e3 / w.elapsed_ms.max(1) as f64,
            w.elapsed_ms as f64 / forks as f64,
            r.verdict()
        );
    }
}

/// Replay makes a fork cost in proportion to its depth: the same walk to growing depths on
/// the routes fixture, whose `increment` makes a new state at every depth. A fork's own
/// replay, apart from the walk, is timed at each depth: an open and `depth` presses.
#[test]
#[ignore = "a reading"]
fn depth_readings() {
    let app = tree().join("apps/web-fixture/routes");
    let compiled = Compiled::new(&app.join("app.contract")).unwrap();
    for depth in [1, 2, 3, 4, 5, 6, 8, 10, 12] {
        let mut replays = vec![];
        for _ in 0..9 {
            let t = Instant::now();
            let mut e = Interim::compiled(&compiled, 1).unwrap();
            e.open("/items/1").unwrap();
            let find = exact_engine_api::Question::Find { test_id: "increment".into() };
            let Ok(exact_engine_api::Answered::Node(Some(node))) = e.sync(find) else { panic!() };
            for _ in 0..depth {
                e.post(Event::Press { node });
                e.run();
            }
            replays.push(t.elapsed().as_secs_f64() * 1e3);
        }
        let options = Options { depth, budget: 100_000, ..Options::default() };
        let r = verify(&app, &options, exact_session::built_carrier(), None).unwrap();
        let (Outcome::Held { evidence } | Outcome::False { evidence, .. }) =
            r.claim(Fact::Reachability).outcome()
        else {
            panic!()
        };
        let (Evidence::Tested(w) | Evidence::Exhaustive(w)) = evidence else { panic!() };
        println!(
            "depth {depth}: {} states, {} inputs, {} ms, {:.2} ms a fork; one fork to depth {depth} {:.3} ms; {}",
            w.states,
            w.events,
            w.elapsed_ms,
            w.elapsed_ms as f64 / (w.events + w.roots.len() as u64) as f64,
            median(replays),
            r.claim(Fact::NoRuntimeError).verdict(),
        );
    }
}
