//! What the walk costs on each app, printed, not checked: `cargo test -p
//! exact-session-verify --release --test readings -- --ignored --nocapture`. A fork is a
//! replay, so each is an engine built from the app and its inputs replayed from launch.
use exact_engine_api::{Engine, Event};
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
        // One fork's parts: the engine built (the app compiled), its open, and one press.
        let (mut built, mut opened, mut pressed) = (vec![], vec![], vec![]);
        for _ in 0..9 {
            let t = Instant::now();
            let mut e = match name {
                "caltrain" => None,
                _ => Some(exact_session::interim(&app).unwrap()),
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
                "engine built {:.2} ms, open {:.2} ms, one input {:.2} ms",
                median(built),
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
/// the routes fixture, whose `increment` makes a new state at every depth.
#[test]
#[ignore = "a reading"]
fn depth_readings() {
    let app = tree().join("apps/web-fixture/routes");
    for depth in [1, 2, 3, 4, 5, 6, 8] {
        let options = Options { depth, budget: 100_000, ..Options::default() };
        let r = verify(&app, &options, exact_session::built_carrier(), None).unwrap();
        let (Outcome::Held { evidence } | Outcome::False { evidence, .. }) =
            r.claim(Fact::Reachability).outcome()
        else {
            panic!()
        };
        let (Evidence::Tested(w) | Evidence::Exhaustive(w)) = evidence else { panic!() };
        println!(
            "depth {depth}: {} states, {} inputs, {} ms, {:.2} ms a fork",
            w.states,
            w.events,
            w.elapsed_ms,
            w.elapsed_ms as f64 / (w.events + w.roots.len() as u64) as f64
        );
    }
}
