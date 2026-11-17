//! The acceptance path keeps missing selection records visible until their reader lands.
//! Equal values on opposing declarations require the decision, not a value comparison.
mod support;
use exact_engine_api::{Answered, Engine, Event, Question, Verdict};
use exact_engine_interim::Interim;
use exact_style::StyleRead;
use serde_json::{json, Value};
use std::path::Path;

const CASES: [(&str, &str, [u64; 2], &str); 3] = [
    ("conditional", "opacity", [5, 2], "condition"),
    ("folded", "opacity", [15, 17], "state"),
    ("mode", "row_gap", [9, 10], "mode"),
];
fn fixture(app: &Path) {
    std::fs::create_dir_all(app).unwrap();
    std::fs::write(
        app.join("app.contract"),
        include_str!("style_origins/selection.contract"),
    )
    .unwrap();
    std::fs::write(
        app.join("app.forma"),
        include_str!("style_origins/selection.forma"),
    )
    .unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Selection","app":{"id":"dev.exact.selection","name":"Selection"}}"#,
    )
    .unwrap();
}
fn accepts(trace: &Value, line: u64, reason: &str, revision: usize) -> Result<(), String> {
    let record = &trace[0]["selection"];
    let winner = record["winner"]
        .as_u64()
        .ok_or("missing selected declaration")? as usize;
    let range = &record["candidates"][winner];
    if *range != declaration_range(line, reason) {
        return Err("wrong winning range".into());
    }
    let input = &record["inputs"][0];
    if input["kind"] != reason {
        return Err("missing decision input".into());
    }
    if reason == "mode" {
        if input["axis"] != "density" || input["value"] != ["compact", "roomy"][revision] {
            return Err("wrong effective mode".into());
        }
    } else if input["value"] != (revision == 1)
        || input["reads"] != json!(["on"])
        || reason == "state" && input["name"] != "disabled"
    {
        return Err("wrong condition or state path".into());
    }
    Ok(())
}
fn declaration_range(line: u64, reason: &str) -> Value {
    let (file, source, declaration) = if reason == "mode" {
        (
            "app.forma",
            include_str!("style_origins/selection.forma"),
            if line == 9 {
                "space = small"
            } else {
                "when density=roomy: large"
            },
        )
    } else {
        (
            "app.contract",
            include_str!("style_origins/selection.contract"),
            "opacity=0.4",
        )
    };
    let lines = source.split_inclusive('\n').collect::<Vec<_>>();
    let col = lines[line as usize - 1].find(declaration).unwrap();
    let start = lines[..line as usize - 1]
        .iter()
        .map(|s| s.len())
        .sum::<usize>()
        + col;
    json!({"file":file,"start":start,"end":start+declaration.len(),"line":line,"col":col+1,"end_line":line,"end_col":col+1+declaration.len()})
}
fn node(e: &mut Interim, id: &str) -> u32 {
    let Answered::Node(Some(n)) = e.sync(Question::Find { test_id: id.into() }).unwrap() else {
        panic!("missing {id}")
    };
    n
}
#[test]
fn selected_declaration_acceptance_records_six_engine_gaps() {
    let scratch = support::Scratch::new("selection-engine");
    fixture(&scratch.0);
    let mut e = Interim::new(&scratch.0.join("app.contract"), 1).unwrap();
    e.open("/").unwrap();
    let mut gaps = vec![];
    for revision in 0..2 {
        for (id, property, lines, reason) in CASES {
            let n = node(&mut e, id);
            let trace = serde_json::to_value(e.style_trace(n, property).unwrap()).unwrap();
            let result = accepts(&trace, lines[revision], reason, revision);
            eprintln!("selection {id} revision={revision}: {result:?}");
            if let Err(e) = result {
                gaps.push(format!("{id}/{revision}: {e}"));
            }
        }
        if revision == 0 {
            let n = node(&mut e, "flip");
            assert_eq!(e.post(Event::Press { node: n }), Verdict::Queued);
            assert_eq!(e.run(), Verdict::Accepted);
        }
    }
    assert_eq!(
        gaps,
        [
            "conditional/0",
            "folded/0",
            "mode/0",
            "conditional/1",
            "folded/1",
            "mode/1"
        ]
        .map(|s| format!("{s}: missing selected declaration")),
        "update the pending cases only with their reader"
    );
}
#[test]
fn seeded_losing_declaration_is_refused_by_the_selection_acceptance() {
    for (_, _, lines, reason) in CASES {
        for revision in 0..2 {
            let candidates = lines.map(|line| declaration_range(line, reason));
            let input = if reason == "mode" {
                json!({"kind":reason,"axis":"density","value":(["compact","roomy"][revision])})
            } else {
                json!({"kind":reason,"name":"disabled","value":revision==1,"reads":["on"]})
            };
            let mut trace =
                json!([{"selection":{"winner":revision,"candidates":candidates,"inputs":[input]}}]);
            accepts(&trace, lines[revision], reason, revision).unwrap();
            trace[0]["selection"]["winner"] = json!(1 - revision);
            assert_eq!(
                accepts(&trace, lines[revision], reason, revision),
                Err("wrong winning range".into())
            );
        }
    }
}
#[test]
fn development_table_bytes_for_the_three_workloads() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for app in ["apps/notes", "apps/web-fixture/feed", "apps/duo-lab"] {
        let app = root.join(app);
        let (plan, map) = contract::compile_path_mapped(&app.join("app.contract")).unwrap();
        let bytes = map.development_table(&plan.encode(), &app).unwrap();
        println!(
            "DEVELOPMENT_TABLE {} {} bytes",
            app.file_name().unwrap().to_string_lossy(),
            bytes.len()
        );
    }
}

fn cli_gaps(web: bool) {
    use std::sync::Arc;
    let scratch = support::Scratch::new(if web {
        "selection-web"
    } else {
        "selection-cli"
    });
    fixture(&scratch.0);
    if web {
        // The emitter refuses mode projection before a page exists. Keep the
        // accepted class and state leg separate from that pending projection.
        let source = include_str!("style_origins/selection.contract");
        std::fs::write(
            scratch.0.join("app.contract"),
            source.lines().take(17).collect::<Vec<_>>().join("\n") + "\n",
        )
        .unwrap();
    }
    let app = scratch.0.clone();
    let dir = exact_session::default_dir(&app).unwrap();
    let hosts = exact_session::Hosts::default().carrier(
        "web",
        Arc::new(|app, dir| Ok(Box::new(exact_session_web::Web::launch_at(app, dir)?))),
    );
    let make = exact_session::interim_for(&app, &dir);
    exact_session::start_for(Some(&app), &dir, make, hosts).unwrap();
    let result = std::panic::catch_unwind(|| {
        let words = |verb: &str, rest: &[&str]| {
            let args = support::walk::aimed(web.then_some("web"), &[&[verb], rest].concat());
            support::exact(&app, &args).unwrap()
        };
        let opened = words("open", &["/"]);
        assert_eq!(opened["verdict"], "pass", "{opened}");
        for revision in 0..2 {
            for (id, property, lines, reason) in CASES {
                if web && id == "mode" {
                    continue;
                }
                let named = words("why", &[id, property]);
                assert_eq!(named["verdict"], "pass", "{named}");
                let trace = &named["result"]["why"]["style"];
                assert_eq!(
                    accepts(trace, lines[revision], reason, revision),
                    Err("missing selected declaration".into())
                );
                let n = trace[0]["node"].as_u64().unwrap();
                for number in [n.to_string(), format!("node {n}")] {
                    let numbered = words("why", &[&number, property]);
                    assert_eq!(&numbered["result"]["why"]["style"], trace, "{numbered}");
                }
            }
            if revision == 0 {
                assert_eq!(words("press", &["flip"])["verdict"], "pass");
            }
        }
    });
    exact_session::close(&dir).unwrap();
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}
#[test]
fn selected_declaration_acceptance_records_cli_gaps_by_id_and_number() {
    cli_gaps(false);
}
#[test]
#[ignore = "real browser selection acceptance runs hourly"]
fn hourly_selected_declaration_acceptance_records_web_gaps_by_id_and_number() {
    cli_gaps(true);
}

#[test]
#[ignore = "mode publication acceptance runs hourly"]
fn hourly_mode_projection_gap_is_named_at_both_initial_states() {
    use std::sync::Arc;
    for on in [false, true] {
        let scratch = support::Scratch::new(if on { "mode-true" } else { "mode-false" });
        fixture(&scratch.0);
        let source = include_str!("style_origins/selection.contract");
        assert_eq!(source.matches("state on = false").count(), 1);
        std::fs::write(
            scratch.0.join("app.contract"),
            source.replace("state on = false", &format!("state on = {on}")),
        )
        .unwrap();
        let dir = exact_session::default_dir(&scratch.0).unwrap();
        let hosts = exact_session::Hosts::default().carrier(
            "web",
            Arc::new(|app, dir| Ok(Box::new(exact_session_web::Web::launch_at(app, dir)?))),
        );
        exact_session::start_for(
            Some(&scratch.0),
            &dir,
            exact_session::interim_for(&scratch.0, &dir),
            hosts,
        )
        .unwrap();
        let result = support::exact(&scratch.0, &["open", "web", "/"]);
        exact_session::close(&dir).unwrap();
        let result = result.unwrap();
        assert_ne!(result["verdict"], "pass");
        assert!(
            result["findings"][0]["message"]
                .as_str()
                .unwrap()
                .contains("style mode projection"),
            "{result}"
        );
    }
}
